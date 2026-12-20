//! Workers scripts: list, upload a module script, delete.
//!
//! Only the basics are covered. Bindings are passed through as raw JSON.

use reqwest::Method;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::client::Client;
use crate::error::{Error, Result};
use crate::response::null_default;

/// A Worker script as returned by list and upload.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[non_exhaustive]
pub struct Script {
    /// Script name.
    #[serde(default)]
    pub id: Option<String>,
    /// Entity tag of the current version.
    #[serde(default)]
    pub etag: Option<String>,
    /// Handlers the script exports, for example `fetch`.
    #[serde(default, deserialize_with = "null_default")]
    pub handlers: Vec<String>,
    /// Whether the script uses ES modules.
    #[serde(default)]
    pub has_modules: Option<bool>,
    /// Compatibility date.
    #[serde(default)]
    pub compatibility_date: Option<String>,
    /// Usage model.
    #[serde(default)]
    pub usage_model: Option<String>,
    /// Creation timestamp (RFC 3339).
    #[serde(default)]
    pub created_on: Option<String>,
    /// Last modification timestamp (RFC 3339).
    #[serde(default)]
    pub modified_on: Option<String>,
}

/// A single-file ES module Worker for [`Workers::upload_module`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct ModuleScript {
    /// File name of the main module, for example `worker.js`.
    pub main_module: String,
    /// JavaScript source.
    pub source: String,
    /// Compatibility date, for example `2026-01-01`.
    pub compatibility_date: Option<String>,
    /// Compatibility flags.
    pub compatibility_flags: Vec<String>,
    /// Bindings as raw JSON objects, for example
    /// `{"type": "kv_namespace", "name": "MY_KV", "namespace_id": "..."}`.
    pub bindings: Vec<Value>,
}

impl ModuleScript {
    /// Module script with main module `main_module` and the given source.
    pub fn new(main_module: impl Into<String>, source: impl Into<String>) -> Self {
        ModuleScript {
            main_module: main_module.into(),
            source: source.into(),
            compatibility_date: None,
            compatibility_flags: Vec::new(),
            bindings: Vec::new(),
        }
    }

    /// Set the compatibility date.
    pub fn compatibility_date(mut self, date: impl Into<String>) -> Self {
        self.compatibility_date = Some(date.into());
        self
    }

    /// Add a compatibility flag.
    pub fn compatibility_flag(mut self, flag: impl Into<String>) -> Self {
        self.compatibility_flags.push(flag.into());
        self
    }

    /// Add a binding (raw JSON).
    pub fn binding(mut self, binding: Value) -> Self {
        self.bindings.push(binding);
        self
    }
}

#[derive(Serialize)]
struct Metadata<'a> {
    main_module: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    compatibility_date: Option<&'a str>,
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    compatibility_flags: &'a [String],
    bindings: &'a [Value],
}

#[derive(Serialize)]
struct Force {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    force: bool,
}

/// Handle for `/accounts/{account_id}/workers/scripts`. Get one with [`Client::workers`].
#[derive(Debug, Clone)]
pub struct Workers<'a> {
    client: &'a Client,
    account_id: String,
}

impl<'a> Workers<'a> {
    pub(crate) fn new(client: &'a Client, account_id: String) -> Self {
        Workers { client, account_id }
    }

    fn path<'s>(&'s self, rest: &[&'s str]) -> Vec<&'s str> {
        let mut v = vec!["accounts", self.account_id.as_str(), "workers", "scripts"];
        v.extend_from_slice(rest);
        v
    }

    /// All scripts in the account. This endpoint is not paginated.
    pub async fn list(&self) -> Result<Vec<Script>> {
        let rb = self.client.request(Method::GET, &self.path(&[]));
        Ok(self.client.send_page(rb).await?.items)
    }

    /// Upload (create or replace) a single-file module Worker.
    ///
    /// Multipart bodies cannot be replayed, so 429 retries do not apply.
    pub async fn upload_module(&self, name: &str, script: &ModuleScript) -> Result<Script> {
        let meta = serde_json::to_string(&Metadata {
            main_module: &script.main_module,
            compatibility_date: script.compatibility_date.as_deref(),
            compatibility_flags: &script.compatibility_flags,
            bindings: &script.bindings,
        })
        .map_err(|e| Error::Config(format!("metadata is not serializable: {e}")))?;
        let module = Part::text(script.source.clone())
            .file_name(script.main_module.clone())
            .mime_str("application/javascript+module")?;
        let meta = Part::text(meta).mime_str("application/json")?;
        let form = Form::new()
            .part("metadata", meta)
            .part(script.main_module.clone(), module);
        let rb = self
            .client
            .request(Method::PUT, &self.path(&[name]))
            .multipart(form);
        self.client.send_json(rb).await
    }

    /// Delete a script. With `force`, also delete when Durable Objects or
    /// other resources still reference it.
    pub async fn delete(&self, name: &str, force: bool) -> Result<()> {
        let rb = self
            .client
            .request(Method::DELETE, &self.path(&[name]))
            .query(&Force { force });
        self.client.send_unit(rb).await
    }
}
