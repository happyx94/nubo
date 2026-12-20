//! Zero Trust Access: applications, reusable policies and app-scoped policies.
//!
//! Application objects have many type-specific fields. The common ones are
//! typed; everything else is kept in `extra` so nothing is lost on a
//! get/update round trip.

use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::client::Client;
use crate::endpoints::setters;
use crate::error::Result;
use crate::response::{Page, null_default, page_stream};

/// An Access application.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct AccessApp {
    /// Application ID (UUID).
    pub id: String,
    /// Display name.
    #[serde(default)]
    pub name: Option<String>,
    /// Primary domain, for example `app.example.com`.
    #[serde(default)]
    pub domain: Option<String>,
    /// Application type, for example `self_hosted`, `saas`, `ssh`.
    #[serde(rename = "type", default)]
    pub app_type: Option<String>,
    /// Audience tag used to validate Access JWTs.
    #[serde(default)]
    pub aud: Option<String>,
    /// Session duration, for example `24h`.
    #[serde(default)]
    pub session_duration: Option<String>,
    /// Identity provider IDs allowed to log in.
    #[serde(default, deserialize_with = "null_default")]
    pub allowed_idps: Vec<String>,
    /// Skip the IdP picker when there is only one.
    #[serde(default)]
    pub auto_redirect_to_identity: Option<bool>,
    /// Policies attached to the app, as raw JSON.
    #[serde(default, deserialize_with = "null_default")]
    pub policies: Vec<Value>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// Last update timestamp (RFC 3339).
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Fields this version does not model.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Body for creating or updating an Access application.
///
/// ```
/// use nubo::access::AccessAppParams;
/// let app = AccessAppParams::self_hosted("Grafana", "grafana.example.com")
///     .session_duration("12h")
///     .policy_ids(["f1a2..."]);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct AccessAppParams {
    /// Display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Primary domain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Application type.
    #[serde(rename = "type")]
    pub app_type: String,
    /// Session duration, for example `24h`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_duration: Option<String>,
    /// Allowed identity provider IDs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_idps: Option<Vec<String>>,
    /// Skip the IdP picker when there is only one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_redirect_to_identity: Option<bool>,
    /// Policies to attach, as `{ "id": ..., "precedence": n }` objects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policies: Option<Vec<Value>>,
    /// Any other fields to send as-is (for example `cors_headers`).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl AccessAppParams {
    /// Application of any type.
    pub fn new(app_type: impl Into<String>) -> Self {
        AccessAppParams {
            name: None,
            domain: None,
            app_type: app_type.into(),
            session_duration: None,
            allowed_idps: None,
            auto_redirect_to_identity: None,
            policies: None,
            extra: Map::new(),
        }
    }

    /// Self-hosted application on `domain`.
    pub fn self_hosted(name: impl Into<String>, domain: impl Into<String>) -> Self {
        let mut p = Self::new("self_hosted");
        p.name = Some(name.into());
        p.domain = Some(domain.into());
        p
    }

    /// Attach reusable policies by ID, with precedence in the given order.
    pub fn policy_ids<I, S>(mut self, ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.policies = Some(
            ids.into_iter()
                .enumerate()
                .map(|(i, id)| json!({ "id": id.into(), "precedence": i + 1 }))
                .collect(),
        );
        self
    }

    /// Set allowed identity providers.
    pub fn allowed_idps<I, S>(mut self, ids: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.allowed_idps = Some(ids.into_iter().map(Into::into).collect());
        self
    }

    /// Set any other field.
    pub fn field(mut self, key: impl Into<String>, value: Value) -> Self {
        self.extra.insert(key.into(), value);
        self
    }
}

setters!(AccessAppParams {
    /// Display name.
    name: String,
    /// Primary domain.
    domain: String,
    /// Session duration.
    session_duration: String,
    /// Skip the IdP picker.
    auto_redirect_to_identity: bool,
});

/// Query options for [`Access::list_apps`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListApps {
    /// Filter by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Filter by domain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Filter by audience tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aud: Option<String>,
    /// Search name and domain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
}

setters!(ListApps {
    /// Name filter.
    name: String,
    /// Domain filter.
    domain: String,
    /// Audience filter.
    aud: String,
    /// Search.
    search: String,
    /// Page number.
    page: u32,
    /// Page size.
    per_page: u32,
});

/// Policy decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Decision {
    /// Allow matching users.
    Allow,
    /// Deny matching users.
    Deny,
    /// Service auth (service tokens, mTLS).
    NonIdentity,
    /// Skip Access entirely.
    Bypass,
    /// A decision this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// One include/exclude/require rule, kept as raw JSON.
///
/// Use the constructors for common rules or [`AccessRule::raw`] for others.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct AccessRule(pub Value);

impl AccessRule {
    /// Any rule as raw JSON, for example `{"geo": {"country_code": "US"}}`.
    pub fn raw(value: Value) -> Self {
        AccessRule(value)
    }
    /// Everyone.
    pub fn everyone() -> Self {
        AccessRule(json!({ "everyone": {} }))
    }
    /// One email address.
    pub fn email(email: impl Into<String>) -> Self {
        AccessRule(json!({ "email": { "email": email.into() } }))
    }
    /// Every address in an email domain, for example `example.com`.
    pub fn email_domain(domain: impl Into<String>) -> Self {
        AccessRule(json!({ "email_domain": { "domain": domain.into() } }))
    }
    /// A saved email list by ID.
    pub fn email_list(id: impl Into<String>) -> Self {
        AccessRule(json!({ "email_list": { "id": id.into() } }))
    }
    /// Source IP or CIDR.
    pub fn ip(cidr: impl Into<String>) -> Self {
        AccessRule(json!({ "ip": { "ip": cidr.into() } }))
    }
    /// Access group by ID.
    pub fn group(id: impl Into<String>) -> Self {
        AccessRule(json!({ "group": { "id": id.into() } }))
    }
    /// One service token by ID.
    pub fn service_token(token_id: impl Into<String>) -> Self {
        AccessRule(json!({ "service_token": { "token_id": token_id.into() } }))
    }
    /// Any valid service token.
    pub fn any_valid_service_token() -> Self {
        AccessRule(json!({ "any_valid_service_token": {} }))
    }
}

/// An Access policy (reusable or app-scoped).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct AccessPolicy {
    /// Policy ID.
    pub id: String,
    /// Name.
    #[serde(default)]
    pub name: Option<String>,
    /// Decision.
    #[serde(default)]
    pub decision: Option<Decision>,
    /// Rules of which at least one must match.
    #[serde(default, deserialize_with = "null_default")]
    pub include: Vec<AccessRule>,
    /// Rules of which none may match.
    #[serde(default, deserialize_with = "null_default")]
    pub exclude: Vec<AccessRule>,
    /// Rules that must all match.
    #[serde(default, deserialize_with = "null_default")]
    pub require: Vec<AccessRule>,
    /// Order among the app's policies.
    #[serde(default)]
    pub precedence: Option<i64>,
    /// Whether this is a reusable policy.
    #[serde(default)]
    pub reusable: Option<bool>,
    /// Number of apps using the policy.
    #[serde(default)]
    pub app_count: Option<u64>,
    /// Session duration override.
    #[serde(default)]
    pub session_duration: Option<String>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_at: Option<String>,
    /// Last update timestamp (RFC 3339).
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Fields this version does not model.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// Body for creating or updating a policy.
///
/// ```
/// use nubo::access::{AccessRule, Decision, PolicyParams};
/// let p = PolicyParams::new("Staff", Decision::Allow, [AccessRule::email_domain("example.com")]);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct PolicyParams {
    /// Name.
    pub name: String,
    /// Decision.
    pub decision: Decision,
    /// At least one must match.
    pub include: Vec<AccessRule>,
    /// None may match.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<AccessRule>,
    /// All must match.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub require: Vec<AccessRule>,
    /// Order among the app's policies (app-scoped policies only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub precedence: Option<i64>,
    /// Session duration override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_duration: Option<String>,
}

impl PolicyParams {
    /// Policy with a name, decision and include rules.
    pub fn new(
        name: impl Into<String>,
        decision: Decision,
        include: impl IntoIterator<Item = AccessRule>,
    ) -> Self {
        PolicyParams {
            name: name.into(),
            decision,
            include: include.into_iter().collect(),
            exclude: Vec::new(),
            require: Vec::new(),
            precedence: None,
            session_duration: None,
        }
    }

    /// Add an exclude rule.
    pub fn exclude(mut self, rule: AccessRule) -> Self {
        self.exclude.push(rule);
        self
    }

    /// Add a require rule.
    pub fn require(mut self, rule: AccessRule) -> Self {
        self.require.push(rule);
        self
    }
}

setters!(PolicyParams {
    /// Precedence.
    precedence: i64,
    /// Session duration.
    session_duration: String,
});

/// Query options for [`Access::list_policies`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListPolicies {
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
}

setters!(ListPolicies {
    /// Page number.
    page: u32,
    /// Page size.
    per_page: u32,
});

/// Handle for `/accounts/{account_id}/access`. Get one with [`Client::access`].
#[derive(Debug, Clone)]
pub struct Access<'a> {
    client: &'a Client,
    account_id: String,
}

impl<'a> Access<'a> {
    pub(crate) fn new(client: &'a Client, account_id: String) -> Self {
        Access { client, account_id }
    }

    fn path<'s>(&'s self, rest: &[&'s str]) -> Vec<&'s str> {
        let mut v = vec!["accounts", self.account_id.as_str(), "access"];
        v.extend_from_slice(rest);
        v
    }

    // ---- applications ----

    /// One page of applications.
    pub async fn list_apps(&self, params: &ListApps) -> Result<Page<AccessApp>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&["apps"]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every application matching `params`, following pagination.
    pub fn stream_apps(&self, params: ListApps) -> BoxStream<'static, Result<AccessApp>> {
        let client = self.client.clone();
        let account = self.account_id.clone();
        page_stream(move |page| {
            let client = client.clone();
            let account = account.clone();
            let params = ListApps {
                page: Some(page),
                ..params.clone()
            };
            async move { client.access(account).list_apps(&params).await }
        })
    }

    /// Every application matching `params`, collected into a `Vec`.
    pub async fn list_all_apps(&self, params: ListApps) -> Result<Vec<AccessApp>> {
        self.stream_apps(params).try_collect().await
    }

    /// One application by ID.
    pub async fn get_app(&self, app_id: &str) -> Result<AccessApp> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&["apps", app_id]));
        self.client.send_json(rb).await
    }

    /// Create an application.
    pub async fn create_app(&self, params: &AccessAppParams) -> Result<AccessApp> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&["apps"]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Replace an application (PUT).
    pub async fn update_app(&self, app_id: &str, params: &AccessAppParams) -> Result<AccessApp> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&["apps", app_id]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Delete an application.
    pub async fn delete_app(&self, app_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&["apps", app_id]));
        self.client.send_unit(rb).await
    }

    // ---- reusable policies ----

    /// One page of reusable policies.
    pub async fn list_policies(&self, params: &ListPolicies) -> Result<Page<AccessPolicy>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&["policies"]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every reusable policy, collected into a `Vec`.
    pub async fn list_all_policies(&self) -> Result<Vec<AccessPolicy>> {
        let client = self.client.clone();
        let account = self.account_id.clone();
        page_stream(move |page| {
            let client = client.clone();
            let account = account.clone();
            async move {
                client
                    .access(account)
                    .list_policies(&ListPolicies::default().page(page))
                    .await
            }
        })
        .try_collect()
        .await
    }

    /// One reusable policy by ID.
    pub async fn get_policy(&self, policy_id: &str) -> Result<AccessPolicy> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&["policies", policy_id]));
        self.client.send_json(rb).await
    }

    /// Create a reusable policy.
    pub async fn create_policy(&self, params: &PolicyParams) -> Result<AccessPolicy> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&["policies"]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Replace a reusable policy (PUT).
    pub async fn update_policy(
        &self,
        policy_id: &str,
        params: &PolicyParams,
    ) -> Result<AccessPolicy> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&["policies", policy_id]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Delete a reusable policy. Fails while apps still use it.
    pub async fn delete_policy(&self, policy_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&["policies", policy_id]));
        self.client.send_unit(rb).await
    }

    // ---- app-scoped policies ----

    /// Policies of one application (not paginated by the API in practice;
    /// this returns the first page).
    pub async fn list_app_policies(&self, app_id: &str) -> Result<Vec<AccessPolicy>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&["apps", app_id, "policies"]));
        Ok(self.client.send_page(rb).await?.items)
    }

    /// Create a policy scoped to one application.
    pub async fn create_app_policy(
        &self,
        app_id: &str,
        params: &PolicyParams,
    ) -> Result<AccessPolicy> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&["apps", app_id, "policies"]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Replace an app-scoped policy (PUT).
    pub async fn update_app_policy(
        &self,
        app_id: &str,
        policy_id: &str,
        params: &PolicyParams,
    ) -> Result<AccessPolicy> {
        let rb = self
            .client
            .request(
                Method::PUT,
                &self.path(&["apps", app_id, "policies", policy_id]),
            )
            .json(params);
        self.client.send_json(rb).await
    }

    /// Delete an app-scoped policy.
    pub async fn delete_app_policy(&self, app_id: &str, policy_id: &str) -> Result<()> {
        let rb = self.client.request(
            Method::DELETE,
            &self.path(&["apps", app_id, "policies", policy_id]),
        );
        self.client.send_unit(rb).await
    }
}
