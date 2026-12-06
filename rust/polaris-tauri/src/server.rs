//! The loopback server the Tauri window talks to.
//!
//! It does three jobs:
//! - serves the original Polaris web UI (with the desktop bridge injected),
//! - answers the environment HTTP endpoints (descriptor, auth, snapshots),
//! - upgrades `/ws` to the Effect-RPC JSON socket handled in [`crate::rpc`].
//!
//! It binds loopback only and every request that can touch state must carry the
//! per-session bearer token that is handed to the UI at startup.

use std::collections::HashMap;
use std::net::TcpListener;
use std::path::PathBuf;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use serde_json::{Value, json};

use crate::rpc;
use crate::state::AppState;

pub fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

pub fn now_iso() -> String {
    // Milliseconds are dropped: the contracts only need second precision.
    let secs = (now_ms() / 1000) as u64;
    epoch_to_iso(secs)
}

pub fn epoch_to_iso(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's `civil_from_days`: days since 1970-01-01 to a calendar date.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    ((if m <= 2 { y + 1 } else { y }), m as u32, d as u32)
}

pub async fn serve(listener: TcpListener, state: AppState) -> anyhow::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    axum::serve(listener, router(state)).await?;
    Ok(())
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/.well-known/t3/environment", get(descriptor))
        .route("/api/auth/session", get(auth_session))
        .route("/oauth/token", post(token_exchange))
        .route("/api/auth/websocket-ticket", post(websocket_ticket))
        .route("/api/projects", get(projects_snapshot))
        .route("/api/projects/mutate", post(projects_mutate))
        .route("/api/orchestration/shell", get(shell_snapshot))
        .route("/ws", get(ws_upgrade))
        .route("/__polaris/log", post(debug_log))
        .fallback(static_files)
        .layer(axum::middleware::from_fn(log_request))
        .with_state(state)
}

/// Print API traffic in dev builds; asset requests would drown it out.
async fn log_request(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_string();
    let auth = match request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
    {
        Some(value) => format!(" auth={}", value.split_whitespace().next().unwrap_or("?")),
        None => String::new(),
    };
    let response = next.run(request).await;
    if cfg!(debug_assertions) && !path.starts_with("/assets") {
        eprintln!("[http] {method} {path}{auth} -> {}", response.status());
    }
    response
}

// ---------------------------------------------------------------------------
// Environment HTTP API
// ---------------------------------------------------------------------------

fn platform() -> Value {
    let os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "x86_64") {
        "x64"
    } else if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "other"
    };
    json!({ "os": os, "arch": arch })
}

pub fn auth_descriptor() -> Value {
    json!({
        "policy": "desktop-managed-local",
        "bootstrapMethods": ["desktop-bootstrap"],
        "sessionMethods": ["bearer-access-token"],
        "sessionCookieName": "t3_session",
    })
}

pub fn standard_scopes() -> Value {
    json!([
        "orchestration:read",
        "orchestration:operate",
        "terminal:operate",
        "review:write",
        "relay:read"
    ])
}

pub fn descriptor_value(state: &AppState) -> Value {
    json!({
        "environmentId": state.0.environment_id,
        "label": "Polaris",
        "platform": platform(),
        "serverVersion": "5.5.0",
        "orchestrationProtocolVersion": 2,
        "capabilities": {
            "repositoryIdentity": false,
            "connectionProbe": true,
            "attachmentUploads": false,
            "questionAttachments": false,
            "pullRequests": false,
            "pullRequestChecks": false,
            "inlineMessageContext": false,
            "requiredWorktreeBootstrap": false,
        },
    })
}

async fn descriptor(State(state): State<AppState>) -> Json<Value> {
    Json(descriptor_value(&state))
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

fn authorized(state: &AppState, headers: &HeaderMap) -> bool {
    bearer(headers).is_some_and(|token| token == state.0.token)
}

async fn auth_session(State(state): State<AppState>, headers: HeaderMap) -> Json<Value> {
    let ok = authorized(&state, &headers);
    if cfg!(debug_assertions) {
        eprintln!(
            "[auth] session authenticated={ok} presented_len={} expected_len={}",
            bearer(&headers).map(str::len).unwrap_or(0),
            state.0.token.len()
        );
    }
    let mut value = json!({
        "authenticated": ok,
        "auth": auth_descriptor(),
    });
    if ok {
        value["scopes"] = standard_scopes();
        value["sessionMethod"] = json!("bearer-access-token");
        value["expiresAt"] = json!(now_iso());
    }
    Json(value)
}

async fn token_exchange(
    State(state): State<AppState>,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let subject = form.get("subject_token").map(String::as_str).unwrap_or_default();
    if subject != state.0.token {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response();
    }
    Json(json!({
        "access_token": state.0.token,
        "issued_token_type": "urn:ietf:params:oauth:token-type:access_token",
        "token_type": "Bearer",
        "expires_in": 3600,
        "scope": form.get("scope").cloned().unwrap_or_else(|| {
            "orchestration:read orchestration:operate terminal:operate review:write relay:read".to_string()
        }),
    }))
    .into_response()
}

async fn websocket_ticket(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({ "ticket": state.issue_ticket(), "expiresAt": now_iso() })).into_response()
}

fn project_value(project: &polaris_core::model::Project) -> Value {
    json!({
        "id": project.id,
        "title": project.name,
        "workspaceRoot": project.path.display().to_string(),
        "repositoryIdentity": null,
        "faviconPath": null,
        "defaultModelSelection": null,
        "scripts": [],
        "createdAt": epoch_to_iso(project.created_at),
        "updatedAt": epoch_to_iso(project.created_at),
        "deletedAt": null,
    })
}

async fn projects_snapshot(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let store = state.0.store.lock().expect("store");
    let projects: Vec<Value> = store.state.projects.iter().map(project_value).collect();
    Json(json!({ "projects": projects, "updatedAt": now_iso() })).into_response()
}

async fn projects_mutate(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mutation): Json<Value>,
) -> Response {
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let mut store = state.0.store.lock().expect("store");
    let kind = mutation.get("type").and_then(Value::as_str).unwrap_or_default();
    let result = match kind {
        "project.create" => {
            let root = mutation
                .get("workspaceRoot")
                .and_then(Value::as_str)
                .unwrap_or_default();
            store
                .add_project(std::path::Path::new(root))
                .map(|id| store.state.projects.iter().find(|p| p.id == id).map(project_value))
        }
        _ => Err(anyhow::anyhow!("unsupported mutation {kind}")),
    };
    match result {
        Ok(Some(project)) => Json(project).into_response(),
        Ok(None) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        Err(error) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": error.to_string() })),
        )
            .into_response(),
    }
}

async fn shell_snapshot(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if !authorized(&state, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(shell_snapshot_value(&state)).into_response()
}

/// The authoritative shell snapshot: projects and threads from `polaris-core`.
pub fn shell_snapshot_value(state: &AppState) -> Value {
    let store = state.0.store.lock().expect("store");
    let projects: Vec<Value> = store.state.projects.iter().map(orchestration_project).collect();
    let threads: Vec<Value> = store.state.threads.iter().map(orchestration_thread).collect();
    json!({
        "schemaVersion": 1,
        "snapshotSequence": 0,
        "threads": threads,
        "archivedThreads": [],
        "projects": projects,
    })
}

fn orchestration_project(project: &polaris_core::model::Project) -> Value {
    json!({
        "id": project.id,
        "title": project.name,
        "workspaceRoot": project.path.display().to_string(),
        "repositoryIdentity": null,
        "defaultModelSelection": null,
        "scripts": [],
        "createdAt": epoch_to_iso(project.created_at),
        "updatedAt": epoch_to_iso(project.created_at),
    })
}

fn provider_instance(provider: polaris_core::model::ProviderKind) -> &'static str {
    use polaris_core::model::ProviderKind;
    match provider {
        ProviderKind::Claude => "claude",
        ProviderKind::Codex => "codex",
        ProviderKind::OpenCode => "opencode",
    }
}

fn runtime_mode(access: polaris_core::catalog::Access) -> &'static str {
    use polaris_core::catalog::Access;
    match access {
        Access::Supervised => "approval-required",
        Access::AutoEdits => "auto-accept-edits",
        Access::Auto => "auto",
        Access::Full => "full-access",
    }
}

fn orchestration_thread(thread: &polaris_core::model::Thread) -> Value {
    let instance = provider_instance(thread.provider);
    let model = thread
        .model
        .clone()
        .unwrap_or_else(|| thread.provider.models().first().copied().unwrap_or("default").to_string());
    let updated = epoch_to_iso(thread.updated_at);
    json!({
        "createdBy": "user",
        "creationSource": "web",
        "id": thread.id,
        "projectId": thread.project_id,
        "title": thread.title,
        "providerInstanceId": instance,
        "modelSelection": { "instanceId": instance, "model": model },
        "runtimeMode": runtime_mode(thread.access),
        "interactionMode": "default",
        "branch": null,
        "worktreePath": null,
        "lineage": {
            "parentThreadId": null,
            "relationshipToParent": null,
            "rootThreadId": thread.id,
        },
        "forkedFrom": null,
        "activeProviderThreadId": thread.session_id,
        "latestRunId": null,
        "activeRunId": null,
        "status": "idle",
        "pendingRuntimeRequest": null,
        "latestVisibleMessage": null,
        "latestUserMessageAt": null,
        "hasActionableProposedPlan": false,
        "itemCount": thread.messages.len(),
        "visibleItemCount": thread.messages.len(),
        "createdAt": updated,
        "updatedAt": updated,
        "archivedAt": null,
        "settledOverride": null,
        "settledAt": null,
        "deletedAt": null,
    })
}

/// The server lifecycle `welcome` event. The first-run gate treats it as the
/// authoritative statement that the workspace is fully bootstrapped.
pub fn welcome_event(state: &AppState) -> Value {
    let cwd = std::env::current_dir().unwrap_or_default();
    let project_name = cwd
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Polaris".to_string());
    json!({
        "version": 1,
        "sequence": 0,
        "type": "welcome",
        "payload": {
            "environment": descriptor_value(state),
            "cwd": cwd.display().to_string(),
            "projectName": project_name,
            "bootstrapStatus": "complete",
        },
    })
}

// ---------------------------------------------------------------------------
// WebSocket
// ---------------------------------------------------------------------------

#[derive(serde::Deserialize)]
struct WsQuery {
    #[serde(rename = "orchestrationProtocol")]
    orchestration_protocol: Option<String>,
    #[serde(rename = "wsTicket")]
    ws_ticket: Option<String>,
}

async fn ws_upgrade(
    State(state): State<AppState>,
    Query(query): Query<WsQuery>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    if query.orchestration_protocol.as_deref() != Some("2") {
        return (
            StatusCode::UPGRADE_REQUIRED,
            Json(json!({
                "code": "orchestration_protocol_incompatible",
                "message": "Update this client to one that supports orchestration protocol 2.",
                "orchestrationProtocolVersion": 2,
            })),
        )
            .into_response();
    }
    let ticket_ok = query.ws_ticket.as_deref().is_some_and(|t| state.take_ticket(t));
    let bearer_ok = authorized(&state, &headers);
    if !ticket_ok && !bearer_ok {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    ws.on_upgrade(move |socket| rpc::serve_connection(socket, state))
}

// ---------------------------------------------------------------------------
// UI assets
// ---------------------------------------------------------------------------

async fn static_files(State(state): State<AppState>, uri: Uri) -> Response {
    let requested = uri.path().trim_start_matches('/');
    let requested = if requested.is_empty() { "index.html" } else { requested };
    let root = &state.0.ui_dir;

    // Never answer an unknown API path with the SPA shell: a client decoding
    // HTML as JSON is much harder to diagnose than a plain 404.
    if requested.starts_with("api/")
        || requested.starts_with(".well-known/")
        || requested == "ws"
        || requested.starts_with("oauth/")
    {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "code": "not_found", "message": "No such endpoint yet." })),
        )
            .into_response();
    }

    if requested == "index.html" {
        return index_with_bridge(root, &state);
    }

    let candidate = root.join(requested);
    if is_inside(root, &candidate) && candidate.is_file() {
        if let Ok(bytes) = tokio::fs::read(&candidate).await {
            let mime = mime_guess::from_path(&candidate).first_or_octet_stream();
            return (
                [(header::CONTENT_TYPE, mime.as_ref().to_string())],
                bytes,
            )
                .into_response();
        }
    }

    // Single-page app: unknown paths are routes, so hand back the shell.
    if !requested.contains('.') {
        return index_with_bridge(root, &state);
    }
    StatusCode::NOT_FOUND.into_response()
}

fn is_inside(root: &PathBuf, candidate: &PathBuf) -> bool {
    match (root.canonicalize(), candidate.canonicalize()) {
        (Ok(root), Ok(candidate)) => candidate.starts_with(root),
        _ => false,
    }
}

fn index_with_bridge(root: &PathBuf, state: &AppState) -> Response {
    match std::fs::read_to_string(root.join("index.html")) {
        Ok(html) => {
            let script = format!("<script>{}</script>", bridge_script(state));
            let html = if let Some(at) = html.find("<head>") {
                let at = at + "<head>".len();
                format!("{}{}{}", &html[..at], script, &html[at..])
            } else {
                format!("{script}{html}")
            };
            ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], html).into_response()
        }
        Err(error) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Polaris UI is not built yet ({}): {error}", root.display()),
        )
            .into_response(),
    }
}

/// The preload-equivalent for the Tauri shell. Runs before any UI script and
/// exposes the same globals the Electron preload does, backed by this server.
fn bridge_script(state: &AppState) -> String {
    let bootstrap = json!({
        "httpBaseUrl": state.http_base_url(),
        "wsBaseUrl": state.ws_base_url(),
        "token": state.0.token,
        "environmentId": state.0.environment_id,
        "platform": if cfg!(target_os = "windows") { "win32" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" },
        "debug": cfg!(debug_assertions),
    });
    format!(
        "const __POLARIS_TAURI__ = {bootstrap};\n{}",
        include_str!("bridge.js")
    )
}

async fn debug_log(Json(body): Json<Value>) -> StatusCode {
    eprintln!("[web] {body}");
    StatusCode::NO_CONTENT
}
