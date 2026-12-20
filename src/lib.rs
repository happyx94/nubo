//! Unofficial async client for the Cloudflare API. Not affiliated with
//! Cloudflare, Inc.
//!
//! Covers accounts, zones, DNS records, Workers KV, Workers scripts (basic),
//! Tunnels and Zero Trust Access apps and policies. See the README for the
//! exact list of endpoints.
//!
//! ```no_run
//! use futures_util::TryStreamExt;
//! use nubo::{Client, dns::DnsRecordParams, zones::ListZones};
//!
//! # async fn run() -> nubo::Result<()> {
//! let client = Client::from_env()?; // CLOUDFLARE_API_TOKEN
//!
//! let zone = client
//!     .zones()
//!     .find_by_name("example.com")
//!     .await?
//!     .expect("zone exists");
//!
//! let record = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap())
//!     .proxied(true)
//!     .comment("managed by nubo");
//! client.dns(&zone.id).upsert(&record).await?;
//!
//! let mut zones = client.zones().stream(ListZones::default());
//! while let Some(z) = zones.try_next().await? {
//!     println!("{} {}", z.id, z.name);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Errors
//!
//! API failures come back as [`Error::Api`] with the `errors[]` entries from
//! the response, so you can match on codes:
//!
//! ```no_run
//! # async fn run(client: nubo::Client, zone_id: &str, rec: nubo::dns::DnsRecordParams) -> nubo::Result<()> {
//! match client.dns(zone_id).create(&rec).await {
//!     Err(e) if e.has_code(81057) => println!("record already exists"),
//!     other => { other?; }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! HTTP 429 responses are retried after `Retry-After` (see [`RetryPolicy`]).
//!
//! # Features
//!
//! - `rustls` (default): TLS through rustls.
//! - `native-tls`: TLS through the platform library.
//!
//! With neither enabled the client cannot make HTTPS requests.

#![warn(missing_docs)]

mod client;
mod endpoints;
mod error;
mod response;

pub use client::{Client, ClientBuilder, Credentials, DEFAULT_BASE_URL, RetryPolicy};
pub use endpoints::{Direction, Match, access, accounts, dns, kv, tunnels, workers, zones};
pub use error::{ApiError, ApiMessage, Error, Result};
pub use response::{Page, ResultInfo};

/// Re-export of the `reqwest` version this crate uses, for
/// [`ClientBuilder::http_client`].
pub use reqwest;
