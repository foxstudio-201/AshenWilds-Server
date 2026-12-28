use crate::config::LauncherConfig;
use crate::metrics::{parse_telemetry_line, MetricsCollector, MetricsPoint, PlayerInfo, ServerStatus};
use anyhow::{anyhow, Result};
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Instant;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{broadcast, Mutex, RwLock};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: u64,
    pub time: String,
    pub timestamp: i64,
    pub level: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum WsEvent {
    Status(ServerStatus),
    Log(LogEntry),
    Metrics(MetricsPoint),
    Players(Vec<PlayerInfo>),
    SyncProgress(SyncProgressEvent),
    ConfigUpdated(LauncherConfig),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncProgressEvent {
    pub stage: String,
    pub percent: f32,
    pub message: String,
    pub commit: Option<String>,
    pub done: bool,
    pub error: Option<String>,
}

pub struct RuntimeHandle {
    pub child: Option<Child>,
    pub stdin: Option<ChildStdin>,
    pub pid: Option<u32>,
    pub started_at: Option<Instant>,
    pub manual_stop: bool,
}

impl Default for RuntimeHandle {
    fn default() -> Self {
        Self {
            child: None,
            stdin: None,
            pid: None,
            started_at: None,
            manual_stop: false,
        }
    }
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub config: RwLock<LauncherConfig>,
    pub status: RwLock<ServerStatus>,
    pub logs: RwLock<VecDeque<LogEntry>>,
    pub log_seq: Mutex<u64>,
    pub metrics: Mutex<MetricsCollector>,
    pub runtime: Mutex<RuntimeHandle>,
    pub operation: Mutex<()>,
    pub syncing: RwLock<bool>,
    pub events: broadcast::Sender<WsEvent>,
    pub panel_token: Option<String>,
}

impl AppState {
    pub fn new(data_dir: PathBuf, panel_token: Option<String>) -> Arc<Self> {
        let config = LauncherConfig::load(&data_dir);
        let (tx, _) = broadcast::channel(512);
        Arc::new(Self {
            data_dir,
            config: RwLock::new(config),
            status: RwLock::new(ServerStatus::Stopped),
            logs: RwLock::new(VecDeque::with_capacity(600)),
            log_seq: Mutex::new(Local::now().timestamp_micros() as u64),
            metrics: Mutex::new(MetricsCollector::new()),
            runtime: Mutex::new(RuntimeHandle::default()),
            operation: Mutex::new(()),
            syncing: RwLock::new(false),
            events: tx,
            panel_token,
        })
    }

    pub async fn push_log(&self, level: &str, source: &str, message: impl Into<String>) {
        let msg = message.into();
        let mut seq = self.log_seq.lock().await;
        *seq += 1;
        let now=Local::now();
        let entry = LogEntry {
            id: *seq,
            timestamp: now.timestamp_millis(),
            time: now.format("%H:%M:%S").to_string(),
            level: level.to_uppercase(),
            source: source.to_string(),
            message: msg,
        };
        let mut logs = self.logs.write().await;
        if logs.len() >= 500 {
            logs.pop_front();
        }
        logs.push_back(entry.clone());
        drop(logs);
        let _ = self.events.send(WsEvent::Log(entry));
    }

    pub async fn set_status(&self, next: ServerStatus) {
        *self.status.write().await = next;
        let _ = self.events.send(WsEvent::Status(next));
    }

    pub async fn start_server(self: &Arc<Self>) -> Result<()> {
        let _operation=self.operation.lock().await;
        self.start_locked(false).await
    }

    async fn start_locked(self: &Arc<Self>, restart: bool) -> Result<()> {
        let current = *self.status.read().await;
        if matches!(current, ServerStatus::Running | ServerStatus::Starting) {
            return Err(anyhow!("Server is already running"));
        }

        let cfg = self.config.read().await.clone();
        self.logs.write().await.clear();
        self.set_status(ServerStatus::Starting).await;
        self.push_log(if restart {"RESTART"} else {"START"}, "launcher",
            format!("{} {} · {}", if restart {"Restarting"} else {"Starting"}, cfg.server_name, cfg.world_file)).await;
        let result = self.launch(&cfg).await;
        if result.is_err() {
            self.set_status(ServerStatus::Crashed).await;
        }
        result
    }

    async fn launch(self:&Arc<Self>, cfg:&LauncherConfig) -> Result<()> {
        if cfg.auto_sync && cfg.custom_binary.trim().is_empty() {
            crate::github::sync_before_start(self).await?;
        }
        let binary = cfg.resolve_binary(&self.data_dir);
        if !binary.exists() {
            let msg = format!(
                "Server binary not found at {}. Open Updates to download server files.",
                binary.display()
            );
            self.push_log("ERROR", "launcher", &msg).await;
            return Err(anyhow!(msg));
        }

        let work_dir = cfg.resolve_install_dir(&self.data_dir);
        std::fs::create_dir_all(&work_dir)?;

        let mut cmd = Command::new(&binary);
        cmd.current_dir(&work_dir)
            .arg("--bind")
            .arg(&cfg.bind_address)
            .arg("--port")
            .arg(cfg.port.to_string())
            .arg("--world")
            .arg(&cfg.world_file)
            .arg("--world-name")
            .arg(&cfg.world_name)
            .arg("--managed")
            .arg("--name").arg(&cfg.server_name)
            .arg("--mode").arg(&cfg.game_mode)
            .arg("--max-players").arg(cfg.max_players.to_string())
            .arg("--view").arg(cfg.view_distance.to_string())
            .arg("--tick-rate").arg(cfg.tick_rate.to_string())
            .arg("--autosave").arg(cfg.autosave.to_string())
            .env_remove("ASHEN_PANEL_TOKEN")
            .env_remove("ASHEN_GITHUB_TOKEN")
            .env("ASHEN_SERVER_PASSWORD",&cfg.password)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        if !cfg.world_seed.trim().is_empty() {
            cmd.arg("--seed").arg(cfg.world_seed.trim());
        }
        if cfg.whitelist {cmd.arg("--whitelist");}
        if cfg.json_telemetry_flag {
            cmd.arg("--json-telemetry");
        }

        if !cfg.extra_args.trim().is_empty() {
            for part in cfg.extra_args.split_whitespace() {
                cmd.arg(part);
            }
        }

        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let mut child = match cmd.spawn() {
            Ok(child)=>child,
            Err(e)=>{
                self.set_status(ServerStatus::Crashed).await;
                self.push_log("ERROR","launcher",format!("Server could not start. {e}")).await;
                return Err(anyhow!("Failed to spawn server: {e}"));
            }
        };
        let pid = child.id();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        {
            let mut rt = self.runtime.lock().await;
            rt.child = Some(child);
            rt.stdin = stdin;
            rt.pid = pid;
            rt.started_at = Some(Instant::now());
            rt.manual_stop = false;
        }
        {
            let mut m = self.metrics.lock().await;
            m.reset_runtime();
        }

        if !cfg.custom_binary.trim().is_empty() {
            self.set_status(ServerStatus::Running).await;
        }

        if let Some(out) = stdout {
            let state = Arc::clone(self);
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                let mut names = HashMap::new();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(payload) = parse_telemetry_line(&line) {
                        let players = {
                            let mut m = state.metrics.lock().await;
                            m.apply_telemetry(payload);
                            m.players.clone()
                        };
                        let _ = state.events.send(WsEvent::Players(players));
                        continue;
                    }
                    let (level, message) = server_event(&line, &mut names);
                    if level=="ONLINE" && *state.status.read().await==ServerStatus::Starting {
                        state.set_status(ServerStatus::Running).await;
                    }
                    if line=="Stopping server." && *state.status.read().await==ServerStatus::Stopping {continue;}
                    state.push_log(level, "server", message).await;
                }
            });
        }

        if let Some(err) = stderr {
            let state = Arc::clone(self);
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some((level, message)) = diagnostic(line.trim()) {
                        state.push_log(level, "stderr", message).await;
                    }
                }
            });
        }

        Ok(())
    }

    pub async fn stop_server(self: &Arc<Self>) -> Result<()> {
        let _operation=self.operation.lock().await;
        self.stop_locked().await
    }

    pub(crate) async fn stop_locked(self: &Arc<Self>) -> Result<()> {
        let current = *self.status.read().await;
        if matches!(current, ServerStatus::Stopped | ServerStatus::Crashed) {
            return Ok(());
        }

        self.set_status(ServerStatus::Stopping).await;
        self.push_log("STOP", "launcher", "Stopping the server and saving the world…").await;

        {
            let mut rt = self.runtime.lock().await;
            rt.manual_stop = true;
            if let Some(mut stdin) = rt.stdin.take() {
                let _ = stdin.write_all(b"stop\n").await;
                let _ = stdin.flush().await;
            }
        }

        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
            let mut rt = self.runtime.lock().await;
            if let Some(child) = rt.child.as_mut() {
                if let Ok(Some(_)) = child.try_wait() {
                    rt.child = None;
                    rt.stdin = None;
                    rt.pid = None;
                    rt.started_at = None;
                    drop(rt);
                    self.metrics.lock().await.reset_runtime();
                    self.set_status(ServerStatus::Stopped).await;
                    self.push_log("OFFLINE", "launcher", "Server stopped.").await;
                    return Ok(());
                }
            } else {
                drop(rt);
                self.set_status(ServerStatus::Stopped).await;
                return Ok(());
            }
        }

        let mut rt = self.runtime.lock().await;
        if let Some(mut child) = rt.child.take() {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        rt.stdin = None;
        rt.pid = None;
        rt.started_at = None;
        drop(rt);

        self.metrics.lock().await.reset_runtime();
        self.set_status(ServerStatus::Stopped).await;
        self.push_log("WARN", "launcher", "Server terminated after graceful stop timeout.").await;
        Ok(())
    }

    pub async fn restart_server(self: &Arc<Self>) -> Result<()> {
        let _operation=self.operation.lock().await;
        self.push_log("RESTART", "launcher", "Restart requested. Saving the current session…").await;
        self.stop_locked().await?;
        self.start_locked(true).await
    }

    pub async fn send_command(&self, raw: &str) -> Result<()> {
        if raw.len()>512 || raw.contains(['\r','\n','\0']) {return Err(anyhow!("Use one command of up to 512 bytes"));}
        let cmd = raw.trim();
        if cmd.is_empty() {
            return Ok(());
        }
        let mut rt = self.runtime.lock().await;
        let stdin = rt
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("Server is not running"))?;
        stdin.write_all(cmd.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        drop(rt);
        self.push_log("CMD", "console", format!("> {}", cmd)).await;
        Ok(())
    }

    pub async fn send_chat(&self, message: &str) -> Result<()> {
        if message.len()>508 || message.contains(['\r','\n','\0']) || message.trim_start().starts_with('/') {return Err(anyhow!("Use a single chat message"));}
        let text = message.trim();
        if text.is_empty() {
            return Ok(());
        }
        let formatted = format!("say {}", text);
        let mut rt = self.runtime.lock().await;
        let stdin = rt
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("Server is not running"))?;
        stdin.write_all(formatted.as_bytes()).await?;
        stdin.write_all(b"\n").await?;
        stdin.flush().await?;
        drop(rt);
        Ok(())
    }

    pub fn spawn_background_monitor(self: &Arc<Self>) {
        let state = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(1));
            loop {
                interval.tick().await;
                let mut crashed = false;
                let (pid, uptime) = {
                    let mut rt = state.runtime.lock().await;
                    if let Some(child) = rt.child.as_mut() {
                        if let Ok(Some(exit_status)) = child.try_wait() {
                            let manual = rt.manual_stop;
                            rt.child = None;
                            rt.stdin = None;
                            rt.pid = None;
                            rt.started_at = None;
                            drop(rt);
                            state.metrics.lock().await.reset_runtime();
                            let _ = state.events.send(WsEvent::Players(Vec::new()));
                            if manual || exit_status.success() {
                                state.set_status(ServerStatus::Stopped).await;
                                state
                                    .push_log(
                                        "OFFLINE",
                                        "launcher",
                                        "Server stopped.",
                                    )
                                    .await;
                            } else {
                                crashed = true;
                                state.set_status(ServerStatus::Crashed).await;
                                state
                                    .push_log(
                                        "ERROR",
                                        "launcher",
                                        format!("Server stopped unexpectedly ({exit_status})."),
                                    )
                                    .await;
                            }
                            (None, 0)
                        } else {
                            let up = rt.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0);
                            (rt.pid, up)
                        }
                    } else {
                        (None, 0)
                    }
                };

                let status = *state.status.read().await;
                let point = {
                    let mut m = state.metrics.lock().await;
                    m.sample(pid, status, uptime)
                };
                let _ = state.events.send(WsEvent::Metrics(point));

                if crashed {
                    let auto_restart = state.config.read().await.auto_restart;
                    if auto_restart {
                        state
                            .push_log("WARN", "launcher", "Auto-restart enabled. Restarting in 3s...")
                            .await;
                        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                        let _ = state.start_server().await;
                    }
                }
            }
        });
    }
}

fn classify_log_level(line: &str) -> &'static str {
    let lower = line.to_ascii_lowercase();
    if lower.contains("error") || lower.contains("failed") || lower.contains("exception") || lower.contains("fatal") {
        "ERROR"
    } else if lower.contains("warn") || lower.contains("timeout") {
        "WARN"
    } else if lower.contains("[chat]") || lower.contains("chat:") {
        "CHAT"
    } else {
        "INFO"
    }
}

fn server_event(line:&str, names:&mut HashMap<u32,String>) -> (&'static str,String) {
    if let Some((id,name))=line.strip_prefix("joined ").and_then(|v|v.split_once(' ')) {
        if let Ok(id)=id.parse::<u32>() {
            names.insert(id,name.to_owned());
            return ("JOIN",format!("{name} joined the server."));
        }
    }
    if let Some(id)=line.strip_prefix("left ").and_then(|v|v.parse::<u32>().ok()) {
        let name=names.remove(&id).unwrap_or_else(||format!("Player #{id}"));
        return ("LEAVE",format!("{name} left the server."));
    }
    if let Some((_,details))=line.strip_prefix("LAN ").and_then(|s|s.split_once(" UDP, ")) {
        let info=details.split(", seed ").next().unwrap_or(details);
        return ("ONLINE", format!("Ready for players · {info}"));
    }
    if let Some(world)=line.strip_prefix("Saved ") {
        return ("SAVE",format!("World saved · {}",world.trim_matches('"').rsplit(['/','\\']).next().unwrap_or("world")));
    }
    if line.starts_with("[Server] ") {return ("CHAT",line.to_owned());}
    if line=="Stopping server." {return ("STOP","Stopping the server and saving the world…".to_string());}
    (classify_log_level(line),line.to_owned())
}

fn diagnostic(line:&str) -> Option<(&'static str,&str)> {
    match line {
        "SLF4J(W): No SLF4J providers were found."=> Some(("INFO","Terrain engine is using its default silent logger.")),
        "SLF4J(W): Defaulting to no-operation (NOP) logger implementation" |
        "SLF4J(W): See https://www.slf4j.org/codes.html#noProviders for further details." => None,
        _ if line.starts_with("SLF4J(W):") || line.to_ascii_lowercase().starts_with("warning:") =>Some(("WARN",line)),
        _=>Some(("ERROR",line))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identifies_events_without_hiding_failures() {
        let mut names=HashMap::new();
        assert_eq!(server_event("joined 2 Blue Fox",&mut names).0,"JOIN");
        assert_eq!(server_event("left 2",&mut names).1,"Blue Fox left the server.");
        assert_eq!(server_event("left 2",&mut names).1,"Player #2 left the server.");
        assert_eq!(server_event("LAN local UDP, 20 Hz, 8 slots, seed 23",&mut names).0,"ONLINE");
        assert_eq!(diagnostic("SLF4J(W): No SLF4J providers were found.").unwrap().0,"INFO");
        assert_eq!(diagnostic("SLF4J(W): Unexpected").unwrap().0,"WARN");
        assert_eq!(diagnostic("Cannot start server").unwrap().0,"ERROR");
    }
}
