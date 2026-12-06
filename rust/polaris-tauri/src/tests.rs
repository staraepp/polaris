//! Hermetic tests for the pieces the web UI depends on: date encoding,
//! single-use WebSocket tickets, HTTP auth and the Effect-RPC JSON envelopes.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tower::ServiceExt;

use crate::rpc::{encode_exit_die, encode_exit_success};
use crate::server::epoch_to_iso;
use crate::state::AppState;

fn test_state() -> AppState {
    let dir = std::env::temp_dir().join(format!(
        "polaris-tauri-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let store = polaris_core::store::Store::open(dir.join("rust-state.json")).expect("store");
    AppState::with_parts(1234, store, dir.join("ui"), serde_json::json!({}))
}

#[test]
fn epoch_to_iso_matches_known_dates() {
    assert_eq!(epoch_to_iso(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(epoch_to_iso(1_700_000_000), "2023-11-14T22:13:20.000Z");
    // Leap day.
    assert_eq!(epoch_to_iso(1_709_164_800), "2024-02-29T00:00:00.000Z");
}

#[test]
fn tickets_are_single_use() {
    let state = test_state();
    let ticket = state.issue_ticket();
    assert!(state.take_ticket(&ticket));
    assert!(!state.take_ticket(&ticket), "a ticket works once");
    assert!(!state.take_ticket("never-issued"));
}

#[test]
fn rpc_exit_envelopes_match_effect_wire_format() {
    let id = json!(7);
    assert_eq!(
        encode_exit_success(&id, json!({ "ok": true })),
        json!({
            "_tag": "Exit",
            "requestId": 7,
            "exit": { "_tag": "Success", "value": { "ok": true } },
        })
    );
    assert_eq!(
        encode_exit_die(&id, "boom"),
        json!({
            "_tag": "Exit",
            "requestId": 7,
            "exit": {
                "_tag": "Failure",
                "cause": [{ "_tag": "Die", "defect": "boom" }],
            },
        })
    );
}

#[tokio::test]
async fn descriptor_is_public_and_names_the_environment() {
    let state = test_state();
    let response = crate::server::router(state.clone())
        .oneshot(Request::get("/.well-known/t3/environment").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), usize::MAX).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["environmentId"], state.0.environment_id);
    assert_eq!(value["orchestrationProtocolVersion"], 2);
}

#[tokio::test]
async fn auth_session_requires_the_session_token() {
    let state = test_state();
    let app = crate::server::router(state.clone());

    let anonymous = app
        .clone()
        .oneshot(Request::get("/api/auth/session").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = axum::body::to_bytes(anonymous.into_body(), usize::MAX).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["authenticated"], false);

    let authorized = app
        .oneshot(
            Request::get("/api/auth/session")
                .header(header::AUTHORIZATION, format!("Bearer {}", state.0.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body = axum::body::to_bytes(authorized.into_body(), usize::MAX).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(value["authenticated"], true);
}

#[tokio::test]
async fn websocket_ticket_is_minted_only_for_the_session_token() {
    let state = test_state();
    let app = crate::server::router(state.clone());

    let denied = app
        .clone()
        .oneshot(Request::post("/api/auth/websocket-ticket").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::UNAUTHORIZED);

    let granted = app
        .oneshot(
            Request::post("/api/auth/websocket-ticket")
                .header(header::AUTHORIZATION, format!("Bearer {}", state.0.token))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(granted.status(), StatusCode::OK);
    let body = axum::body::to_bytes(granted.into_body(), usize::MAX).await.unwrap();
    let value: Value = serde_json::from_slice(&body).unwrap();
    assert!(value["ticket"].is_string());
}
