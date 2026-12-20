//! Zones: list, get, create, delete.

use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::client::Client;
use crate::endpoints::{Direction, Match, setters};
use crate::error::Result;
use crate::response::{Page, null_default, page_stream};

/// Zone status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ZoneStatus {
    /// Initializing.
    Initializing,
    /// Waiting for nameserver change.
    Pending,
    /// Active.
    Active,
    /// Moved away.
    Moved,
    /// A status this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// Zone type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ZoneType {
    /// Full setup, nameservers point at the API provider.
    Full,
    /// Partial (CNAME) setup.
    Partial,
    /// Secondary DNS.
    Secondary,
    /// Internal zone.
    Internal,
    /// A type this version does not know about. Do not send it.
    #[serde(other)]
    Unknown,
}

/// `{ id, name }` reference used inside zones.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct IdName {
    /// ID.
    #[serde(default)]
    pub id: Option<String>,
    /// Name.
    #[serde(default)]
    pub name: Option<String>,
}

/// A zone.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Zone {
    /// Zone ID.
    pub id: String,
    /// Domain name, for example `example.com`.
    pub name: String,
    /// Status.
    #[serde(default)]
    pub status: Option<ZoneStatus>,
    /// Setup type.
    #[serde(rename = "type", default)]
    pub zone_type: Option<ZoneType>,
    /// Whether the zone is paused (DNS only).
    #[serde(default)]
    pub paused: Option<bool>,
    /// Assigned nameservers.
    #[serde(default, deserialize_with = "null_default")]
    pub name_servers: Vec<String>,
    /// Nameservers before the move.
    #[serde(default, deserialize_with = "null_default")]
    pub original_name_servers: Vec<String>,
    /// Owning account.
    #[serde(default)]
    pub account: Option<IdName>,
    /// Plan.
    #[serde(default)]
    pub plan: Option<IdName>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_on: Option<String>,
    /// Last modification timestamp (RFC 3339).
    #[serde(default)]
    pub modified_on: Option<String>,
    /// Activation timestamp (RFC 3339).
    #[serde(default)]
    pub activated_on: Option<String>,
    /// Seconds of development mode left; 0 when off, negative when expired.
    #[serde(default)]
    pub development_mode: Option<i64>,
}

/// Query options for [`Zones::list`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListZones {
    /// Filter by domain name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Filter by status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<ZoneStatus>,
    /// Filter by type.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub zone_type: Option<ZoneType>,
    /// Filter by account ID.
    #[serde(rename = "account.id", skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    /// Filter by account name.
    #[serde(rename = "account.name", skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size (5 to 50).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
    /// Field to sort by: `name`, `status`, `account.id`, `account.name`, `plan.id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    /// Sort direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
    /// Whether all filters must match.
    #[serde(rename = "match", skip_serializing_if = "Option::is_none")]
    pub match_mode: Option<Match>,
}

setters!(ListZones {
    /// Filter by domain name.
    name: String,
    /// Filter by status.
    status: ZoneStatus,
    /// Filter by type.
    zone_type: ZoneType,
    /// Filter by account ID.
    account_id: String,
    /// Filter by account name.
    account_name: String,
    /// Page number (1 based).
    page: u32,
    /// Page size.
    per_page: u32,
    /// Sort field.
    order: String,
    /// Sort direction.
    direction: Direction,
    /// Whether all filters must match.
    match_mode: Match,
});

/// Body for [`Zones::create`].
#[derive(Debug, Clone, Serialize)]
#[non_exhaustive]
pub struct CreateZone {
    /// Domain name.
    pub name: String,
    /// Owning account.
    pub account: AccountRef,
    /// Setup type. The API defaults to `full`.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub zone_type: Option<ZoneType>,
}

/// `{ "id": ... }` account reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountRef {
    /// Account ID.
    pub id: String,
}

impl CreateZone {
    /// New zone `name` in account `account_id`.
    pub fn new(name: impl Into<String>, account_id: impl Into<String>) -> Self {
        CreateZone {
            name: name.into(),
            account: AccountRef {
                id: account_id.into(),
            },
            zone_type: None,
        }
    }

    /// Set the zone type.
    pub fn zone_type(mut self, t: ZoneType) -> Self {
        self.zone_type = Some(t);
        self
    }
}

/// Handle for `/zones`. Get one with [`Client::zones`].
#[derive(Debug, Clone, Copy)]
pub struct Zones<'a> {
    client: &'a Client,
}

impl<'a> Zones<'a> {
    pub(crate) fn new(client: &'a Client) -> Self {
        Zones { client }
    }

    /// One page of zones.
    pub async fn list(&self, params: &ListZones) -> Result<Page<Zone>> {
        let rb = self.client.request(Method::GET, &["zones"]).query(params);
        self.client.send_page(rb).await
    }

    /// Every zone, following pagination.
    pub fn stream(&self, params: ListZones) -> BoxStream<'static, Result<Zone>> {
        let client = self.client.clone();
        page_stream(move |page| {
            let client = client.clone();
            let params = ListZones {
                page: Some(page),
                ..params.clone()
            };
            async move { client.zones().list(&params).await }
        })
    }

    /// Every zone, collected into a `Vec`.
    pub async fn list_all(&self, params: ListZones) -> Result<Vec<Zone>> {
        self.stream(params).try_collect().await
    }

    /// One zone by ID.
    pub async fn get(&self, zone_id: &str) -> Result<Zone> {
        let rb = self.client.request(Method::GET, &["zones", zone_id]);
        self.client.send_json(rb).await
    }

    /// Find a zone by exact domain name. Returns `None` if there is no match.
    pub async fn find_by_name(&self, name: &str) -> Result<Option<Zone>> {
        let page = self
            .list(&ListZones::default().name(name).per_page(5))
            .await?;
        Ok(page
            .items
            .into_iter()
            .find(|z| z.name.eq_ignore_ascii_case(name)))
    }

    /// Create a zone.
    pub async fn create(&self, params: &CreateZone) -> Result<Zone> {
        let rb = self.client.request(Method::POST, &["zones"]).json(params);
        self.client.send_json(rb).await
    }

    /// Delete a zone.
    pub async fn delete(&self, zone_id: &str) -> Result<()> {
        let rb = self.client.request(Method::DELETE, &["zones", zone_id]);
        self.client.send_unit(rb).await
    }
}
