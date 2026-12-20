mod common;

use common::*;
use nubo::tunnels::{
    ConfigSource, CreateTunnel, IngressRule, ListTunnels, OriginRequest, TunnelConfig, TunnelStatus,
};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer};

const T: &str = "/accounts/acc1/cfd_tunnel";
const TID: &str = "f70ff985-a4ef-4643-bbbc-4a0ed4fc8415";

fn tunnel() -> serde_json::Value {
    json!({
        "id": TID, "name": "web", "account_tag": "acc1", "status": "healthy",
        "config_src": "cloudflare", "remote_config": true, "tun_type": "cfd_tunnel",
        "connections": [{"colo_name": "ams01"}], "created_at": "2026-01-01T00:00:00Z",
        "deleted_at": null, "metadata": {}
    })
}

#[tokio::test]
async fn list_filters_and_paginate() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(T))
        .and(query_param("is_deleted", "false"))
        .and(query_param("status", "healthy"))
        .and(query_param("page", "1"))
        .respond_with(page(json!([tunnel()]), 1, 1, 2))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(T))
        .and(query_param("page", "2"))
        .respond_with(page(json!([tunnel()]), 2, 1, 2))
        .expect(1)
        .mount(&server)
        .await;
    let all = client(&server)
        .tunnels("acc1")
        .list_all(
            ListTunnels::default()
                .is_deleted(false)
                .status(TunnelStatus::Healthy),
        )
        .await
        .unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].config_src, Some(ConfigSource::Cloudflare));
    assert_eq!(all[0].connections.len(), 1);
}

#[tokio::test]
async fn create_get_delete_token() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(T))
        .and(body_json(
            json!({"name": "web", "config_src": "cloudflare"}),
        ))
        .respond_with(ok(tunnel()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{T}/{TID}")))
        .respond_with(ok(tunnel()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{T}/{TID}/token")))
        .respond_with(ok(json!("eyJhIjoiYWNjMSJ9")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{T}/{TID}/connections")))
        .respond_with(ok(json!(null)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{T}/{TID}")))
        .respond_with(ok(tunnel()))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let t = c.tunnels("acc1");
    let created = t
        .create(&CreateTunnel::new("web").remotely_managed())
        .await
        .unwrap();
    assert_eq!(created.status, Some(TunnelStatus::Healthy));
    t.get(TID).await.unwrap();
    let token = t.token(TID).await.unwrap();
    assert_eq!(token.expose(), "eyJhIjoiYWNjMSJ9");
    assert!(!format!("{token:?}").contains("eyJ"));
    t.delete_connections(TID).await.unwrap();
    t.delete(TID).await.unwrap();
}

#[test]
fn create_tunnel_debug_hides_secret() {
    let p = CreateTunnel::new("web").tunnel_secret("c2VjcmV0LXNlY3JldC1zZWNyZXQtc2VjcmV0IQ==");
    let dbg = format!("{p:?}");
    assert!(!dbg.contains("c2Vj"), "{dbg}");
    let body = serde_json::to_value(&p).unwrap();
    assert_eq!(
        body["tunnel_secret"],
        "c2VjcmV0LXNlY3JldC1zZWNyZXQtc2VjcmV0IQ=="
    );
}

#[tokio::test]
async fn configuration_round_trip() {
    let server = MockServer::start().await;
    let stored = json!({
        "tunnel_id": TID, "account_id": "acc1", "version": 3, "source": "cloudflare",
        "created_at": "2026-01-01T00:00:00Z",
        "config": {
            "ingress": [
                {"hostname": "app.example.com", "service": "http://localhost:8080",
                 "originRequest": {"noTLSVerify": true, "connectTimeout": 10, "futureKnob": "x"}},
                {"service": "http_status:404"}
            ],
            "originRequest": {"httpHostHeader": "app.internal"},
            "warp-routing": {"enabled": false}
        }
    });
    Mock::given(method("GET"))
        .and(path(format!("{T}/{TID}/configurations")))
        .respond_with(ok(stored.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{T}/{TID}/configurations")))
        .and(body_json(json!({"config": stored["config"]})))
        .respond_with(ok(stored.clone()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{T}/{TID}/configurations")))
        .and(body_json(json!({"config": {"ingress": [
            {"hostname": "api.example.com", "service": "http://localhost:9000", "path": "^/v1/",
             "originRequest": {"matchSNItoHost": true, "http2Origin": true}},
            {"service": "http_status:404"}
        ]}})))
        .respond_with(ok(stored.clone()))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let t = c.tunnels("acc1");
    let got = t.get_configuration(TID).await.unwrap();
    assert_eq!(got.version, Some(3));
    let config = got.config.unwrap();
    let rule = &config.ingress[0];
    let origin = rule.origin_request.as_ref().unwrap();
    assert_eq!(origin.no_tls_verify, Some(true));
    assert_eq!(origin.extra["futureKnob"], "x");
    assert!(config.ingress[1].hostname.is_none());
    // Unchanged config goes back byte-for-byte equal, unknown keys included.
    t.put_configuration(TID, &config).await.unwrap();

    let origin = OriginRequest::default()
        .match_sni_to_host(true)
        .http2_origin(true);
    let fresh = TunnelConfig::new(vec![
        IngressRule::new("api.example.com", "http://localhost:9000")
            .path("^/v1/")
            .origin_request(origin),
        IngressRule::catch_all("http_status:404"),
    ]);
    t.put_configuration(TID, &fresh).await.unwrap();
}
