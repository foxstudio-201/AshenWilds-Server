use crate::config::LauncherConfig;
use crate::github::{check_branch, sync_from_github};
use crate::metrics::{MetricsPoint, PlayerInfo, ServerStatus};
use crate::process::{AppState, LogEntry};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};

use std::sync::Arc;

const INDEX_HTML: &str = include_str!("../../../ui/index.html");
const APP_CSS: &str = include_str!("../../../ui/app.css");
const APP_JS: &str = include_str!("../../../ui/app.js");

#[derive(Serialize)]
struct InitialStateResponse {
    status: ServerStatus,
    config: LauncherConfig,
    metrics: MetricsPoint,
    history: Vec<MetricsPoint>,
    players: Vec<PlayerInfo>,
    logs: Vec<LogEntry>,
    binary_exists: bool,
    binary_path: String,
    platform: &'static str,
    syncing: bool,
    game_domain: Option<String>,
    panel_domain: Option<String>,
    public_ip: Option<String>,
    managed: bool,
}

#[derive(Deserialize)]
struct CommandBody {
    command: String,
}

#[derive(Deserialize)]
struct ChatBody {
    message: String,
}

#[derive(Deserialize)]
struct PlayerActionBody {
    player: String,
    action: String,
    reason: Option<String>,
}

pub(crate) fn check_auth(state: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let Some(expected) = state.panel_token.as_deref() else {
        let host = headers.get("host").and_then(|v| v.to_str().ok()).unwrap_or_default();
        let local = host.split(':').next().is_some_and(|v| v == "127.0.0.1" || v == "localhost");
        let foreign = headers.get("origin").is_some_and(|value| value != format!("http://{host}").as_str());
        return if local && !foreign { Ok(()) } else { Err(StatusCode::FORBIDDEN) };
    };
    if expected.is_empty() {
        return Ok(());
    }
    if let Some(auth) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        if let Some(tok) = auth.strip_prefix("Bearer ") {
            if tok == expected {
                return Ok(());
            }
        }
    }
    Err(StatusCode::UNAUTHORIZED)
}

pub fn build_router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/app.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/brand.png", get(|| async { ([("content-type","image/png")],include_bytes!("../../../ui/AshenWilds.png").as_slice()) }))
        .route("/api/files", get(crate::files::list))
        .route("/api/files/download", get(crate::files::download))
        .route("/api/files/upload", post(crate::files::upload))
        .route("/api/files/folder", post(crate::files::folder))
        .route("/api/files/delete", post(crate::files::remove))
        .route("/api/updates/check", get(github_check))
        .route("/api/updates/sync", post(github_sync))
        .route("/api/state", get(get_state))
        .route("/api/config", post(update_config))
        .route("/api/server/start", post(start_server))
        .route("/api/server/stop", post(stop_server))
        .route("/api/server/restart", post(restart_server))
        .route("/api/server/command", post(send_command))
        .route("/api/server/chat", post(send_chat))
        .route("/api/players/action", post(player_action))
        .route("/api/github/check", get(github_check))
        .route("/api/github/sync", post(github_sync))
        .route("/ws", get(ws_handler))
        .with_state(state)
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_css() -> Response {
    ([("content-type", "text/css; charset=utf-8")], APP_CSS).into_response()
}

async fn serve_js() -> Response {
    (
        [("content-type", "application/javascript; charset=utf-8")],
        APP_JS,
    )
        .into_response()
}

async fn get_state(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<InitialStateResponse>, StatusCode> {
    check_auth(&state, &headers)?;
    let status = *state.status.read().await;
    let config = state.config.read().await.clone().masked();
    let binary = config.resolve_binary(&state.data_dir);
    let (metrics, history, players) = {
        let m = state.metrics.lock().await;
        (
            m.latest.clone(),
            m.history.iter().cloned().collect(),
            m.players.clone(),
        )
    };
    let syncing = *state.syncing.read().await;
    let logs = if !matches!(status,ServerStatus::Stopped) {
        state.logs.read().await.iter().cloned().collect()
    } else { Vec::new() };
    Ok(Json(InitialStateResponse {
        status,
        config,
        metrics,
        history,
        players,
        logs,
        binary_exists: binary.exists(),
        binary_path: binary.display().to_string(),
        platform: if cfg!(windows) { "windows" } else { "linux" },
        syncing,
        game_domain: std::env::var("ASHEN_GAME_DOMAIN").ok(),
        panel_domain: std::env::var("ASHEN_PANEL_DOMAIN").ok(),
        public_ip: std::env::var("ASHEN_PUBLIC_IP").ok(),
        managed: std::env::var_os("ASHEN_MANAGED_VPS").is_some(),
    }))
}

async fn update_config(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(mut next): Json<LauncherConfig>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    let _operation = state.operation.try_lock().map_err(|_| (StatusCode::CONFLICT,"Server operation in progress".into()))?;
    next.normalize_hosts().map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    if !(1..=64).contains(&next.max_players) || !(20..=60).contains(&next.tick_rate) ||
        !(7..=1024).contains(&next.view_distance) || !(1..=86400).contains(&next.autosave) ||
        !matches!(next.game_mode.as_str(), "creative"|"survival"|"adventure") || next.port == 0 ||
        next.password.len()>128 || next.password.bytes().any(|b| !(32..127).contains(&b)) ||
        next.server_name.trim().is_empty() || next.server_name.len()>96 || next.server_name.contains(['\n','\r']) ||
        next.world_name.trim().is_empty() || next.world_name.len()>96 || next.world_name.contains(['\n','\r']) ||
        next.world_seed.len()>24 || (!next.world_seed.is_empty() && next.world_seed.parse::<i64>().is_err()) {
        return Err((StatusCode::BAD_REQUEST, "Invalid server settings".into()));
    }
    {
        let cfg=state.config.read().await;
        if next.install_dir!=cfg.install_dir && state.runtime.lock().await.child.is_some() {
            return Err((StatusCode::CONFLICT, "Stop the server before changing the install directory.".into()));
        }
        if next.github_token=="********" { next.github_token=cfg.github_token.clone(); }
        if next.password=="********" { next.password=cfg.password.clone(); }
        if cfg.github_repo == next.github_repo && cfg.github_branch == next.github_branch && cfg.install_dir == next.install_dir {
            next.installed_commit=cfg.installed_commit.clone();
            next.installed_manifest_hash=cfg.installed_manifest_hash.clone();
        } else {
            next.installed_commit.clear();
            next.installed_manifest_hash.clear();
        }
    }
    if std::env::var_os("ASHEN_MANAGED_VPS").is_some() {
        let cfg=state.config.read().await;
        if next.custom_binary!=cfg.custom_binary || next.install_dir!=cfg.install_dir || next.bind_address!="127.0.0.1" ||
            next.github_repo!=cfg.github_repo || next.github_branch!=cfg.github_branch || next.extra_args!=cfg.extra_args ||
            !next.github_token.is_empty() || next.world_file.contains("..") || !next.world_file.starts_with("worlds/") {
            return Err((StatusCode::BAD_REQUEST,"The VPS uses a fixed server directory, local gateway and public release channel.".into()));
        }
    }
    next.save(&state.data_dir)
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    *state.config.write().await = next.clone();
    let _ = state.events.send(crate::process::WsEvent::ConfigUpdated(next.masked()));
    state
        .push_log("INFO", "launcher", "Configuration saved.")
        .await;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn start_server(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    tokio::spawn(async move { state.start_server().await }).await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn stop_server(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    state
        .stop_server()
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn restart_server(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    tokio::spawn(async move { state.restart_server().await }).await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn send_command(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<CommandBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    state
        .send_command(&body.command)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn send_chat(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<ChatBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    state
        .send_chat(&body.message)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn player_action(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<PlayerActionBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    let player=serde_json::to_string(&body.player).map_err(|_|(StatusCode::BAD_REQUEST,"Invalid player".to_string()))?;
    let cmd = match body.action.as_str() {
        "kick" => format!(
            "kick {} {}",
            player,
            body.reason.unwrap_or_else(|| "Removed by admin".into())
        ),
        "ban" => format!(
            "ban {} {}",
            player,
            body.reason.unwrap_or_else(|| "Banned by admin".into())
        ),
        "op" | "deop" | "pardon" => format!("{} {}", body.action, player),
        _ => return Err((StatusCode::BAD_REQUEST, "Unknown player action".into())),
    };
    state
        .send_command(&cmd)
        .await
        .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn github_check(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    let info = check_branch(&state)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(serde_json::to_value(info).unwrap()))
}

async fn github_sync(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, (StatusCode, String)> {
    check_auth(&state, &headers).map_err(|s| (s, "Unauthorized".into()))?;
    tokio::spawn(sync_from_github(state)).await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (StatusCode::CONFLICT, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true })))
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,

) -> Result<Response, StatusCode> {
    if headers.contains_key("origin") {
        let host=headers.get("host").and_then(|v|v.to_str().ok()).unwrap_or_default();
        let origin=headers["origin"].to_str().unwrap_or_default();
        if origin!=format!("https://{host}") && origin!=format!("http://{host}") { return Err(StatusCode::FORBIDDEN); }
    }
    let needs_login=check_auth(&state,&headers).is_err();
    if needs_login && state.panel_token.is_none() {return Err(StatusCode::FORBIDDEN);}
    Ok(ws.max_message_size(4096).max_frame_size(4096).on_upgrade(move |mut socket| async move {
        if needs_login {
            let Ok(Some(Ok(Message::Text(value))))=tokio::time::timeout(std::time::Duration::from_secs(5),socket.recv()).await else {return;};
            if Some(value.as_str())!=state.panel_token.as_deref() {return;}
        }
        handle_socket(socket,state).await;
    }))
}

async fn handle_socket(socket: WebSocket, state: Arc<AppState>) {
    let (mut sender, mut receiver) = socket.split();
    let mut rx = state.events.subscribe();

    let send_task = tokio::spawn(async move {
        while let Ok(evt) = rx.recv().await {
            if let Ok(text) = serde_json::to_string(&evt) {
                if sender.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    while let Some(Ok(msg)) = receiver.next().await {
        if let Message::Close(_) = msg {
            break;
        }
    }
    send_task.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fresh_console_only_receives_the_current_run() {
        let data = tempfile::tempdir().unwrap();
        let state = AppState::new(data.path().into(), None);
        let mut headers = HeaderMap::new();
        headers.insert("host", "localhost".parse().unwrap());
        let mut open = state.events.subscribe();
        state.push_log("JOIN", "server", "Guest joined").await;
        state.set_status(ServerStatus::Running).await;
        let running = get_state(State(state.clone()), headers.clone()).await.unwrap();
        assert_eq!(running.logs.len(), 1);
        let last = running.logs[0].id;
        state.set_status(ServerStatus::Stopped).await;
        state.push_log("OFFLINE", "launcher", "Server stopped").await;
        let fresh = get_state(State(state.clone()), headers.clone()).await.unwrap();
        assert!(fresh.logs.is_empty());
        assert!(matches!(open.try_recv(),Ok(crate::process::WsEvent::Log(l)) if l.id == last));
        state.config.write().await.auto_sync = false;
        assert!(state.start_server().await.is_err());
        let retry = get_state(State(state.clone()), headers).await.unwrap();
        assert!(retry.logs.iter().all(|entry|entry.id>last && entry.level!="OFFLINE"));
        assert_eq!(retry.logs.first().unwrap().level,"START");
        assert_eq!(retry.logs.last().unwrap().level,"ERROR");
    }
}
