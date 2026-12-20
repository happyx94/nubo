//! Tunnels (`cfd_tunnel`): list, create, get, delete, token and remote configuration.

use std::fmt;

use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::client::Client;
use crate::endpoints::setters;
use crate::error::Result;
use crate::response::{Page, null_default, page_stream};

/// Tunnel health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum TunnelStatus {
    /// Never connected, or no connections for a while.
    Inactive,
    /// Some connections are down.
    Degraded,
    /// All good.
    Healthy,
    /// No connections.
    Down,
    /// A status this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// Where the tunnel's ingress configuration lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ConfigSource {
    /// Local `config.yml` on the connector.
    Local,
    /// Remotely managed through the API.
    Cloudflare,
    /// A source this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// A tunnel.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Tunnel {
    /// Tunnel ID (UUID).
    pub id: String,
    /// Tunnel name.
    #[serde(default)]
    pub name: Option<String>,
    /// Owning account ID.
    #[serde(default)]
    pub account_tag: Option<String>,
    /// Health.
    #[serde(default)]
    pub status: Option<TunnelStatus>,
    /// Configuration source.
    #[serde(default)]
    pub config_src: Option<ConfigSource>,
    /// Whether the tunnel is remotely managed.
    #[serde(default)]
    pub remote_config: Option<bool>,
    /// Tunnel type, `cfd_tunnel` for tunnels from this endpoint.
    #[serde(default)]
    pub tun_type: Option<String>,
    /// Active connector connections, as raw JSON.
    #[serde(default, deserialize_with = "null_default")]
    pub connections: Vec<Value>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// Deletion timestamp, set for deleted tunnels.
    #[serde(default)]
    pub deleted_at: Option<String>,
    /// Metadata.
    #[serde(default)]
    pub metadata: Option<Value>,
}

/// Query options for [`Tunnels::list`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListTunnels {
    /// Exact tunnel name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// `false` to hide deleted tunnels, `true` to show only deleted ones.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_deleted: Option<bool>,
    /// Filter by health.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<TunnelStatus>,
    /// Tunnel ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    /// Names starting with this prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_prefix: Option<String>,
    /// Names not starting with this prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_prefix: Option<String>,
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
}

setters!(ListTunnels {
    /// Exact name.
    name: String,
    /// Deleted filter.
    is_deleted: bool,
    /// Health filter.
    status: TunnelStatus,
    /// Tunnel ID.
    uuid: String,
    /// Include prefix.
    include_prefix: String,
    /// Exclude prefix.
    exclude_prefix: String,
    /// Page number.
    page: u32,
    /// Page size.
    per_page: u32,
});

/// Body for [`Tunnels::create`]. `Debug` hides the secret.
#[derive(Clone, Serialize)]
#[non_exhaustive]
pub struct CreateTunnel {
    /// Tunnel name.
    pub name: String,
    /// Where the configuration lives. Use [`ConfigSource::Cloudflare`] for
    /// API-managed ingress.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_src: Option<ConfigSource>,
    /// Base64 encoded secret of at least 32 bytes. The API generates one
    /// when omitted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tunnel_secret: Option<String>,
}

impl CreateTunnel {
    /// Tunnel named `name`.
    pub fn new(name: impl Into<String>) -> Self {
        CreateTunnel {
            name: name.into(),
            config_src: None,
            tunnel_secret: None,
        }
    }

    /// Remotely managed tunnel (`config_src: cloudflare`).
    pub fn remotely_managed(mut self) -> Self {
        self.config_src = Some(ConfigSource::Cloudflare);
        self
    }

    /// Set the base64 tunnel secret.
    pub fn tunnel_secret(mut self, secret: impl Into<String>) -> Self {
        self.tunnel_secret = Some(secret.into());
        self
    }
}

impl fmt::Debug for CreateTunnel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateTunnel")
            .field("name", &self.name)
            .field("config_src", &self.config_src)
            .field(
                "tunnel_secret",
                &self.tunnel_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// Connector token for `cloudflared tunnel run --token`. `Debug` hides
/// it; call [`TunnelToken::expose`] to read it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct TunnelToken(String);

impl TunnelToken {
    /// The raw token.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TunnelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TunnelToken(<redacted>)")
    }
}

/// Remote tunnel configuration (the `config` object).
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct TunnelConfig {
    /// Ingress rules, matched top to bottom. The last rule must be a
    /// catch-all without a hostname, see [`IngressRule::catch_all`].
    #[serde(default, deserialize_with = "null_default")]
    pub ingress: Vec<IngressRule>,
    /// Defaults applied to every rule.
    #[serde(
        rename = "originRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub origin_request: Option<OriginRequest>,
    /// WARP routing settings.
    #[serde(
        rename = "warp-routing",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub warp_routing: Option<WarpRouting>,
}

impl TunnelConfig {
    /// Config with these ingress rules.
    pub fn new(ingress: Vec<IngressRule>) -> Self {
        TunnelConfig {
            ingress,
            origin_request: None,
            warp_routing: None,
        }
    }
}

/// WARP routing settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct WarpRouting {
    /// Whether WARP routing is enabled.
    #[serde(default)]
    pub enabled: bool,
}

/// One ingress rule.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct IngressRule {
    /// Public hostname. `None` for the catch-all rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Origin service, for example `http://localhost:8080` or `http_status:404`.
    pub service: String,
    /// Path regex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Per-rule origin settings.
    #[serde(
        rename = "originRequest",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub origin_request: Option<OriginRequest>,
}

impl IngressRule {
    /// Route `hostname` to `service`.
    pub fn new(hostname: impl Into<String>, service: impl Into<String>) -> Self {
        IngressRule {
            hostname: Some(hostname.into()),
            service: service.into(),
            path: None,
            origin_request: None,
        }
    }

    /// Catch-all rule, usually `http_status:404`.
    pub fn catch_all(service: impl Into<String>) -> Self {
        IngressRule {
            hostname: None,
            service: service.into(),
            path: None,
            origin_request: None,
        }
    }

    /// Restrict to paths matching this regex.
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Set per-rule origin settings.
    pub fn origin_request(mut self, origin: OriginRequest) -> Self {
        self.origin_request = Some(origin);
        self
    }
}

/// Origin request settings (`originRequest`). Unknown keys are kept in
/// `extra` so a get/put round trip does not drop them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub struct OriginRequest {
    /// Connect timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connect_timeout: Option<u64>,
    /// TLS handshake timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tls_timeout: Option<u64>,
    /// TCP keepalive in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp_keep_alive: Option<u64>,
    /// Disable Happy Eyeballs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_happy_eyeballs: Option<bool>,
    /// Idle keepalive connections.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alive_connections: Option<u64>,
    /// Idle keepalive timeout in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_alive_timeout: Option<u64>,
    /// Override the Host header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_host_header: Option<String>,
    /// Expected server name on the origin certificate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin_server_name: Option<String>,
    /// Path to a CA bundle on the connector host.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ca_pool: Option<String>,
    /// Skip origin certificate verification.
    #[serde(
        rename = "noTLSVerify",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub no_tls_verify: Option<bool>,
    /// Disable chunked transfer encoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disable_chunked_encoding: Option<bool>,
    /// Proxy type, `""` or `socks`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_type: Option<String>,
    /// Talk HTTP/2 to the origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http2_origin: Option<bool>,
    /// Use the request hostname as SNI.
    #[serde(
        rename = "matchSNItoHost",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub match_sni_to_host: Option<bool>,
    /// Access JWT validation settings, as raw JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<Value>,
    /// Keys this version does not model.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

setters!(OriginRequest {
    /// Connect timeout in seconds.
    connect_timeout: u64,
    /// TLS handshake timeout in seconds.
    tls_timeout: u64,
    /// TCP keepalive in seconds.
    tcp_keep_alive: u64,
    /// Disable Happy Eyeballs.
    no_happy_eyeballs: bool,
    /// Idle keepalive connections.
    keep_alive_connections: u64,
    /// Idle keepalive timeout in seconds.
    keep_alive_timeout: u64,
    /// Override the Host header.
    http_host_header: String,
    /// Expected server name on the origin certificate.
    origin_server_name: String,
    /// CA bundle path on the connector host.
    ca_pool: String,
    /// Skip origin certificate verification.
    no_tls_verify: bool,
    /// Disable chunked transfer encoding.
    disable_chunked_encoding: bool,
    /// Proxy type.
    proxy_type: String,
    /// HTTP/2 to the origin.
    http2_origin: bool,
    /// Use the request hostname as SNI.
    match_sni_to_host: bool,
    /// Access JWT validation settings.
    access: Value,
});

/// A stored tunnel configuration version.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct TunnelConfiguration {
    /// Tunnel ID.
    #[serde(default)]
    pub tunnel_id: Option<String>,
    /// Account ID.
    #[serde(default)]
    pub account_id: Option<String>,
    /// Configuration version, increments on every write.
    #[serde(default)]
    pub version: Option<u64>,
    /// The configuration. `None` if nothing has been stored yet.
    #[serde(default)]
    pub config: Option<TunnelConfig>,
    /// Source of the configuration.
    #[serde(default)]
    pub source: Option<ConfigSource>,
    /// Timestamp of this version (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Serialize)]
struct ConfigBody<'a> {
    config: &'a TunnelConfig,
}

/// Handle for `/accounts/{account_id}/cfd_tunnel`. Get one with [`Client::tunnels`].
#[derive(Debug, Clone)]
pub struct Tunnels<'a> {
    client: &'a Client,
    account_id: String,
}

impl<'a> Tunnels<'a> {
    pub(crate) fn new(client: &'a Client, account_id: String) -> Self {
        Tunnels { client, account_id }
    }

    fn path<'s>(&'s self, rest: &[&'s str]) -> Vec<&'s str> {
        let mut v = vec!["accounts", self.account_id.as_str(), "cfd_tunnel"];
        v.extend_from_slice(rest);
        v
    }

    /// One page of tunnels. Deleted tunnels are included unless you set
    /// `is_deleted(false)`.
    pub async fn list(&self, params: &ListTunnels) -> Result<Page<Tunnel>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every tunnel matching `params`, following pagination.
    pub fn stream(&self, params: ListTunnels) -> BoxStream<'static, Result<Tunnel>> {
        let client = self.client.clone();
        let account = self.account_id.clone();
        page_stream(move |page| {
            let client = client.clone();
            let account = account.clone();
            let params = ListTunnels {
                page: Some(page),
                ..params.clone()
            };
            async move { client.tunnels(account).list(&params).await }
        })
    }

    /// Every tunnel matching `params`, collected into a `Vec`.
    pub async fn list_all(&self, params: ListTunnels) -> Result<Vec<Tunnel>> {
        self.stream(params).try_collect().await
    }

    /// One tunnel by ID.
    pub async fn get(&self, tunnel_id: &str) -> Result<Tunnel> {
        let rb = self.client.request(Method::GET, &self.path(&[tunnel_id]));
        self.client.send_json(rb).await
    }

    /// Create a tunnel.
    pub async fn create(&self, params: &CreateTunnel) -> Result<Tunnel> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&[]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Delete a tunnel. The tunnel must have no active connections; stop
    /// the connectors, then [`Tunnels::delete_connections`] clears stale ones.
    pub async fn delete(&self, tunnel_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[tunnel_id]));
        self.client.send_unit(rb).await
    }

    /// Drop stale connector connections.
    pub async fn delete_connections(&self, tunnel_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[tunnel_id, "connections"]));
        self.client.send_unit(rb).await
    }

    /// Connector token for `cloudflared tunnel run --token`.
    pub async fn token(&self, tunnel_id: &str) -> Result<TunnelToken> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[tunnel_id, "token"]));
        self.client.send_json(rb).await
    }

    /// Current remote configuration.
    pub async fn get_configuration(&self, tunnel_id: &str) -> Result<TunnelConfiguration> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[tunnel_id, "configurations"]));
        self.client.send_json(rb).await
    }

    /// Replace the remote configuration.
    pub async fn put_configuration(
        &self,
        tunnel_id: &str,
        config: &TunnelConfig,
    ) -> Result<TunnelConfiguration> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[tunnel_id, "configurations"]))
            .json(&ConfigBody { config });
        self.client.send_json(rb).await
    }
}
