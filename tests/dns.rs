mod common;

use common::*;
use nubo::Match;
use nubo::dns::{DnsRecordParams, DnsRecordPatch, ListDnsRecords, RecordType, TTL_AUTO};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer};

fn a_record() -> serde_json::Value {
    json!({
        "id": "r1", "name": "www.example.com", "type": "A", "content": "192.0.2.10",
        "proxied": true, "proxiable": true, "ttl": 1, "comment": "web", "tags": ["env:prod"],
        "settings": {}, "meta": {}, "created_on": "2026-01-01T00:00:00Z",
        "modified_on": "2026-01-01T00:00:00Z"
    })
}

#[tokio::test]
async fn list_sends_filters_and_decodes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .and(query_param("type", "A"))
        .and(query_param("name.endswith", ".example.com"))
        .and(query_param("proxied", "true"))
        .and(query_param("tag", "env:prod"))
        .and(query_param("tag_match", "any"))
        .and(query_param("per_page", "100"))
        .respond_with(page(json!([a_record()]), 1, 100, 1))
        .expect(1)
        .mount(&server)
        .await;
    let page = client(&server)
        .dns("z1")
        .list(
            &ListDnsRecords::default()
                .record_type(RecordType::A)
                .name_ends_with(".example.com")
                .proxied(true)
                .tag("env:prod")
                .tag_match(Match::Any)
                .per_page(100),
        )
        .await
        .unwrap();
    let r = &page.items[0];
    assert_eq!(r.record_type, RecordType::A);
    assert_eq!(r.content.as_deref(), Some("192.0.2.10"));
    assert_eq!(r.proxied, Some(true));
    assert_eq!(r.ttl, Some(TTL_AUTO));
    assert_eq!(r.tags, ["env:prod"]);
}

#[tokio::test]
async fn list_all_follows_pages() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .and(query_param("page", "1"))
        .respond_with(page(json!([a_record(), a_record()]), 1, 2, 3))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .and(query_param("page", "2"))
        .respond_with(page(json!([a_record()]), 2, 2, 3))
        .expect(1)
        .mount(&server)
        .await;
    let all = client(&server)
        .dns("z1")
        .list_all(ListDnsRecords::default().per_page(2))
        .await
        .unwrap();
    assert_eq!(all.len(), 3);
}

#[tokio::test]
async fn decodes_structured_and_unknown_types() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .respond_with(page(
            json!([
                {"id": "r1", "name": "_sip._tcp.example.com", "type": "SRV",
                 "data": {"priority": 10, "weight": 5, "port": 5060, "target": "sip.example.com"},
                 "ttl": 300, "comment": null, "tags": null},
                {"id": "r2", "name": "example.com", "type": "MX", "content": "mx.example.com", "priority": 10},
                {"id": "r3", "name": "example.com", "type": "SOMETHINGNEW", "content": "x"}
            ]),
            1,
            100,
            3,
        ))
        .mount(&server)
        .await;
    let page = client(&server)
        .dns("z1")
        .list(&ListDnsRecords::default())
        .await
        .unwrap();
    assert_eq!(page.items[0].record_type, RecordType::Srv);
    assert_eq!(page.items[0].data.as_ref().unwrap()["port"], 5060);
    assert!(page.items[0].tags.is_empty());
    assert_eq!(page.items[1].priority, Some(10));
    assert_eq!(page.items[2].record_type, RecordType::Unknown);
}

#[tokio::test]
async fn create_sends_full_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/zones/z1/dns_records"))
        .and(body_json(json!({
            "name": "www.example.com", "type": "A", "content": "192.0.2.10",
            "ttl": 1, "proxied": true, "comment": "web", "tags": ["env:prod", "team:web"]
        })))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    let rec = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap())
        .ttl(TTL_AUTO)
        .proxied(true)
        .comment("web")
        .tags(["env:prod", "team:web"]);
    let r = client(&server).dns("z1").create(&rec).await.unwrap();
    assert_eq!(r.id, "r1");
}

#[test]
fn typed_constructors_serialize() {
    let cases = [
        (
            DnsRecordParams::aaaa("v6.example.com", "2001:db8::1".parse().unwrap()),
            json!({"name": "v6.example.com", "type": "AAAA", "content": "2001:db8::1"}),
        ),
        (
            DnsRecordParams::cname("www", "example.com").proxied(false),
            json!({"name": "www", "type": "CNAME", "content": "example.com", "proxied": false}),
        ),
        (
            DnsRecordParams::txt("example.com", "v=spf1 -all").ttl(3600),
            json!({"name": "example.com", "type": "TXT", "content": "v=spf1 -all", "ttl": 3600}),
        ),
        (
            DnsRecordParams::mx("example.com", "mx.example.com", 10),
            json!({"name": "example.com", "type": "MX", "content": "mx.example.com", "priority": 10}),
        ),
        (
            DnsRecordParams::ns("sub.example.com", "ns1.example.net"),
            json!({"name": "sub.example.com", "type": "NS", "content": "ns1.example.net"}),
        ),
        (
            DnsRecordParams::ptr("10.2.0.192.in-addr.arpa", "host.example.com"),
            json!({"name": "10.2.0.192.in-addr.arpa", "type": "PTR", "content": "host.example.com"}),
        ),
        (
            DnsRecordParams::srv("_sip._tcp.example.com", 10, 5, 5060, "sip.example.com"),
            json!({"name": "_sip._tcp.example.com", "type": "SRV",
                   "data": {"priority": 10, "weight": 5, "port": 5060, "target": "sip.example.com"}}),
        ),
        (
            DnsRecordParams::caa("example.com", 0, "issue", "letsencrypt.org"),
            json!({"name": "example.com", "type": "CAA",
                   "data": {"flags": 0, "tag": "issue", "value": "letsencrypt.org"}}),
        ),
    ];
    for (params, expected) in cases {
        assert_eq!(serde_json::to_value(&params).unwrap(), expected);
    }
}

#[tokio::test]
async fn get_update_patch_delete() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records/r1"))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/zones/z1/dns_records/r1"))
        .and(body_json(
            json!({"name": "www.example.com", "type": "A", "content": "192.0.2.20"}),
        ))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PATCH"))
        .and(path("/zones/z1/dns_records/r1"))
        .and(body_json(
            json!({"proxied": false, "comment": "moved", "tags": []}),
        ))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/zones/z1/dns_records/r1"))
        .respond_with(ok(json!({"id": "r1"})))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let dns = c.dns("z1");
    dns.get("r1").await.unwrap();
    dns.update(
        "r1",
        &DnsRecordParams::a("www.example.com", "192.0.2.20".parse().unwrap()),
    )
    .await
    .unwrap();
    dns.patch(
        "r1",
        &DnsRecordPatch::default()
            .proxied(false)
            .comment("moved")
            .tags(Vec::<String>::new()),
    )
    .await
    .unwrap();
    dns.delete("r1").await.unwrap();
}

#[tokio::test]
async fn upsert_creates_when_missing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .and(query_param("name", "www.example.com"))
        .and(query_param("type", "A"))
        .respond_with(page(json!([]), 1, 5, 0))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/zones/z1/dns_records"))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    let rec = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap());
    client(&server).dns("z1").upsert(&rec).await.unwrap();
}

#[tokio::test]
async fn upsert_updates_existing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1/dns_records"))
        .respond_with(page(json!([a_record()]), 1, 5, 1))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/zones/z1/dns_records/r1"))
        .respond_with(ok(a_record()))
        .expect(1)
        .mount(&server)
        .await;
    let rec = DnsRecordParams::a("www.example.com", "192.0.2.10".parse().unwrap());
    client(&server).dns("z1").upsert(&rec).await.unwrap();
}

#[tokio::test]
async fn duplicate_record_error_code() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/zones/z1/dns_records"))
        .respond_with(err(400, 81057, "Record already exists."))
        .mount(&server)
        .await;
    let rec = DnsRecordParams::cname("www.example.com", "example.com");
    let e = client(&server).dns("z1").create(&rec).await.unwrap_err();
    assert!(e.has_code(81057));
    assert_eq!(e.status().unwrap().as_u16(), 400);
}
