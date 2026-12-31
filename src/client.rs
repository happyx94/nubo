//! The HTTP client, credentials and retry policy.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;

use crate::endpoints::{
    access::Access, accounts::Accounts, dns::DnsRecords, kv::Kv, tunnels::Tunnels,
    workers::Workers, zones::Zones,
};
use crate::error::{Error, Result};
use crate::response::{Envelope, ErrorEnvelope, Ignored, Page};

/// Default API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.cloudflare.com/client/v4";

/// Characters left as-is in a path segment (RFC 3986 unreserved).
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// API credentials.
///
/// `Debug` never prints the secret.
#[derive(Clone)]
#[non_exhaustive]
pub enum Credentials {
    /// An API token, sent as `Authorization: Bearer <token>`. Preferred.
    ApiToken(String),
    /// Legacy email + Global API Key, sent as `X-Auth-Email` / `X-Auth-Key`.
    ApiKey {
        /// Account email.
        email: String,
        /// Global API Key.
        key: String,
    },
}

impl Credentials {
    /// API token credentials.
    pub fn api_token(token: impl Into<String>) -> Self {
        Credentials::ApiToken(token.into())
    }

    /// Legacy email + Global API Key credentials.
    pub fn api_key(email: impl Into<String>, key: impl Into<String>) -> Self {
        Credentials::ApiKey {
            email: email.into(),
            key: key.into(),
        }
    }

    fn headers(&self) -> Result<HeaderMap> {
        fn sensitive(v: &str, what: &str) -> Result<HeaderValue> {
            let mut h = HeaderValue::from_str(v)
                .map_err(|_| Error::Config(format!("{what} contains invalid header characters")))?;
            h.set_sensitive(true);
            Ok(h)
        }
        let mut map = HeaderMap::new();
        match self {
            Credentials::ApiToken(t) => {
                if t.trim().is_empty() {
                    return Err(Error::Config("API token is empty".into()));
                }
                map.insert(
                    AUTHORIZATION,
                    sensitive(&format!("Bearer {}", t.trim()), "API token")?,
                );
            }
            Credentials::ApiKey { email, key } => {
                map.insert(
                    HeaderName::from_static("x-auth-email"),
                    HeaderValue::from_str(email.trim()).map_err(|_| {
                        Error::Config("email contains invalid header characters".into())
                    })?,
                );
                map.insert(
                    HeaderName::from_static("x-auth-key"),
                    sensitive(key.trim(), "API key")?,
                );
            }
        }
        Ok(map)
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Credentials::ApiToken(_) => f.write_str("ApiToken(<redacted>)"),
            Credentials::ApiKey { email, .. } => f
                .debug_struct("ApiKey")
                .field("email", email)
                .field("key", &"<redacted>")
                .finish(),
        }
    }
}

/// How to handle HTTP 429 responses.
///
/// A 429 means the request was not processed, so retrying is safe for every
/// method. The client waits for `Retry-After` when the server sends it, or
/// backs off exponentially from `initial_backoff` otherwise. Requests with a
/// streaming or multipart body cannot be replayed and are not retried.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RetryPolicy {
    /// Retries after the first attempt. 0 disables retries.
    pub max_retries: u32,
    /// Give up instead of waiting longer than this for a single retry.
    pub max_wait: Duration,
    /// First backoff when no `Retry-After` header is present. Doubles each retry.
    pub initial_backoff: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy {
            max_retries: 3,
            max_wait: Duration::from_secs(60),
            initial_backoff: Duration::from_secs(1),
        }
    }
}

impl RetryPolicy {
    /// Never retry; a 429 becomes [`Error::RateLimited`] right away.
    pub fn none() -> Self {
        RetryPolicy {
            max_retries: 0,
            ..Self::default()
        }
    }

    /// Set the number of retries after the first attempt.
    pub fn max_retries(mut self, n: u32) -> Self {
        self.max_retries = n;
        self
    }

    /// Set the longest single wait the client accepts before giving up.
    pub fn max_wait(mut self, d: Duration) -> Self {
        self.max_wait = d;
        self
    }

    /// Set the first backoff used when there is no `Retry-After` header.
    pub fn initial_backoff(mut self, d: Duration) -> Self {
        self.initial_backoff = d;
        self
    }

    fn backoff(&self, attempt: u32) -> Duration {
        self.initial_backoff
            .saturating_mul(2u32.saturating_pow(attempt.min(16)))
    }
}

/// Builder for [`Client`].
#[derive(Debug, Default)]
pub struct ClientBuilder {
    credentials: Option<Credentials>,
    base_url: Option<String>,
    timeout: Option<Duration>,
    user_agent: Option<String>,
    retry: Option<RetryPolicy>,
    http: Option<reqwest::Client>,
}

impl ClientBuilder {
    /// Authenticate with an API token.
    pub fn api_token(mut self, token: impl Into<String>) -> Self {
        self.credentials = Some(Credentials::api_token(token));
        self
    }

    /// Authenticate with the legacy email + Global API Key pair.
    pub fn api_key(mut self, email: impl Into<String>, key: impl Into<String>) -> Self {
        self.credentials = Some(Credentials::api_key(email, key));
        self
    }

    /// Set credentials directly.
    pub fn credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = Some(credentials);
        self
    }

    /// Override the API base URL. Mostly useful for tests and proxies.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Per-request timeout. Defaults to 30 seconds. Ignored when a custom
    /// reqwest client is supplied.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Override the `User-Agent` header. Ignored when a custom reqwest client
    /// is supplied.
    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = Some(ua.into());
        self
    }

    /// Set the 429 retry policy.
    pub fn retry_policy(mut self, retry: RetryPolicy) -> Self {
        self.retry = Some(retry);
        self
    }

    /// Use your own reqwest client (proxies, custom TLS, connection pools).
    /// Credentials are still added per request.
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http = Some(client);
        self
    }

    /// Build the client.
    pub fn build(self) -> Result<Client> {
        let credentials = self
            .credentials
            .ok_or_else(|| Error::Config("no credentials set".into()))?;
        let auth_headers = credentials.headers()?;
        let http = match self.http {
            Some(c) => c,
            None => reqwest::Client::builder()
                .timeout(self.timeout.unwrap_or(Duration::from_secs(30)))
                .user_agent(
                    self.user_agent
                        .unwrap_or_else(|| concat!("nubo/", env!("CARGO_PKG_VERSION")).into()),
                )
                .build()?,
        };
        let base_url = self
            .base_url
            .unwrap_or_else(|| DEFAULT_BASE_URL.into())
            .trim_end_matches('/')
            .to_owned();
        Ok(Client {
            inner: Arc::new(Inner {
                http,
                base_url,
                credentials,
                auth_headers,
                retry: self.retry.unwrap_or_default(),
            }),
        })
    }
}

/// Async API client. Cheap to clone; clones share one connection pool.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    base_url: String,
    credentials: Credentials,
    auth_headers: HeaderMap,
    retry: RetryPolicy,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.inner.base_url)
            .field("credentials", &self.inner.credentials)
            .field("retry", &self.inner.retry)
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Client with an API token and default settings.
    pub fn new(api_token: impl Into<String>) -> Result<Self> {
        Self::builder().api_token(api_token).build()
    }

    /// Start building a client.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// Client from environment variables.
    ///
    /// Uses `CLOUDFLARE_API_TOKEN` if set, else `CLOUDFLARE_EMAIL` together
    /// with `CLOUDFLARE_API_KEY`.
    pub fn from_env() -> Result<Self> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        if let Some(token) = var("CLOUDFLARE_API_TOKEN") {
            return Self::new(token);
        }
        match (var("CLOUDFLARE_EMAIL"), var("CLOUDFLARE_API_KEY")) {
            (Some(email), Some(key)) => Self::builder().api_key(email, key).build(),
            _ => Err(Error::Config(
                "set CLOUDFLARE_API_TOKEN, or CLOUDFLARE_EMAIL and CLOUDFLARE_API_KEY".into(),
            )),
        }
    }

    /// Accounts the credentials can see.
    pub fn accounts(&self) -> Accounts<'_> {
        Accounts::new(self)
    }

    /// Zones.
    pub fn zones(&self) -> Zones<'_> {
        Zones::new(self)
    }

    /// DNS records of one zone.
    pub fn dns(&self, zone_id: impl Into<String>) -> DnsRecords<'_> {
        DnsRecords::new(self, zone_id.into())
    }

    /// Workers KV in one account.
    pub fn kv(&self, account_id: impl Into<String>) -> Kv<'_> {
        Kv::new(self, account_id.into())
    }

    /// Workers scripts in one account.
    pub fn workers(&self, account_id: impl Into<String>) -> Workers<'_> {
        Workers::new(self, account_id.into())
    }

    /// Tunnels (`cfd_tunnel`) in one account.
    pub fn tunnels(&self, account_id: impl Into<String>) -> Tunnels<'_> {
        Tunnels::new(self, account_id.into())
    }

    /// Zero Trust Access applications and policies in one account.
    pub fn access(&self, account_id: impl Into<String>) -> Access<'_> {
        Access::new(self, account_id.into())
    }

    // ---- request plumbing (crate internal) ----

    /// Build a URL from path segments. Every segment is percent-encoded, so
    /// IDs and KV key names containing `/` or spaces are safe.
    pub(crate) fn url(&self, segments: &[&str]) -> String {
        let mut url = self.inner.base_url.clone();
        for s in segments {
            url.push('/');
            url.extend(utf8_percent_encode(s, SEGMENT));
        }
        url
    }

    pub(crate) fn request(&self, method: Method, segments: &[&str]) -> RequestBuilder {
        self.inner
            .http
            .request(method, self.url(segments))
            .headers(self.inner.auth_headers.clone())
    }

    /// Send with 429 handling. Returns the response for any other status.
    pub(crate) async fn execute(&self, rb: RequestBuilder) -> Result<Response> {
        let policy = &self.inner.retry;
        let mut current = rb;
        let mut attempt = 0u32;
        loop {
            let replay = if attempt < policy.max_retries {
                current.try_clone()
            } else {
                None
            };
            let resp = current.send().await?;
            if resp.status() != StatusCode::TOO_MANY_REQUESTS {
                return Ok(resp);
            }
            let retry_after = parse_retry_after(resp.headers());
            let wait = retry_after.unwrap_or_else(|| policy.backoff(attempt));
            match replay {
                Some(next) if wait <= policy.max_wait => {
                    drop(resp);
                    tokio::time::sleep(wait).await;
                    current = next;
                    attempt += 1;
                }
                _ => {
                    let errors = resp
                        .bytes()
                        .await
                        .ok()
                        .and_then(|b| serde_json::from_slice::<ErrorEnvelope>(&b).ok())
                        .map(|e| e.errors)
                        .unwrap_or_default();
                    return Err(Error::RateLimited {
                        retry_after,
                        errors,
                    });
                }
            }
        }
    }

    async fn envelope<T: DeserializeOwned>(
        &self,
        rb: RequestBuilder,
    ) -> Result<(StatusCode, Envelope<T>)> {
        let resp = self.execute(rb).await?;
        let status = resp.status();
        let body = resp.bytes().await?;
        if !status.is_success() {
            return Err(api_error(status, &body));
        }
        let env: Envelope<T> =
            serde_json::from_slice(&body).map_err(|source| Error::Decode { status, source })?;
        if !env.success {
            return Err(Error::Api {
                status,
                errors: env.errors,
                messages: env.messages,
            });
        }
        Ok((status, env))
    }

    /// Send and return `result`, which must be present.
    pub(crate) async fn send_json<T: DeserializeOwned>(&self, rb: RequestBuilder) -> Result<T> {
        let (status, env) = self.envelope::<T>(rb).await?;
        env.result.ok_or(Error::MissingResult { status })
    }

    /// Send and return a page of results.
    pub(crate) async fn send_page<T: DeserializeOwned>(
        &self,
        rb: RequestBuilder,
    ) -> Result<Page<T>> {
        let (_, env) = self.envelope::<Vec<T>>(rb).await?;
        Ok(Page::new(env.result.unwrap_or_default(), env.result_info))
    }

    /// Send and ignore the result.
    pub(crate) async fn send_unit(&self, rb: RequestBuilder) -> Result<()> {
        self.envelope::<Ignored>(rb).await.map(|_| ())
    }
}

/// Map an error response body to [`Error::Api`].
pub(crate) fn api_error(status: StatusCode, body: &[u8]) -> Error {
    let (errors, messages) = serde_json::from_slice::<ErrorEnvelope>(body)
        .map(|e| (e.errors, e.messages))
        .unwrap_or_default();
    Error::Api {
        status,
        errors,
        messages,
    }
}

/// `Retry-After` as delay-seconds or an HTTP date.
///
/// A delay too large for `Duration` becomes `Duration::MAX` instead of
/// panicking, so the client gives up unless `max_wait` is also `Duration::MAX`.
fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    let v = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(secs) = v.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    if let Ok(secs) = v.parse::<f64>() {
        // False for NaN and negatives. `inf` (e.g. `1e400`) overflows like any
        // other huge value.
        if secs >= 0.0 {
            return Some(Duration::try_from_secs_f64(secs).unwrap_or(Duration::MAX));
        }
    }
    let when = httpdate::parse_http_date(v).ok()?;
    Some(
        when.duration_since(SystemTime::now())
            .unwrap_or(Duration::ZERO),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_debug_is_redacted() {
        let t = format!("{:?}", Credentials::api_token("secret-token-value"));
        assert!(!t.contains("secret-token-value"));
        let k = format!(
            "{:?}",
            Credentials::api_key("a@example.com", "global-key-value")
        );
        assert!(!k.contains("global-key-value"));
        assert!(k.contains("a@example.com"));
        let c = Client::new("secret-token-value").unwrap();
        assert!(!format!("{c:?}").contains("secret-token-value"));
    }

    #[test]
    fn url_encodes_segments() {
        let c = Client::builder()
            .api_token("t")
            .base_url("http://x/v4/")
            .build()
            .unwrap();
        assert_eq!(
            c.url(&["a", "b/c d", "é"]),
            "http://x/v4/a/b%2Fc%20d/%C3%A9"
        );
    }

    #[test]
    fn retry_after_forms() {
        let mut h = HeaderMap::new();
        h.insert(RETRY_AFTER, HeaderValue::from_static("7"));
        assert_eq!(parse_retry_after(&h), Some(Duration::from_secs(7)));
        h.insert(
            RETRY_AFTER,
            HeaderValue::from_static("Wed, 21 Oct 2015 07:28:00 GMT"),
        );
        assert_eq!(parse_retry_after(&h), Some(Duration::ZERO));
        h.insert(RETRY_AFTER, HeaderValue::from_static("soon"));
        assert_eq!(parse_retry_after(&h), None);
    }

    #[test]
    fn retry_after_too_big_for_duration_saturates() {
        let mut h = HeaderMap::new();
        // More seconds than fit in a u64: the integer parse fails and the
        // float parse must not overflow `Duration`.
        h.insert(
            RETRY_AFTER,
            HeaderValue::from_static("99999999999999999999999"),
        );
        assert_eq!(parse_retry_after(&h), Some(Duration::MAX));
        h.insert(RETRY_AFTER, HeaderValue::from_static("1e30"));
        assert_eq!(parse_retry_after(&h), Some(Duration::MAX));
        h.insert(RETRY_AFTER, HeaderValue::from_static("1e400"));
        assert_eq!(parse_retry_after(&h), Some(Duration::MAX));
        h.insert(RETRY_AFTER, HeaderValue::from_static("inf"));
        assert_eq!(parse_retry_after(&h), Some(Duration::MAX));
        h.insert(
            RETRY_AFTER,
            HeaderValue::from_static("18446744073709551615"),
        );
        assert_eq!(parse_retry_after(&h), Some(Duration::from_secs(u64::MAX)));
        // One past u64::MAX goes through the float parse and saturates.
        h.insert(
            RETRY_AFTER,
            HeaderValue::from_static("18446744073709551616"),
        );
        assert_eq!(parse_retry_after(&h), Some(Duration::MAX));
        h.insert(RETRY_AFTER, HeaderValue::from_static("1.5"));
        assert_eq!(parse_retry_after(&h), Some(Duration::from_millis(1500)));
        h.insert(RETRY_AFTER, HeaderValue::from_static("-0"));
        assert_eq!(parse_retry_after(&h), Some(Duration::ZERO));
        for bad in ["-1", "NaN", "-inf"] {
            h.insert(RETRY_AFTER, HeaderValue::from_static(bad));
            assert_eq!(parse_retry_after(&h), None, "{bad}");
        }
    }

    #[test]
    fn empty_token_rejected() {
        assert!(matches!(Client::new("  "), Err(Error::Config(_))));
        assert!(matches!(Client::new("bad\ntoken"), Err(Error::Config(_))));
    }
}
