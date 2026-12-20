mod common;

use common::*;
use nubo::kv::{KvPair, ListKeys, PutOptions};
use serde_json::json;
use wiremock::matchers::{
    body_bytes, body_json, body_string_contains, header, method, path, query_param,
    query_param_is_missing,
};
use wiremock::{Mock, MockServer, ResponseTemplate};

const NS: &str = "/accounts/acc1/storage/kv/namespaces";

#[tokio::test]
async fn namespaces_crud() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(NS))
        .and(query_param("page", "1"))
        .respond_with(page(
            json!([{"id": "ns1", "title": "cache", "supports_url_encoding": true}]),
            1,
            20,
            1,
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(NS))
        .and(body_json(json!({"title": "sessions"})))
        .respond_with(ok(json!({"id": "ns2", "title": "sessions"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{NS}/ns2")))
        .and(body_json(json!({"title": "sessions-v2"})))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns2")))
        .respond_with(ok(json!({"id": "ns2", "title": "sessions-v2"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{NS}/ns2")))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let kv = c.kv("acc1");
    let all = kv.list_all_namespaces().await.unwrap();
    assert_eq!(all[0].title, "cache");
    let ns = kv.create_namespace("sessions").await.unwrap();
    assert_eq!(ns.id, "ns2");
    kv.rename_namespace("ns2", "sessions-v2").await.unwrap();
    assert_eq!(kv.get_namespace("ns2").await.unwrap().title, "sessions-v2");
    kv.delete_namespace("ns2").await.unwrap();
}

fn keys_page(names: &[&str], cursor: &str) -> ResponseTemplate {
    let result: Vec<_> = names.iter().map(|n| json!({"name": n})).collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "success": true, "errors": [], "messages": [],
        "result": result,
        "result_info": {"count": names.len(), "cursor": cursor}
    }))
}

#[tokio::test]
async fn keys_follow_cursor() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/keys")))
        .and(query_param("prefix", "user:"))
        .and(query_param_is_missing("cursor"))
        .respond_with(keys_page(&["user:1", "user:2"], "abc"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/keys")))
        .and(query_param("prefix", "user:"))
        .and(query_param("cursor", "abc"))
        .respond_with(keys_page(&["user:3"], ""))
        .expect(1)
        .mount(&server)
        .await;
    let keys = client(&server)
        .kv("acc1")
        .list_all_keys("ns1", Some("user:"))
        .await
        .unwrap();
    let names: Vec<_> = keys.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["user:1", "user:2", "user:3"]);
}

#[tokio::test]
async fn list_keys_single_page_with_limit() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/keys")))
        .and(query_param("limit", "10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": true, "errors": [], "messages": [],
            "result": [{"name": "a", "expiration": 1900000000u64, "metadata": {"v": 1}}],
            "result_info": {"count": 1, "cursor": "next"}
        })))
        .mount(&server)
        .await;
    let c = client(&server);
    let page = c
        .kv("acc1")
        .list_keys("ns1", &ListKeys::default().limit(10))
        .await
        .unwrap();
    assert_eq!(page.next_cursor(), Some("next"));
    assert_eq!(page.items[0].expiration, Some(1_900_000_000));
    assert_eq!(page.items[0].metadata, Some(json!({"v": 1})));
}

#[tokio::test]
async fn get_value_bytes_and_missing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/values/dir%2Ffile.txt")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"\x00\x01raw".to_vec()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/values/missing")))
        .respond_with(err(404, 10009, "get: 'key not found'"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/bad/values/k")))
        .respond_with(err(404, 10013, "namespace not found"))
        .mount(&server)
        .await;
    let c = client(&server);
    let kv = c.kv("acc1");
    let v = kv.get("ns1", "dir/file.txt").await.unwrap().unwrap();
    assert_eq!(&v[..], b"\x00\x01raw");
    assert!(kv.get("ns1", "missing").await.unwrap().is_none());
    let e = kv.get("bad", "k").await.unwrap_err();
    assert!(e.has_code(10013));
}

#[tokio::test]
async fn put_raw_value_with_ttl() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{NS}/ns1/values/greeting")))
        .and(query_param("expiration_ttl", "300"))
        .and(query_param_is_missing("expiration"))
        .and(header("content-type", "application/octet-stream"))
        .and(body_bytes(b"hello".to_vec()))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .kv("acc1")
        .put(
            "ns1",
            "greeting",
            "hello",
            &PutOptions::default().expiration_ttl(300),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn put_with_metadata_uses_multipart() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{NS}/ns1/values/k")))
        .and(body_string_contains("name=\"value\""))
        .and(body_string_contains("name=\"metadata\""))
        .and(body_string_contains("{\"owner\":\"ops\"}"))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .kv("acc1")
        .put(
            "ns1",
            "k",
            b"v".to_vec(),
            &PutOptions::default().metadata(json!({"owner": "ops"})),
        )
        .await
        .unwrap();
    let req = &server.received_requests().await.unwrap()[0];
    let ct = req.headers.get("content-type").unwrap().to_str().unwrap();
    assert!(ct.starts_with("multipart/form-data"), "{ct}");
}

#[tokio::test]
async fn delete_and_metadata() {
    let server = MockServer::start().await;
    Mock::given(method("DELETE"))
        .and(path(format!("{NS}/ns1/values/k")))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/metadata/k")))
        .respond_with(ok(json!({"owner": "ops"})))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/metadata/plain")))
        .respond_with(ok(json!(null)))
        .mount(&server)
        .await;
    let c = client(&server);
    let kv = c.kv("acc1");
    kv.delete("ns1", "k").await.unwrap();
    assert_eq!(
        kv.get_metadata("ns1", "k").await.unwrap(),
        Some(json!({"owner": "ops"}))
    );
    assert_eq!(kv.get_metadata("ns1", "plain").await.unwrap(), None);
}

#[tokio::test]
async fn bulk_put_and_delete() {
    let server = MockServer::start().await;
    Mock::given(method("PUT"))
        .and(path(format!("{NS}/ns1/bulk")))
        .and(body_json(json!([
            {"key": "a", "value": "1"},
            {"key": "b", "value": "Ag==", "base64": true, "expiration_ttl": 120, "metadata": {"x": 1}}
        ])))
        .respond_with(ok(json!({"successful_key_count": 2, "unsuccessful_keys": []})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{NS}/ns1/bulk/delete")))
        .and(body_json(json!(["a", "b"])))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    let c = client(&server);
    let kv = c.kv("acc1");
    let res = kv
        .bulk_put(
            "ns1",
            &[
                KvPair::new("a", "1"),
                KvPair::new("b", "Ag==")
                    .base64(true)
                    .expiration_ttl(120)
                    .metadata(json!({"x": 1})),
            ],
        )
        .await
        .unwrap();
    assert_eq!(res.successful_key_count, Some(2));
    let res = kv.bulk_delete("ns1", &["a", "b"]).await.unwrap();
    assert_eq!(res.successful_key_count, None);
}

#[tokio::test]
async fn get_text_rejects_invalid_utf8() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{NS}/ns1/values/bin")))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![0xff, 0xfe]))
        .mount(&server)
        .await;
    let e = client(&server)
        .kv("acc1")
        .get_text("ns1", "bin")
        .await
        .unwrap_err();
    assert!(matches!(e, nubo::Error::InvalidUtf8(_)), "{e:?}");
}
