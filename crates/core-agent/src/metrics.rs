use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use sysinfo::{Pid, ProcessesToUpdate, System};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerStatus {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerInfo {
    pub id: u32,
    pub name: String,
    pub ping_ms: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct TelemetryPayload {
    pub tps: Option<f32>,
    pub mspt: Option<f32>,
    pub peak_mspt: Option<f32>,
    pub late_ms: Option<f32>,
    pub overruns: Option<u32>,
    pub hz: Option<u32>,
    pub chunks: Option<u32>,
    pub entities: Option<u32>,
    pub rx_kbps: Option<f32>,
    pub tx_kbps: Option<f32>,
    pub players: Option<Vec<PlayerInfo>>,
    pub player_count: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetricsPoint {
    pub timestamp: i64,
    pub tps: f32,
    pub mspt: f32,
    pub peak_mspt: f32,
    pub late_ms: f32,
    pub overruns: u32,
    pub hz: u32,
    pub cpu_percent: f32,
    pub memory_mb: f32,
    pub host_memory_total_mb: f32,
    pub host_memory_used_mb: f32,
    pub player_count: u32,
    pub chunks_loaded: u32,
    pub entities: u32,
    pub rx_kbps: f32,
    pub tx_kbps: f32,
    pub uptime_secs: u64,
}

impl Default for MetricsPoint {
    fn default() -> Self {
        Self {
            timestamp: Utc::now().timestamp_millis(),
            tps: 0.0,
            mspt: 0.0,
            peak_mspt: 0.0,
            late_ms: 0.0,
            overruns: 0,
            hz: 0,
            cpu_percent: 0.0,
            memory_mb: 0.0,
            host_memory_total_mb: 0.0,
            host_memory_used_mb: 0.0,
            player_count: 0,
            chunks_loaded: 0,
            entities: 0,
            rx_kbps: 0.0,
            tx_kbps: 0.0,
            uptime_secs: 0,
        }
    }
}

pub struct MetricsCollector {
    sys: System,
    pub latest: MetricsPoint,
    pub history: VecDeque<MetricsPoint>,
    pub players: Vec<PlayerInfo>,
    pub last_telemetry: TelemetryPayload,
}

impl MetricsCollector {
    pub fn new() -> Self {
        let mut sys = System::new_all();
        sys.refresh_all();
        Self {
            sys,
            latest: MetricsPoint::default(),
            history: VecDeque::with_capacity(90),
            players: Vec::new(),
            last_telemetry: TelemetryPayload::default(),
        }
    }

    pub fn apply_telemetry(&mut self, payload: TelemetryPayload) {
        if let Some(p) = payload.players.clone() {
            self.players = p;
        }
        if payload.tps.is_some() {
            self.last_telemetry.tps = payload.tps;
        }
        if payload.mspt.is_some() {
            self.last_telemetry.mspt = payload.mspt;
            self.last_telemetry.peak_mspt = payload.peak_mspt;
            self.last_telemetry.late_ms = payload.late_ms;
            self.last_telemetry.overruns = payload.overruns;
            self.last_telemetry.hz = payload.hz;
        }
        if payload.chunks.is_some() {
            self.last_telemetry.chunks = payload.chunks;
        }
        if payload.entities.is_some() {
            self.last_telemetry.entities = payload.entities;
        }
        if payload.rx_kbps.is_some() {
            self.last_telemetry.rx_kbps = payload.rx_kbps;
        }
        if payload.tx_kbps.is_some() {
            self.last_telemetry.tx_kbps = payload.tx_kbps;
        }
        if payload.player_count.is_some() {
            self.last_telemetry.player_count = payload.player_count;
        }
    }

    pub fn reset_runtime(&mut self) {
        self.players.clear();
        self.history.clear();
        self.latest = MetricsPoint::default();
        self.last_telemetry = TelemetryPayload::default();
    }

    pub fn sample(&mut self, pid: Option<u32>, status: ServerStatus, uptime_secs: u64) -> MetricsPoint {
        self.sys.refresh_memory();
        self.sys.refresh_cpu_usage();

        let host_total_mb = (self.sys.total_memory() as f64 / (1024.0 * 1024.0)) as f32;
        let host_used_mb = (self.sys.used_memory() as f64 / (1024.0 * 1024.0)) as f32;
        let cpu_count = self.sys.cpus().len().max(1) as f32;

        let mut cpu_percent = 0.0_f32;
        let mut memory_mb = 0.0_f32;

        if let Some(raw_pid) = pid {
            let spid = Pid::from_u32(raw_pid);
            self.sys.refresh_processes(ProcessesToUpdate::Some(&[spid]), true);
            if let Some(proc_info) = self.sys.process(spid) {
                cpu_percent = (proc_info.cpu_usage() / cpu_count).clamp(0.0, 100.0);
                memory_mb = (proc_info.memory() as f64 / (1024.0 * 1024.0)) as f32;
            }
        }

        let running = matches!(status, ServerStatus::Running | ServerStatus::Starting);
        let tps = if running {
            self.last_telemetry.tps.unwrap_or(0.0)
        } else {
            0.0
        };
        let mspt = if running {
            self.last_telemetry.mspt.unwrap_or(0.0)
        } else {
            0.0
        };
        let player_count = if running {
            self.last_telemetry
                .player_count
                .unwrap_or(self.players.len() as u32)
        } else {
            0
        };

        let point = MetricsPoint {
            timestamp: Utc::now().timestamp_millis(),
            tps: (tps * 10.0).round() / 10.0,
            mspt: (mspt * 10.0).round() / 10.0,
            peak_mspt: if running { self.last_telemetry.peak_mspt.unwrap_or_default() } else { 0.0 },
            late_ms: if running { self.last_telemetry.late_ms.unwrap_or_default() } else { 0.0 },
            overruns: if running { self.last_telemetry.overruns.unwrap_or_default() } else { 0 },
            hz: if running { self.last_telemetry.hz.unwrap_or_default() } else { 0 },
            cpu_percent: (cpu_percent * 10.0).round() / 10.0,
            memory_mb: (memory_mb * 10.0).round() / 10.0,
            host_memory_total_mb: host_total_mb.round(),
            host_memory_used_mb: host_used_mb.round(),
            player_count,
            chunks_loaded: if running { self.last_telemetry.chunks.unwrap_or(0) } else { 0 },
            entities: if running { self.last_telemetry.entities.unwrap_or(0) } else { 0 },
            rx_kbps: if running { self.last_telemetry.rx_kbps.unwrap_or(0.0) } else { 0.0 },
            tx_kbps: if running { self.last_telemetry.tx_kbps.unwrap_or(0.0) } else { 0.0 },
            uptime_secs: if running { uptime_secs } else { 0 },
        };

        self.latest = point.clone();
        if self.history.len() >= 90 {
            self.history.pop_front();
        }
        self.history.push_back(point.clone());
        point
    }
}

pub fn parse_telemetry_line(line: &str) -> Option<TelemetryPayload> {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix("@telemetry ") {
        return serde_json::from_str::<TelemetryPayload>(rest.trim()).ok();
    }
    if trimmed.starts_with('{') && trimmed.ends_with('}') && trimmed.contains("\"tps\"") {
        return serde_json::from_str::<TelemetryPayload>(trimmed).ok();
    }
    None
}
