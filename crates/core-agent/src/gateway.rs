use crate::metrics::ServerStatus;
use crate::process::AppState;
use anyhow::Result;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{routing::get, Router};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::Semaphore;
use tokio::time::{timeout, Instant};

pub async fn serve(state: Arc<AppState>, port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let slots = Arc::new(Semaphore::new(96));
    let app = Router::new().route(
        "/game/v1",
        get(move |ws: WebSocketUpgrade, headers: HeaderMap| async move {
            if headers.contains_key("origin") {
                return StatusCode::FORBIDDEN.into_response();
            }
            if *state.status.read().await != ServerStatus::Running {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            }
            let Ok(slot) = slots.try_acquire_owned() else {
                return StatusCode::TOO_MANY_REQUESTS.into_response();
            };
            let target = state.config.read().await.port;
            let response: Response = ws.max_message_size(1600).max_frame_size(1600).on_upgrade(
                move |socket| async move {
                    let _slot = slot;
                    let _ = forward(socket, target).await;
                },
            );
            response
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(())
}

async fn forward(mut socket: WebSocket, port: u16) -> Result<()> {
    let udp = UdpSocket::bind("127.0.0.1:0").await?;
    udp.connect(("127.0.0.1", port)).await?;
    let mut buffer = [0u8; 1600];
    let mut start = Instant::now();
    let mut count = 0;
    let mut deadline = start + Duration::from_secs(10);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            msg = socket.recv() => match msg {
                Some(Ok(Message::Binary(data))) if (2..=1600).contains(&data.len()) => {
                    let now = Instant::now();
                    if start.elapsed() >= Duration::from_secs(1) { start=now; count=0; }
                    count+=1;
                    if count>512 { break; }
                    deadline = now + Duration::from_secs(20);
                    udp.send(&data).await?;
                }
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => (),
                _ => break,
            },
            msg = udp.recv(&mut buffer) => {
                let n=msg?;
                timeout(Duration::from_secs(4),socket.send(Message::Binary(buffer[..n].to_vec().into()))).await??;
            }
        }
    }
    Ok(())
}
