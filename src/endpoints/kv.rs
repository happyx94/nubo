//! Workers KV: namespaces, keys, values and bulk writes.

use bytes::Bytes;
use futures_util::stream::{BoxStream, TryStreamExt};
use reqwest::multipart::{Form, Part};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::{Client, api_error};
use crate::endpoints::{Direction, setters};
use crate::error::{Error, Result};
use crate::response::{Page, cursor_stream, null_default, page_stream};

/// Error code the API uses for "key not found".
pub const CODE_KEY_NOT_FOUND: u32 = 10009;

/// A KV namespace.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Namespace {
    /// Namespace ID.
    pub id: String,
    /// Human readable title.
    pub title: String,
    /// Whether keys with special characters are URL-encoded in responses.
    #[serde(default)]
    pub supports_url_encoding: Option<bool>,
}

/// Query options for [`Kv::list_namespaces`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListNamespaces {
    /// Page number (1 based).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    /// Page size (1 to 1000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_page: Option<u32>,
    /// Sort field: `id` or `title`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<String>,
    /// Sort direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<Direction>,
}

setters!(ListNamespaces {
    /// Page number.
    page: u32,
    /// Page size.
    per_page: u32,
    /// Sort field.
    order: String,
    /// Sort direction.
    direction: Direction,
});

/// A key returned by [`Kv::list_keys`].
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct KeyInfo {
    /// Key name.
    pub name: String,
    /// Expiration as a Unix timestamp, if the key expires.
    #[serde(default)]
    pub expiration: Option<u64>,
    /// Metadata stored with the key.
    #[serde(default)]
    pub metadata: Option<Value>,
}

/// Query options for [`Kv::list_keys`].
#[derive(Debug, Clone, Default, Serialize)]
#[non_exhaustive]
pub struct ListKeys {
    /// Only keys starting with this prefix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// Page size (10 to 1000, default 1000).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Cursor from the previous page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}

setters!(ListKeys {
    /// Prefix filter.
    prefix: String,
    /// Page size.
    limit: u32,
    /// Cursor.
    cursor: String,
});

/// Options for [`Kv::put`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct PutOptions {
    /// Absolute expiration as a Unix timestamp.
    pub expiration: Option<u64>,
    /// Expire this many seconds from now (minimum 60).
    pub expiration_ttl: Option<u64>,
    /// JSON metadata to store with the key (up to 1024 bytes serialized).
    pub metadata: Option<Value>,
}

setters!(PutOptions {
    /// Absolute expiration.
    expiration: u64,
    /// Relative expiration in seconds.
    expiration_ttl: u64,
    /// Metadata.
    metadata: Value,
});

/// One entry for [`Kv::bulk_put`].
#[derive(Debug, Clone, PartialEq, Serialize)]
#[non_exhaustive]
pub struct KvPair {
    /// Key name.
    pub key: String,
    /// Value. Set `base64` if this is base64 of binary data.
    pub value: String,
    /// Whether `value` is base64 encoded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base64: Option<bool>,
    /// Absolute expiration as a Unix timestamp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration: Option<u64>,
    /// Expire this many seconds from now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expiration_ttl: Option<u64>,
    /// Metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

impl KvPair {
    /// Text key/value pair.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        KvPair {
            key: key.into(),
            value: value.into(),
            base64: None,
            expiration: None,
            expiration_ttl: None,
            metadata: None,
        }
    }
}

setters!(KvPair {
    /// Mark the value as base64.
    base64: bool,
    /// Absolute expiration.
    expiration: u64,
    /// Relative expiration in seconds.
    expiration_ttl: u64,
    /// Metadata.
    metadata: Value,
});

/// Result of a bulk write or delete.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct BulkResult {
    /// Keys written or deleted.
    #[serde(default)]
    pub successful_key_count: Option<u64>,
    /// Keys that failed.
    #[serde(default, deserialize_with = "null_default")]
    pub unsuccessful_keys: Vec<String>,
}

#[derive(Serialize)]
struct Title<'a> {
    title: &'a str,
}

#[derive(Serialize)]
struct Expiry {
    #[serde(skip_serializing_if = "Option::is_none")]
    expiration: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expiration_ttl: Option<u64>,
}

/// Handle for `/accounts/{account_id}/storage/kv`. Get one with [`Client::kv`].
#[derive(Debug, Clone)]
pub struct Kv<'a> {
    client: &'a Client,
    account_id: String,
}

impl<'a> Kv<'a> {
    pub(crate) fn new(client: &'a Client, account_id: String) -> Self {
        Kv { client, account_id }
    }

    fn path<'s>(&'s self, rest: &[&'s str]) -> Vec<&'s str> {
        let mut v = vec![
            "accounts",
            self.account_id.as_str(),
            "storage",
            "kv",
            "namespaces",
        ];
        v.extend_from_slice(rest);
        v
    }

    // ---- namespaces ----

    /// One page of namespaces.
    pub async fn list_namespaces(&self, params: &ListNamespaces) -> Result<Page<Namespace>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every namespace, following pagination.
    pub fn stream_namespaces(
        &self,
        params: ListNamespaces,
    ) -> BoxStream<'static, Result<Namespace>> {
        let client = self.client.clone();
        let account = self.account_id.clone();
        page_stream(move |page| {
            let client = client.clone();
            let account = account.clone();
            let params = ListNamespaces {
                page: Some(page),
                ..params.clone()
            };
            async move { client.kv(account).list_namespaces(&params).await }
        })
    }

    /// Every namespace, collected into a `Vec`.
    pub async fn list_all_namespaces(&self) -> Result<Vec<Namespace>> {
        self.stream_namespaces(ListNamespaces::default())
            .try_collect()
            .await
    }

    /// One namespace by ID.
    pub async fn get_namespace(&self, namespace_id: &str) -> Result<Namespace> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[namespace_id]));
        self.client.send_json(rb).await
    }

    /// Create a namespace.
    pub async fn create_namespace(&self, title: &str) -> Result<Namespace> {
        let rb = self
            .client
            .request(Method::POST, &self.path(&[]))
            .json(&Title { title });
        self.client.send_json(rb).await
    }

    /// Rename a namespace.
    pub async fn rename_namespace(&self, namespace_id: &str, title: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[namespace_id]))
            .json(&Title { title });
        self.client.send_unit(rb).await
    }

    /// Delete a namespace and everything in it.
    pub async fn delete_namespace(&self, namespace_id: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[namespace_id]));
        self.client.send_unit(rb).await
    }

    // ---- keys ----

    /// One page of keys. Use [`Page::next_cursor`] for the next page.
    pub async fn list_keys(&self, namespace_id: &str, params: &ListKeys) -> Result<Page<KeyInfo>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[namespace_id, "keys"]))
            .query(params);
        self.client.send_page(rb).await
    }

    /// Every key matching `params`, following the cursor.
    pub fn stream_keys(
        &self,
        namespace_id: &str,
        params: ListKeys,
    ) -> BoxStream<'static, Result<KeyInfo>> {
        let client = self.client.clone();
        let account = self.account_id.clone();
        let ns = namespace_id.to_owned();
        cursor_stream(move |cursor| {
            let client = client.clone();
            let account = account.clone();
            let ns = ns.clone();
            let params = ListKeys {
                cursor: cursor.or_else(|| params.cursor.clone()),
                ..params.clone()
            };
            async move { client.kv(account).list_keys(&ns, &params).await }
        })
    }

    /// Every key with this prefix (or all keys for `None`), collected into a `Vec`.
    pub async fn list_all_keys(
        &self,
        namespace_id: &str,
        prefix: Option<&str>,
    ) -> Result<Vec<KeyInfo>> {
        let params = ListKeys {
            prefix: prefix.map(str::to_owned),
            ..ListKeys::default()
        };
        self.stream_keys(namespace_id, params).try_collect().await
    }

    // ---- values ----

    /// Read a value. Returns `None` if the key does not exist.
    pub async fn get(&self, namespace_id: &str, key: &str) -> Result<Option<Bytes>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[namespace_id, "values", key]));
        let resp = self.client.execute(rb).await?;
        let status = resp.status();
        let body = resp.bytes().await?;
        if status.is_success() {
            return Ok(Some(body));
        }
        let err = api_error(status, &body);
        if status == StatusCode::NOT_FOUND && err.has_code(CODE_KEY_NOT_FOUND) {
            return Ok(None);
        }
        Err(err)
    }

    /// Read a value as UTF-8 text. Returns `None` if the key does not exist.
    pub async fn get_text(&self, namespace_id: &str, key: &str) -> Result<Option<String>> {
        match self.get(namespace_id, key).await? {
            Some(b) => String::from_utf8(b.to_vec())
                .map(Some)
                .map_err(Error::InvalidUtf8),
            None => Ok(None),
        }
    }

    /// Metadata stored with a key, or `None` if it has none.
    pub async fn get_metadata(&self, namespace_id: &str, key: &str) -> Result<Option<Value>> {
        let rb = self
            .client
            .request(Method::GET, &self.path(&[namespace_id, "metadata", key]));
        self.client
            .send_json::<Option<Value>>(rb)
            .await
            .or_else(|e| match e {
                Error::MissingResult { .. } => Ok(None),
                e => Err(e),
            })
    }

    /// Write a value.
    ///
    /// Without metadata the value is sent as a raw `application/octet-stream`
    /// body. With metadata it is sent as multipart, which cannot be replayed,
    /// so 429 retries do not apply to that case.
    pub async fn put(
        &self,
        namespace_id: &str,
        key: &str,
        value: impl Into<Bytes>,
        options: &PutOptions,
    ) -> Result<()> {
        let value = value.into();
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[namespace_id, "values", key]))
            .query(&Expiry {
                expiration: options.expiration,
                expiration_ttl: options.expiration_ttl,
            });
        let rb = match &options.metadata {
            None => rb
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(value),
            Some(meta) => {
                let meta = serde_json::to_string(meta)
                    .map_err(|e| Error::Config(format!("metadata is not serializable: {e}")))?;
                let form = Form::new()
                    .part("value", Part::stream(value))
                    .text("metadata", meta);
                rb.multipart(form)
            }
        };
        self.client.send_unit(rb).await
    }

    /// Delete a key.
    pub async fn delete(&self, namespace_id: &str, key: &str) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[namespace_id, "values", key]));
        self.client.send_unit(rb).await
    }

    /// Write up to 10,000 pairs in one request.
    pub async fn bulk_put(&self, namespace_id: &str, pairs: &[KvPair]) -> Result<BulkResult> {
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[namespace_id, "bulk"]))
            .json(pairs);
        self.client
            .send_json::<Option<BulkResult>>(rb)
            .await
            .map(Option::unwrap_or_default)
            .or_else(empty_bulk)
    }

    /// Delete up to 10,000 keys in one request.
    pub async fn bulk_delete<S: AsRef<str>>(
        &self,
        namespace_id: &str,
        keys: &[S],
    ) -> Result<BulkResult> {
        let keys: Vec<&str> = keys.iter().map(AsRef::as_ref).collect();
        let rb = self
            .client
            .request(Method::POST, &self.path(&[namespace_id, "bulk", "delete"]))
            .json(&keys);
        self.client
            .send_json::<Option<BulkResult>>(rb)
            .await
            .map(Option::unwrap_or_default)
            .or_else(empty_bulk)
    }
}

/// Older API versions answer bulk calls with `"result": null`.
fn empty_bulk(e: Error) -> Result<BulkResult> {
    match e {
        Error::MissingResult { .. } => Ok(BulkResult::default()),
        e => Err(e),
    }
}
