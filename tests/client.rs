mod common;

use common::*;
use nubo::{Client, Error, RetryPolicy, zones::ListZones};
use serde_json::json;
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn sends_bearer_token_and_user_agent() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/accounts/acc1"))
        .and(header("authorization", "Bearer test-token-123"))
        .and(header_exists("user-agent"))
        .respond_with(ok(
            json!({"id": "acc1", "name": "Acme", "type": "standard"}),
        ))
        .expect(1)
        .mount(&server)
        .await;
    let acc = client(&server).accounts().get("acc1").await.unwrap();
    assert_eq!(acc.id, "acc1");
    assert_eq!(acc.account_type.as_deref(), Some("standard"));
}

#[tokio::test]
async fn sends_legacy_key_headers() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/accounts/acc1"))
        .and(header("x-auth-email", "ops@example.com"))
        .and(header("x-auth-key", "global-key"))
        .respond_with(ok(json!({"id": "acc1", "name": "Acme"})))
        .expect(1)
        .mount(&server)
        .await;
    let c = Client::builder()
        .api_key("ops@example.com", "global-key")
        .base_url(server.uri())
        .build()
        .unwrap();
    c.accounts().get("acc1").await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert!(requests[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn maps_error_envelope_with_codes() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/nope"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({
            "success": false,
            "errors": [
                {"code": 7003, "message": "Could not route", "documentation_url": "https://example.com/doc"},
                {"code": "7000", "message": "No route", "source": {"pointer": "/zone_id"}}
            ],
            "messages": ["plain string message"],
            "result": null
        })))
        .mount(&server)
        .await;
    let e = client(&server).zones().get("nope").await.unwrap_err();
    assert!(e.is_not_found());
    assert!(e.has_code(7003));
    assert!(e.has_code(7000));
    assert_eq!(e.api_errors()[1].pointer.as_deref(), Some("/zone_id"));
    assert_eq!(
        e.api_errors()[0].documentation_url.as_deref(),
        Some("https://example.com/doc")
    );
    match &e {
        Error::Api { messages, .. } => assert_eq!(messages[0].message, "plain string message"),
        other => panic!("unexpected {other:?}"),
    }
    let text = e.to_string();
    assert!(text.contains("7003: Could not route"), "{text}");
}

#[tokio::test]
async fn success_false_with_200_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "success": false, "errors": [{"code": 1000, "message": "bad"}], "messages": [], "result": null
        })))
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert!(matches!(e, Error::Api { .. }));
    assert!(e.has_code(1000));
}

#[tokio::test]
async fn non_json_error_body_still_maps_status() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>bad gateway</html>"))
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert_eq!(e.status().map(|s| s.as_u16()), Some(502));
    assert!(e.api_errors().is_empty());
}

#[tokio::test]
async fn bad_success_body_is_decode_error() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert!(matches!(e, Error::Decode { .. }), "{e:?}");
}

#[tokio::test]
async fn missing_result_is_reported() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ok(json!(null)))
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert!(matches!(e, Error::MissingResult { .. }), "{e:?}");
}

#[tokio::test]
async fn retries_429_after_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ok(json!({"id": "z1", "name": "example.com"})))
        .expect(1)
        .mount(&server)
        .await;
    let z = client(&server).zones().get("z1").await.unwrap();
    assert_eq!(z.name, "example.com");
}

#[tokio::test]
async fn retries_429_post_with_same_body() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/zones"))
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/zones"))
        .and(wiremock::matchers::body_json(
            json!({"name": "example.com", "account": {"id": "acc1"}}),
        ))
        .respond_with(ok(json!({"id": "z1", "name": "example.com"})))
        .expect(1)
        .mount(&server)
        .await;
    client(&server)
        .zones()
        .create(&nubo::zones::CreateZone::new("example.com", "acc1"))
        .await
        .unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn gives_up_after_max_retries() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(
            ResponseTemplate::new(429)
                .insert_header("retry-after", "0")
                .set_body_json(
                    json!({"success": false, "errors": [{"code": 10000, "message": "slow down"}]}),
                ),
        )
        .expect(3)
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    match e {
        Error::RateLimited {
            retry_after,
            errors,
        } => {
            assert_eq!(retry_after, Some(std::time::Duration::ZERO));
            assert_eq!(errors[0].code, 10000);
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn does_not_wait_longer_than_max_wait() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "3600"))
        .expect(1)
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert!(matches!(e, Error::RateLimited { retry_after: Some(d), .. } if d.as_secs() == 3600));
}

#[tokio::test]
async fn huge_retry_after_gives_up_instead_of_panicking() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(
            ResponseTemplate::new(429).insert_header("retry-after", "99999999999999999999999"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let e = client(&server).zones().get("z1").await.unwrap_err();
    assert!(matches!(
        e,
        Error::RateLimited { retry_after: Some(d), .. } if d == std::time::Duration::MAX
    ));
}

#[tokio::test]
async fn retry_disabled() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones/z1"))
        .respond_with(ResponseTemplate::new(429))
        .expect(1)
        .mount(&server)
        .await;
    let c = Client::builder()
        .api_token("t")
        .base_url(server.uri())
        .retry_policy(RetryPolicy::none())
        .build()
        .unwrap();
    let e = c.zones().get("z1").await.unwrap_err();
    assert!(matches!(
        e,
        Error::RateLimited {
            retry_after: None,
            ..
        }
    ));
}

#[tokio::test]
async fn ignores_unknown_fields_and_enum_values() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/zones"))
        .respond_with(page(
            json!([{
                "id": "z1", "name": "example.com", "status": "brand_new_status",
                "type": "future_type", "some_new_field": {"x": 1}, "name_servers": null
            }]),
            1,
            20,
            1,
        ))
        .mount(&server)
        .await;
    let zones = client(&server)
        .zones()
        .list(&ListZones::default())
        .await
        .unwrap();
    assert_eq!(
        zones.items[0].status,
        Some(nubo::zones::ZoneStatus::Unknown)
    );
    assert_eq!(
        zones.items[0].zone_type,
        Some(nubo::zones::ZoneType::Unknown)
    );
    assert!(zones.items[0].name_servers.is_empty());
}

#[test]
fn from_env_requires_credentials() {
    // Only checks the error path; does not touch the network.
    if std::env::var("CLOUDFLARE_API_TOKEN").is_err()
        && std::env::var("CLOUDFLARE_API_KEY").is_err()
    {
        assert!(matches!(Client::from_env(), Err(Error::Config(_))));
    }
}

#[test]
fn missing_credentials_is_config_error() {
    assert!(matches!(Client::builder().build(), Err(Error::Config(_))));
}
