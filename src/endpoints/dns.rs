//! DNS records: list, get, create, update, patch, delete, plus an upsert helper.

use std::net::{Ipv4Addr, Ipv6Addr};

use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::client::Client;
use crate::endpoints::{Direction, Match, setters};
use crate::error::Result;
use crate::response::{Page, null_default, page_stream};

/// TTL value that means "automatic".
pub const TTL_AUTO: u32 = 1;

/// DNS record type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
#[non_exhaustive]
pub enum RecordType {
    /// IPv4 address.
    A,
    /// IPv6 address.
    Aaaa,
    /// Certification authority authorization.
    Caa,
    /// Certificate.
    Cert,
    /// Canonical name.
    Cname,
    /// DNS key.
    Dnskey,
    /// Delegation signer.
    Ds,
    /// HTTPS service binding.
    Https,
    /// Location.
    Loc,
    /// Mail exchange.
    Mx,
    /// Naming authority pointer.
    Naptr,
    /// Nameserver.
    Ns,
    /// OpenPGP key.
    Openpgpkey,
    /// Pointer.
    Ptr,
    /// S/MIME certificate association.
    Smimea,
    /// Service locator.
    Srv,
    /// SSH fingerprint.
    Sshfp,
    /// Service binding.
    Svcb,
    /// TLS certificate association.
    Tlsa,
    /// Text.
    Txt,
    /// URI.
    Uri,
    /// A type this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// A DNS record as returned by the API.
///
/// Simple types (A, AAAA, CNAME, TXT, MX, NS, PTR) use `content`. Structured
/// types (SRV, CAA, LOC, ...) use `data`, kept as raw JSON.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct DnsRecord {
    /// Record ID.
    pub id: String,
    /// Full record name, for example `www.example.com`.
    pub name: String,
    /// Record type.
    #[serde(rename = "type")]
    pub record_type: RecordType,
    /// Record content (address, target, text).
    #[serde(default)]
    pub content: Option<String>,
    /// Structured data for SRV, CAA, LOC and similar types.
    #[serde(default)]
    pub data: Option<Value>,
    /// Priority for MX (and URI) records.
    #[serde(default)]
    pub priority: Option<u16>,
    /// TTL in seconds; 1 means automatic.
    #[serde(default)]
    pub ttl: Option<u32>,
    /// Whether traffic goes through the proxy.
    #[serde(default)]
    pub proxied: Option<bool>,
    /// Whether the record can be proxied.
    #[serde(default)]
    pub proxiable: Option<bool>,
    /// Free-form comment.
    #[serde(default)]
    pub comment: Option<String>,
    /// Tags in `name:value` form.
    #[serde(default, deserialize_with = "null_default")]
    pub tags: Vec<String>,
    /// Per-record settings, passed through as JSON.
    #[serde(default)]
    pub settings: Option<Value>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_on: Option<String>,
    /// Last modification timestamp (RFC 3339).
    #[serde(default)]
    pub modified_on: Option<String>,
}

/// Full record body for create and update (PUT).
///
/// Use a constructor like [`DnsRecordParams::a`] and chain the setters.
///
/// ```
/// use nubo::dns::DnsRecordParams;
/// let rec = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap())
///     .proxied(true)
///     .ttl(nubo::dns::TTL_AUTO)
///     .comment("web frontend")
///     .tags(["env:prod"]);
/// ```
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct DnsRecordParams {
    /// Record name. Can be relative (`www`) or fully qualified.
    pub name: String,
    /// Record type.
    #[serde(rename = "type")]
    pub record_type: RecordType,
    /// Content for simple types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Structured data for SRV, CAA, LOC and similar types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    /// Priority for MX and URI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u16>,
    /// TTL in seconds (1 = automatic).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl: Option<u32>,
    /// Proxy through the edge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxied: Option<bool>,
    /// Comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Tags in `name:value` form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Per-record settings as raw JSON.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settings: Option<Value>,
}

impl DnsRecordParams {
    /// Record of any type with nothing else set. Prefer the typed constructors.
    pub fn new(name: impl Into<String>, record_type: RecordType) -> Self {
        DnsRecordParams {
            name: name.into(),
            record_type,
            content: None,
            data: None,
            priority: None,
            ttl: None,
            proxied: None,
            comment: None,
            tags: None,
            settings: None,
        }
    }

    fn with_content(name: impl Into<String>, t: RecordType, content: String) -> Self {
        Self::new(name, t).content(content)
    }

    /// A record.
    pub fn a(name: impl Into<String>, addr: Ipv4Addr) -> Self {
        Self::with_content(name, RecordType::A, addr.to_string())
    }

    /// AAAA record.
    pub fn aaaa(name: impl Into<String>, addr: Ipv6Addr) -> Self {
        Self::with_content(name, RecordType::Aaaa, addr.to_string())
    }

    /// CNAME record.
    pub fn cname(name: impl Into<String>, target: impl Into<String>) -> Self {
        Self::with_content(name, RecordType::Cname, target.into())
    }

    /// TXT record. Pass the text without surrounding quotes.
    pub fn txt(name: impl Into<String>, text: impl Into<String>) -> Self {
        Self::with_content(name, RecordType::Txt, text.into())
    }

    /// MX record.
    pub fn mx(name: impl Into<String>, server: impl Into<String>, priority: u16) -> Self {
        let mut r = Self::with_content(name, RecordType::Mx, server.into());
        r.priority = Some(priority);
        r
    }

    /// NS record.
    pub fn ns(name: impl Into<String>, server: impl Into<String>) -> Self {
        Self::with_content(name, RecordType::Ns, server.into())
    }

    /// PTR record.
    pub fn ptr(name: impl Into<String>, target: impl Into<String>) -> Self {
        Self::with_content(name, RecordType::Ptr, target.into())
    }

    /// SRV record. `name` is the full service name, like `_sip._tcp.example.com`.
    pub fn srv(
        name: impl Into<String>,
        priority: u16,
        weight: u16,
        port: u16,
        target: impl Into<String>,
    ) -> Self {
        Self::new(name, RecordType::Srv).data(json!({
            "priority": priority,
            "weight": weight,
            "port": port,
            "target": target.into(),
        }))
    }

    /// CAA record, for example `caa("example.com", 0, "issue", "letsencrypt.org")`.
    pub fn caa(
        name: impl Into<String>,
        flags: u8,
        tag: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        Self::new(name, RecordType::Caa).data(json!({
            "flags": flags,
            "tag": tag.into(),
            "value": value.into(),
        }))
    }

    /// Set content.
    pub fn content(mut self, content: impl Into<String>) -> Self {
        self.content = Some(content.into());
        self
    }

    /// Set structured data.
    pub fn data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Set priority.
    pub fn priority(mut self, priority: u16) -> Self {
        self.priority = Some(priority);
        self
    }

    /// Set TTL in seconds ([`TTL_AUTO`] for automatic).
    pub fn ttl(mut self, ttl: u32) -> Self {
        self.ttl = Some(ttl);
        self
    }

    /// Proxy through the edge or not.
    pub fn proxied(mut self, proxied: bool) -> Self {
        self.proxied = Some(proxied);
        self
    }

    /// Set a comment.
    pub fn comment(mut self, comment: impl Into<String>) -> Self {
        self.comment = Some(comment.into());
        self
    }

    /// Set tags (`name:value`).
    pub fn tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags = Some(tags.into_iter().map(Into::into).collect());
        self
    }

    /// Set per-record settings as raw JSON.
    pub fn settings(mut self, settings: Value) -> Self {
        self.settings = Some(settings);
        self
    }
}

/// Partial update body for [`DnsRecords::patch`]. Only set fields are sent.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[non_exhaustive]
pub struct DnsRecordPatch {
    /// New name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub record_type: Option<RecordType>,
    /// New content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// New structured data.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    /// New priority.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<u16>,
    /// New TTL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl: Option<u32>,
    /// New proxied flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxied: Option<bool>,
    /// New comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// New tags (replaces all tags).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
}

setters!(DnsRecordPatch {
    /// New name.
    name: String,
    /// New type.
    record_type: RecordType,
    /// New content.
    content: String,
    /// New structured data.
    data: Value,
    /// New priority.
    priority: u16,
    /// New TTL.
    ttl: u32,
    /// New proxied flag.
    proxied: bool,
    /// New comment.
    comment: String,
});

impl DnsRecordPatch {
    /// Replace all tags.
    pub fn tags<I, S>(mut self, tags: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.tags = Some(tags.into_iter().map(Into::into).collect());
        self
    }
}

/// Query options for [`DnsRecords::list`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListDnsRecords {
    /// Exact record name (fully qualified).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Name contains this substring.
    #[serde(rename = "name.contains", skip_serializing_if = "Option::is_none")]
    pub name_contains: Option<String>,
    /// Name starts with this prefix.
    #[serde(rename = "name.startswith", skip_serializing_if = "Option::is_none")]
    pub name_starts_with: Option<String>,
    /// Name ends with this suffix.
    #[serde(rename = "name.endswith", skip_serializing_if = "Option::is_none")]
    pub name_ends_with: Option<String>,
    /// Record type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub record_type: Option<RecordType>,
    /// Exact content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Content contains this substring.
    #[serde(rename = "content.contains", skip_serializing_if = "Option::is_none")]
    pub content_contains: Option<String>,
    /// Proxied flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proxied: Option<bool>,
    /// Exact comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Tag filter: `name` (has tag) or `name:value`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// Free text search over name, content and comment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// Whether all filters must match.
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub match_mode: Option<Match>,
    /// Whether all tag filters must match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag_match: Option<Match>,
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size (default 100).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
    /// Sort field: `type`, `name`, `content`, `ttl`, `proxied`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    /// Sort direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

setters!(ListDnsRecords {
    /// Exact record name.
    name: String,
    /// Name contains.
    name_contains: String,
    /// Name starts with.
    name_starts_with: String,
    /// Name ends with.
    name_ends_with: String,
    /// Record type.
    record_type: RecordType,
    /// Exact content.
    content: String,
    /// Content contains.
    content_contains: String,
    /// Proxied flag.
    proxied: bool,
    /// Exact comment.
    comment: String,
    /// Tag filter.
    tag: String,
    /// Free text search.
    search: String,
    /// Whether all filters must match.
    match_mode: Match,
    /// Whether all tag filters must match.
    tag_match: Match,
    /// Page number.
    page: u32,
    /// Page size.
    per_page: u32,
    /// Sort field.
    order: String,
    /// Sort direction.
    direction: Direction,
});

/// Handle for `/zones/{zone_id}/dns_records`. Get one with [`Client::dns`].
#[derive(Debug, Clone)]
pub struct DnsRecords<'a> {
    client: &'a Client,
    zone_id: String,
}

impl<'a> DnsRecords<'a> {
    pub(crate) fn new(client: &'a Client, zone_id: String) -> Self {
        DnsRecords { client, zone_id }
    }

    fn path<'s>(&'s self, rest: &[&'s str]) -> Vec<&'s str> {
        let mut v = vec!["zones", self.zone_id.as_str(), "dns_records"];
        v.extend_from_slice(rest);
        v
    }

    /// One page of records.
    pub async fn list(&self, params: &ListDnsRecords) -> Result<Page<DnsRecord>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every record matching `params`, following pagination.
    pub fn stream(&self, params: ListDnsRecords) -> BoxStream<'static, Result<DnsRecord>> {
        let client = self.client.clone();
        let zone_id = self.zone_id.clone();
        page_stream(move |page| {
            let client = client.clone();
            let zone_id = zone_id.clone();
            let params = ListDnsRecords {
                page: Some(page),
                ..params.clone()
            };
            async move { client.dns(zone_id).list(&params).await }
        })
    }

    /// Every record matching `params`, collected into a `Vec`.
    pub async fn list_all(&self, params: ListDnsRecords) -> Result<Vec<DnsRecord>> {
        self.stream(params).try_collect().await
    }

    /// One record by ID.
    pub async fn get(&self, record_id: &str) -> Result<DnsRecord> {
        let rb = self.client.request(Method::GET, &self.path(&[record_id]));
        self.client.send_json(rb).await
    }

    /// Create a record.
    pub async fn create(&self, params: &DnsRecordParams) -> Result<DnsRecord> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&[]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Replace a record (PUT). Fields you leave unset go back to defaults.
    pub async fn update(&self, record_id: &str, params: &DnsRecordParams) -> Result<DnsRecord> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[record_id]))
            .json(params);
        self.client.send_json(rb).await
    }

    /// Change some fields of a record (PATCH).
    pub async fn patch(&self, record_id: &str, patch: &DnsRecordPatch) -> Result<DnsRecord> {
        let rb = self
            .client
            .request(Method::PATCH, &self.path(&[record_id]))
            .json(patch);
        self.client.send_json(rb).await
    }

    /// Delete a record.
    pub async fn delete(&self, record_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[record_id]));
        self.client.send_unit(rb).await
    }

    /// Create the record, or replace it if one with the same name and type
    /// exists.
    ///
    /// `params.name` must be fully qualified for the lookup to match. Meant
    /// for single-value records (A, AAAA, CNAME). If several records share
    /// the name and type, the first one returned is replaced and the rest
    /// are left alone.
    pub async fn upsert(&self, params: &DnsRecordParams) -> Result<DnsRecord> {
        let existing = self
            .list(
                &ListDnsRecords::default()
                    .name(params.name.clone())
                    .record_type(params.record_type)
                    .per_page(5),
            )
            .await?;
        match existing.items.first() {
            Some(rec) => self.update(&rec.id, params).await,
            None => self.create(params).await,
        }
    }
}
