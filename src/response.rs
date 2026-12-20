//! Response envelope and pagination types.

use std::future::Future;

use futures_util::stream::{self, BoxStream, StreamExt, TryStreamExt};
use serde::{Deserialize, Deserializer};

use crate::error::{ApiError, ApiMessage, Result};

/// The standard `{ success, errors, messages, result, result_info }` envelope.
#[derive(Debug, Deserialize)]
pub(crate) struct Envelope<T> {
    #[serde(default = "default_true")]
    pub success: bool,
    #[serde(default, deserialize_with = "null_default")]
    pub errors: Vec<ApiError>,
    #[serde(default, deserialize_with = "null_default")]
    pub messages: Vec<ApiMessage>,
    #[serde(default = "Option::default")]
    pub result: Option<T>,
    #[serde(default)]
    pub result_info: Option<ResultInfo>,
}

/// Envelope with the result ignored, used to read error bodies.
#[derive(Debug, Deserialize)]
pub(crate) struct ErrorEnvelope {
    #[serde(default, deserialize_with = "null_default")]
    pub errors: Vec<ApiError>,
    #[serde(default, deserialize_with = "null_default")]
    pub messages: Vec<ApiMessage>,
}

fn default_true() -> bool {
    true
}

/// Deserialize `null` as `T::default()`.
pub(crate) fn null_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// The `result_info` object that comes with list responses.
///
/// Page based endpoints fill `page`, `per_page`, `count`, `total_count` and
/// sometimes `total_pages`. Cursor based endpoints (Workers KV keys) fill
/// `cursor` and `count`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[non_exhaustive]
pub struct ResultInfo {
    /// Current page number (1 based).
    #[serde(default)]
    pub page: Option<u32>,
    /// Page size used by the server.
    #[serde(default)]
    pub per_page: Option<u32>,
    /// Number of items on this page.
    #[serde(default)]
    pub count: Option<u64>,
    /// Total items across all pages.
    #[serde(default)]
    pub total_count: Option<u64>,
    /// Total number of pages.
    #[serde(default)]
    pub total_pages: Option<u32>,
    /// Cursor for the next page. Empty or missing on the last page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// One page of a list endpoint.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct Page<T> {
    /// Items on this page.
    pub items: Vec<T>,
    /// Pagination info from the response, if the endpoint sent any.
    pub info: Option<ResultInfo>,
}

impl<T> Page<T> {
    pub(crate) fn new(items: Vec<T>, info: Option<ResultInfo>) -> Self {
        Page { items, info }
    }

    /// Whether a page after `current` (1 based) should exist.
    ///
    /// Uses `total_pages` when present, then `total_count` with `per_page`,
    /// then falls back to "this page was full".
    pub fn has_next_page(&self, current: u32) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let Some(info) = &self.info else {
            return false;
        };
        if let Some(total_pages) = info.total_pages {
            return current < total_pages;
        }
        if let (Some(total), Some(per_page)) = (info.total_count, info.per_page) {
            return u64::from(current) * u64::from(per_page) < total;
        }
        match info.per_page {
            Some(per_page) => self.items.len() as u64 >= u64::from(per_page),
            None => false,
        }
    }

    /// Cursor for the next page, if there is one.
    pub fn next_cursor(&self) -> Option<&str> {
        if self.items.is_empty() {
            return None;
        }
        self.info
            .as_ref()
            .and_then(|i| i.cursor.as_deref())
            .filter(|c| !c.is_empty())
    }
}

impl<T> IntoIterator for Page<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter()
    }
}

/// Stream every item of a page-number paginated endpoint.
pub(crate) fn page_stream<T, F, Fut>(fetch: F) -> BoxStream<'static, Result<T>>
where
    T: Send + 'static,
    F: FnMut(u32) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Page<T>>> + Send + 'static,
{
    stream::try_unfold((fetch, Some(1u32)), |(mut fetch, next)| async move {
        let Some(page_no) = next else {
            return Ok::<_, crate::Error>(None);
        };
        let page = fetch(page_no).await?;
        let next = page.has_next_page(page_no).then(|| page_no + 1);
        Ok(Some((page.items, (fetch, next))))
    })
    .map_ok(|items| stream::iter(items.into_iter().map(Ok)))
    .try_flatten()
    .boxed()
}

/// Stream every item of a cursor paginated endpoint.
pub(crate) fn cursor_stream<T, F, Fut>(fetch: F) -> BoxStream<'static, Result<T>>
where
    T: Send + 'static,
    F: FnMut(Option<String>) -> Fut + Send + 'static,
    Fut: Future<Output = Result<Page<T>>> + Send + 'static,
{
    // State: None = done, Some(cursor) = fetch with this cursor.
    stream::try_unfold(
        (fetch, Some(None::<String>)),
        |(mut fetch, next)| async move {
            let Some(cursor) = next else {
                return Ok::<_, crate::Error>(None);
            };
            let page = fetch(cursor).await?;
            let next = page.next_cursor().map(|c| Some(c.to_owned()));
            Ok(Some((page.items, (fetch, next))))
        },
    )
    .map_ok(|items| stream::iter(items.into_iter().map(Ok)))
    .try_flatten()
    .boxed()
}

/// Marker for "any JSON" results we do not care about.
pub(crate) type Ignored = serde::de::IgnoredAny;
