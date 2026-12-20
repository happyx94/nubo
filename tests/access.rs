mod common;

use common::*;
use nubo::access::{AccessAppParams, AccessRule, Decision, ListApps, PolicyParams};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, MockServer};

const A: &str = "/accounts/acc1/access";

fn app() -> serde_json::Value {
    json!({
        "id": "app1", "name": "Grafana", "domain": "grafana.example.com", "type": "self_hosted",
        "aud": "aud-tag", "session_duration": "12h", "allowed_idps": [],
        "auto_redirect_to_identity": false, "policies": [{"id": "pol1", "precedence": 1}],
        "created_at": "2026-01-01T00:00:00Z", "updated_at": "2026-01-01T00:00:00Z",
        "app_launcher_visible": true, "cors_headers": {"allow_all_origins": true}
    })
}

fn policy() -> serde_json::Value {
    json!({
        "id": "pol1", "name": "Staff", "decision": "allow",
        "include": [{"email_domain": {"domain": "example.com"}}],
        "exclude": [], "require": [{"geo": {"country_code": "US"}}],
        "reusable": true, "app_count": 1, "created_at": "2026-01-01T00:00:00Z",
        "purpose_justification_required": false
    })
}

#[tokio::test]
async fn apps_crud() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{A}/apps")))
        .and(query_param("domain", "grafana.example.com"))
        .respond_with(page(json!([app()]), 1, 25, 1))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{A}/apps")))
        .and(body_json(json!({
            "name": "Grafana", "domain": "grafana.example.com", "type": "self_hosted",
            "session_duration": "12h", "policies": [{"id": "pol1", "precedence": 1}, {"id": "pol2", "precedence": 2}],
            "app_launcher_visible": true
        })))
        .respond_with(ok(app()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{A}/apps/app1")))
        .respond_with(ok(app()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{A}/apps/app1")))
        .and(body_json(
            json!({"name": "Grafana 2", "domain": "grafana.example.com", "type": "self_hosted"}),
        ))
        .respond_with(ok(app()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{A}/apps/app1")))
        .respond_with(ok(json!({"id": "app1"})))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let access = c.access("acc1");
    let apps = access
        .list_all_apps(ListApps::default().domain("grafana.example.com"))
        .await
        .unwrap();
    assert_eq!(apps[0].aud.as_deref(), Some("aud-tag"));
    assert_eq!(apps[0].extra["cors_headers"]["allow_all_origins"], true);

    let params = AccessAppParams::self_hosted("Grafana", "grafana.example.com")
        .session_duration("12h")
        .policy_ids(["pol1", "pol2"])
        .field("app_launcher_visible", json!(true));
    access.create_app(&params).await.unwrap();
    access.get_app("app1").await.unwrap();
    access
        .update_app(
            "app1",
            &AccessAppParams::self_hosted("Grafana 2", "grafana.example.com"),
        )
        .await
        .unwrap();
    access.delete_app("app1").await.unwrap();
}

#[tokio::test]
async fn reusable_policies_crud() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{A}/policies")))
        .respond_with(page(json!([policy()]), 1, 25, 1))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{A}/policies")))
        .and(body_json(json!({
            "name": "Staff", "decision": "allow",
            "include": [{"email_domain": {"domain": "example.com"}}, {"email": {"email": "contractor@example.org"}}],
            "exclude": [{"ip": {"ip": "203.0.113.0/24"}}],
            "require": [{"any_valid_service_token": {}}],
            "session_duration": "8h"
        })))
        .respond_with(ok(policy()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("{A}/policies/pol1")))
        .respond_with(ok(policy()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{A}/policies/pol1")))
        .and(body_json(
            json!({"name": "Everyone", "decision": "bypass", "include": [{"everyone": {}}]}),
        ))
        .respond_with(ok(policy()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{A}/policies/pol1")))
        .respond_with(ok(json!({"id": "pol1"})))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let access = c.access("acc1");
    let all = access.list_all_policies().await.unwrap();
    assert_eq!(all[0].decision, Some(Decision::Allow));
    assert_eq!(
        all[0].require[0],
        AccessRule::raw(json!({"geo": {"country_code": "US"}}))
    );
    assert_eq!(all[0].extra["purpose_justification_required"], false);

    let params = PolicyParams::new(
        "Staff",
        Decision::Allow,
        [
            AccessRule::email_domain("example.com"),
            AccessRule::email("contractor@example.org"),
        ],
    )
    .exclude(AccessRule::ip("203.0.113.0/24"))
    .require(AccessRule::any_valid_service_token())
    .session_duration("8h");
    access.create_policy(&params).await.unwrap();
    access.get_policy("pol1").await.unwrap();
    access
        .update_policy(
            "pol1",
            &PolicyParams::new("Everyone", Decision::Bypass, [AccessRule::everyone()]),
        )
        .await
        .unwrap();
    access.delete_policy("pol1").await.unwrap();
}

#[tokio::test]
async fn app_scoped_policies() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("{A}/apps/app1/policies")))
        .respond_with(page(json!([policy()]), 1, 25, 1))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("{A}/apps/app1/policies")))
        .and(body_json(json!({
            "name": "Tokens", "decision": "non_identity",
            "include": [{"service_token": {"token_id": "tok1"}}], "precedence": 2
        })))
        .respond_with(ok(policy()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path(format!("{A}/apps/app1/policies/pol1")))
        .respond_with(ok(policy()))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{A}/apps/app1/policies/pol1")))
        .respond_with(ok(json!({"id": "pol1"})))
        .expect(1)
        .mount(&server)
        .await;

    let c = client(&server);
    let access = c.access("acc1");
    assert_eq!(access.list_app_policies("app1").await.unwrap().len(), 1);
    let p = PolicyParams::new(
        "Tokens",
        Decision::NonIdentity,
        [AccessRule::service_token("tok1")],
    )
    .precedence(2);
    access.create_app_policy("app1", &p).await.unwrap();
    access.update_app_policy("app1", "pol1", &p).await.unwrap();
    access.delete_app_policy("app1", "pol1").await.unwrap();
}

#[test]
fn rule_constructors() {
    assert_eq!(AccessRule::group("g1").0, json!({"group": {"id": "g1"}}));
    assert_eq!(
        AccessRule::email_list("l1").0,
        json!({"email_list": {"id": "l1"}})
    );
}
