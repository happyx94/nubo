#![allow(dead_code)]

use std::time::Duration;

use nubo::{Client, RetryPolicy};
use serde_json::{Value, json};
use wiremock::{MockServer, ResponseTemplate};

pub const TOKEN: &str = "test-token-123";

/// Client pointed at the mock server, with fast retries.
pub fn client(server: &MockServer) -> Client {
    Client::builder()
        .api_token(TOKEN)
        .base_url(server.uri())
        .retry_policy(
            RetryPolicy::default()
                .max_retries(2)
                .max_wait(Duration::from_secs(2))
                .initial_backoff(Duration::from_millis(5)),
        )
        .build()
        .unwrap()
}

/// `{ success: true, result }` envelope.
pub fn ok(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "success": true,
        "errors": [],
        "messages": [],
        "result": result,
    }))
}

/// Page-number list envelope.
pub fn page(items: Value, page: u32, per_page: u32, total_count: u64) -> ResponseTemplate {
    let count = items.as_array().map(|a| a.len()).unwrap_or(0);
    ResponseTemplate::new(200).set_body_json(json!({
        "success": true,
        "errors": [],
        "messages": [],
        "result": items,
        "result_info": {
            "page": page,
            "per_page": per_page,
            "count": count,
            "total_count": total_count,
        },
    }))
}

/// Error envelope.
pub fn err(status: u16, code: u32, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({
        "success": false,
        "errors": [{ "code": code, "message": message }],
        "messages": [],
        "result": null,
    }))
}
