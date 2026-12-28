mod files;
pub mod gateway;
pub mod api;
pub mod config;
pub mod github;
pub mod metrics;
pub mod process;

use anyhow::Result;
use process::AppState;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::net::TcpListener;

pub async fn start_agent(
    bind: &str,
    port: u16,
    data_dir: PathBuf,
    panel_token: Option<String>,
) -> Result<(SocketAddr, Arc<AppState>, tokio::task::JoinHandle<()>)> {
    let panel_token = panel_token.filter(|v| !v.trim().is_empty());
    if panel_token.is_none() && !bind.parse::<std::net::IpAddr>()?.is_loopback() {
        anyhow::bail!("Set ASHEN_PANEL_TOKEN before using a network interface");
    }
    let data_dir = std::path::absolute(data_dir)?;
    let state = AppState::new(data_dir, panel_token);
    state.spawn_background_monitor();
    state
        .push_log(
            "INFO",
            "launcher",
            "Ashen Wilds Server Agent initialized.",
        )
        .await;

    let app = api::build_router(Arc::clone(&state));
    let listener = TcpListener::bind(format!("{bind}:{port}")).await?;
    let addr = listener.local_addr()?;

    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });

    Ok((addr, state, handle))
}
