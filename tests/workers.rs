mod common;

use common::*;
use nubo::workers::ModuleScript;
use serde_json::json;
use wiremock::matchers::{body_string_contains, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer};

const W: &str = "/accounts/acc1/workers/scripts";

#[tokio::test]
async fn list_scripts() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(W))
        .respond_with(ok(json!([
            {"id": "hello", "etag": "e1", "handlers": ["fetch"], "has_modules": true,
             "created_on": "2026-01-01T00:00:00Z", "modified_on": "2026-01-02T00:00:00Z",
             "usage_model": "standard", "placement": {}}
        ])))
        .expect(1)
        .mount(&server)
        .await;
    let scripts = client(&server).workers("acc1").list().await.unwrap();
    assert_eq!(scripts[0].id.as_deref(), Some("hello"));
    assert_eq!(scripts[0].handlers, ["fetch"]);
}

#[tokio::test]
async fn upload_module_multipart() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{W}/hello")))
        .and(body_string_contains("name=\"metadata\""))
        .and(body_string_contains("\"main_module\":\"worker.js\""))
        .and(body_string_contains(
            "\"compatibility_date\":\"2026-01-01\"",
        ))
        .and(body_string_contains(
            "\"compatibility_flags\":[\"nodejs_compat\"]",
        ))
        .and(body_string_contains("\"name\":\"CACHE\""))
        .and(body_string_contains("filename=\"worker.js\""))
        .and(body_string_contains("application/javascript+module"))
        .and(body_string_contains("export default"))
        .respond_with(ok(
            json!({"id": "hello", "etag": "e2", "handlers": ["fetch"], "startup_time_ms": 3}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let script = ModuleScript::new(
        "worker.js",
        "export default { fetch() { return new Response('hi') } }",
    )
    .compatibility_date("2026-01-01")
    .compatibility_flag("nodejs_compat")
    .binding(json!({"type": "kv_namespace", "name": "CACHE", "namespace_id": "ns1"}));
    let res = client(&server)
        .workers("acc1")
        .upload_module("hello", &script)
        .await
        .unwrap();
    assert_eq!(res.etag.as_deref(), Some("e2"));
}

#[tokio::test]
async fn delete_script() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{W}/hello")))
        .and(query_param_is_missing("force"))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{W}/old")))
        .and(query_param("force", "true"))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    c.workers("acc1").delete("hello", false).await.unwrap();
    c.workers("acc1").delete("old", true).await.unwrap();
}

#[tokio::test]
async fn upload_error_maps_codes() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{W}/bad")))
        .respond_with(err(400, 10021, "Uncaught SyntaxError"))
        .mount(&server)
        .await;
    let e = client(&server)
        .workers("acc1")
        .upload_module("bad", &ModuleScript::new("worker.js", "export default {"))
        .await
        .unwrap_err();
    assert!(e.has_code(10021));
}
