mod common;

use common::*;
use futures_util::TryStreamExt;
use nubo::accounts::ListAccounts;
use nubo::zones::{CreateZone, ListZones, ZoneStatus, ZoneType};
use nubo::{Direction, Match};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer};

#[tokio::test]
async fn accounts_list_and_paginate() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/accounts"))
        .and(query_param("page", "1"))
        .and(query_param("per_page", "2"))
        .and(query_param("direction", "desc"))
        .respond_with(page(
            json!([{"id": "a1", "name": "One"}, {"id": "a2", "name": "Two"}]),
            1,
            2,
            3,
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/accounts"))
        .and(query_param("page", "2"))
        .respond_with(page(json!([{"id": "a3", "name": "Three"}]), 2, 2, 3))
        .expect(1)
        .mount(&server)
        .await;
    let all = client(&server)
        .accounts()
        .list_all(
            ListAccounts::default()
                .per_page(2)
                .direction(Direction::Desc),
        )
        .await
        .unwrap();
    let ids: Vec<_> = all.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["a1", "a2", "a3"]);
}

#[tokio::test]
async fn zones_list_sends_filters() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones"))
        .and(query_param("name", "example.com"))
        .and(query_param("status", "active"))
        .and(query_param("type", "full"))
        .and(query_param("account.id", "acc1"))
        .and(query_param("match", "all"))
        .and(query_param("page", "3"))
        .and(query_param_is_missing("direction"))
        .respond_with(page(json!([]), 3, 20, 0))
        .expect(1)
        .mount(&server)
        .await;
    let page = client(&server)
        .zones()
        .list(
            &ListZones::default()
                .name("example.com")
                .status(ZoneStatus::Active)
                .zone_type(ZoneType::Full)
                .account_id("acc1")
                .match_mode(Match::All)
                .page(3),
        )
        .await
        .unwrap();
    assert!(page.items.is_empty());
    assert!(!page.has_next_page(3));
}

#[tokio::test]
async fn zones_stream_uses_total_pages() {
    let server = MockServer::start().await;
    for p in 1..=2u32 {
        Mock::given(method("GET"))
            .and(path("/zones"))
            .and(query_param("page", p.to_string()))
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_json(json!({
                "success": true, "errors": [], "messages": [],
                "result": [{"id": format!("z{p}"), "name": format!("{p}.example.com"), "status": "active"}],
                "result_info": {"page": p, "per_page": 1, "count": 1, "total_pages": 2}
            })))
            .expect(1)
            .mount(&server)
            .await;
    }
    let zones: Vec<_> = client(&server)
        .zones()
        .stream(ListZones::default())
        .try_collect()
        .await
        .unwrap();
    assert_eq!(zones.len(), 2);
    assert_eq!(zones[1].id, "z2");
}

#[tokio::test]
async fn zones_stream_stops_on_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones"))
        .respond_with(err(403, 9109, "Unauthorized"))
        .mount(&server)
        .await;
    let e = client(&server)
        .zones()
        .list_all(ListZones::default())
        .await
        .unwrap_err();
    assert!(e.has_code(9109));
}

#[tokio::test]
async fn zone_get_create_delete() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ok(json!({
            "id": "z1", "name": "example.com", "status": "pending", "type": "full",
            "paused": false, "name_servers": ["a.ns.example.net", "b.ns.example.net"],
            "account": {"id": "acc1", "name": "Acme"}, "plan": {"id": "p", "name": "Free Website"},
            "development_mode": 0
        })))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/zones"))
        .and(body_json(
            json!({"name": "example.com", "account": {"id": "acc1"}, "type": "partial"}),
        ))
        .respond_with(ok(
            json!({"id": "z1", "name": "example.com", "type": "partial"}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path("/zones/z1"))
        .respond_with(ok(json!({"id": "z1"})))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let z = c.zones().get("z1").await.unwrap();
    assert_eq!(z.status, Some(ZoneStatus::Pending));
    assert_eq!(z.name_servers.len(), 2);
    assert_eq!(z.account.unwrap().name.as_deref(), Some("Acme"));

    let created = c
        .zones()
        .create(&CreateZone::new("example.com", "acc1").zone_type(ZoneType::Partial))
        .await
        .unwrap();
    assert_eq!(created.zone_type, Some(ZoneType::Partial));
    c.zones().delete("z1").await.unwrap();
}

#[tokio::test]
async fn zone_find_by_name() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones"))
        .and(query_param("name", "example.com"))
        .respond_with(page(json!([{"id": "z1", "name": "example.com"}]), 1, 5, 1))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/zones"))
        .and(query_param("name", "missing.example"))
        .respond_with(page(json!([]), 1, 5, 0))
        .mount(&server)
        .await;
    let c = client(&server);
    assert_eq!(
        c.zones()
            .find_by_name("example.com")
            .await
            .unwrap()
            .unwrap()
            .id,
        "z1"
    );
    assert!(
        c.zones()
            .find_by_name("missing.example")
            .await
            .unwrap()
            .is_none()
    );
}
