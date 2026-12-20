//! Accounts: list and get.

use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};

use crate::client::Client;
use crate::endpoints::{Direction, setters};
use crate::error::Result;
use crate::response::{Page, page_stream};

/// An account.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Account {
    /// Account ID.
    pub id: String,
    /// Account name.
    pub name: String,
    /// Account type, for example `standard` or `enterprise`.
    #[serde(rename = "type", default)]
    pub account_type: Option<String>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_on: Option<String>,
    /// Account settings, passed through as JSON.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
}

/// Query options for [`Accounts::list`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListAccounts {
    /// Filter by account name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size (5 to 50).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
    /// Sort direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

setters!(ListAccounts {
    /// Filter by account name.
    name: String,
    /// Page number (1 based).
    page: u32,
    /// Page size.
    per_page: u32,
    /// Sort direction.
    direction: Direction,
});

/// Handle for `/accounts`. Get one with [`Client::accounts`].
#[derive(Debug, Clone, Copy)]
pub struct Accounts<'a> {
    client: &'a Client,
}

impl<'a> Accounts<'a> {
    pub(crate) fn new(client: &'a Client) -> Self {
        Accounts { client }
    }

    /// One page of accounts.
    pub async fn list(&self, params: &ListAccounts) -> Result<Page<Account>> {
        let rb = self
            .client
            .request(Method::GET, &["accounts"])
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every account, following pagination.
    pub fn stream(&self, params: ListAccounts) -> BoxStream<'static, Result<Account>> {
        let client = self.client.clone();
        page_stream(move |page| {
            let client = client.clone();
            let params = ListAccounts {
                page: Some(page),
                ..params.clone()
            };
            async move { client.accounts().list(&params).await }
        })
    }

    /// Every account, collected into a `Vec`.
    pub async fn list_all(&self, params: ListAccounts) -> Result<Vec<Account>> {
        self.stream(params).try_collect().await
    }

    /// One account by ID.
    pub async fn get(&self, account_id: &str) -> Result<Account> {
        let rb = self.client.request(Method::GET, &["accounts", account_id]);
        self.client.send_json(rb).await
    }
}
