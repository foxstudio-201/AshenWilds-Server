use super::*;
use crate::metrics::ServerStatus;
use std::process::Command;

const NAME: &str = if cfg!(windows) {
    "windows/ashenwilds-server-launcher.exe"
} else {
    "linux/ashenwilds-web-panel"
};

fn select(bytes: &[u8]) -> Result<Asset> {
    let manifest: Manifest = serde_json::from_slice(bytes)?;
    ensure!(
        manifest.schema == 1 && hexadecimal(&manifest.version, 40),
        "Unsupported application manifest"
    );
    let mut entries = manifest
        .launchers
        .into_iter()
        .filter(|v| v.path == NAME || v.source == NAME);
    let app = entries.next().context("Application missing from release")?;
    ensure!(
        entries.next().is_none()
            && app.source == NAME
            && app.path == NAME
            && (1_000_000..=100 * 1024 * 1024).contains(&app.size)
            && hexadecimal(&app.sha256, 64),
        "Invalid application entry"
    );
    Ok(app)
}

struct Candidate {
    target: PathBuf,
    stage: tempfile::TempDir,
    asset: Asset,
}

fn command(exe: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(exe);
        cmd.creation_flags(0x08000000);
        cmd
    }
    #[cfg(unix)]
    Command::new(exe)
}

async fn prepare() -> Result<Option<Candidate>> {
    let cfg = LauncherConfig::default();
    let http = client(&cfg)?;
    let (sha, bytes) =
        tokio::time::timeout(Duration::from_secs(8), manifest_at_head(&http, &cfg)).await??;
    let asset = select(&bytes)?;
    let target = std::env::current_exe()?;
    if matches_file(&target, &asset)? {
        return Ok(None);
    }
    let stage = tempfile::Builder::new()
        .prefix(".ashen-app-")
        .tempdir_in(target.parent().context("Application directory")?)?;
    let file = stage.path().join("candidate.exe");
    download(&http, &cfg, &sha, &sha, &asset, &file).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755))?;
    }
    let result = command(&file)
        .arg("--version")
        .env_remove("ASHEN_PANEL_TOKEN")
        .env_remove("ASHEN_GITHUB_TOKEN")
        .output()?;
    ensure!(
        result.status.success(),
        "New application failed its startup check"
    );
    Ok(Some(Candidate {
        target,
        stage,
        asset,
    }))
}

fn replace(target: &Path, candidate: &Path, backup: &Path) -> Result<()> {
    #[cfg(windows)]
    fs::rename(target, backup)?;
    #[cfg(unix)]
    fs::hard_link(target, backup)?;
    if let Err(e) = fs::rename(candidate, target) {
        #[cfg(windows)]
        fs::rename(backup, target)?;
        return Err(e.into());
    }
    Ok(())
}

impl Candidate {
    fn apply(self, launch: bool, stopped: bool) -> Result<()> {
        let file = self.stage.path().join("candidate.exe");
        ensure!(
            matches_file(&file, &self.asset)?,
            "Application changed during update"
        );
        let backup = self.target.with_extension("ashen-app-previous");
        if backup.try_exists()? {
            ensure!(fs::symlink_metadata(&backup)?.is_file(), "Invalid backup");
            fs::remove_file(&backup)?;
        }
        replace(&self.target, &file, &backup)?;
        drop(self.stage);
        if !launch {
            return Ok(());
        }
        let mut next = command(&self.target);
        next.args(std::env::args_os().skip(1))
            .env_remove("ASHEN_STAY_STOPPED")
            .env("ASHEN_UPDATED_APP", "1");
        if stopped {
            next.env("ASHEN_STAY_STOPPED", "1");
        }
        #[cfg(unix)]
        let failure = {
            use std::os::unix::process::CommandExt;
            next.exec()
        };
        #[cfg(windows)]
        let failure = match next.spawn() {
            Ok(_) => std::process::exit(0),
            Err(e) => e,
        };
        fs::rename(backup, self.target)?;
        Err(failure.into())
    }
}

pub async fn on_launch(data: &Path) -> Result<()> {
    if std::env::var_os("ASHEN_UPDATED_APP").is_none() && LauncherConfig::load(data).auto_update_app
    {
        if let Some(next) = prepare().await? {
            next.apply(true, false)?;
        }
    }
    Ok(())
}

pub fn watch_updates(state: Arc<AppState>, managed: bool) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(600)).await;
            if !state.config.read().await.auto_update_app {
                continue;
            }
            if managed && !state.metrics.lock().await.players.is_empty() {
                continue;
            }
            let candidate = match prepare().await {
                Ok(Some(c)) => c,
                Ok(None) => continue,
                Err(err) => {
                    state
                        .push_log(
                            "WARN",
                            "update",
                            format!("Application update postponed. {err}"),
                        )
                        .await;
                    continue;
                }
            };
            let Ok(_guard) = state.operation.try_lock() else {
                continue;
            };
            if !state.config.read().await.auto_update_app {
                continue;
            }
            let status = *state.status.read().await;
            let running = status == ServerStatus::Running;
            if !matches!(status, ServerStatus::Stopped | ServerStatus::Running) {
                continue;
            }
            let reload = cfg!(unix) && (!running || managed);
            if running && reload {
                let metrics = state.metrics.lock().await;
                if !state.config.read().await.json_telemetry_flag
                    || metrics.latest.tps <= 0.0
                    || metrics.latest.player_count > 0
                    || !metrics.players.is_empty()
                {
                    drop(metrics);
                    state
                        .push_log(
                            "INFO",
                            "update",
                            "The panel will update when the server is empty.",
                        )
                        .await;
                    continue;
                }
                drop(metrics);
                if state.stop_locked().await.is_err() {
                    continue;
                }
            }
            match candidate.apply(reload, !running) {
                Ok(()) => {
                    state
                        .push_log(
                            "INFO",
                            "update",
                            "Application updated. Open it again to use the new version.",
                        )
                        .await;
                    return;
                }
                Err(err) => {
                    state.push_log("ERROR", "update", err.to_string()).await;
                    drop(_guard);
                    if running && reload {
                        let _ = state.start_server().await;
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn app_source_is_platform_specific() {
        let entry = json!({"source":NAME,"path":NAME,"size":3000000,"sha256":"a".repeat(64)});
        let mut m = json!({"schema":1,"version":"1".repeat(40),"windows":[],"linux":[],"shared":[],"launchers":[entry.clone()]});
        assert!(select(&serde_json::to_vec(&m).unwrap()).is_ok());
        m["launchers"][0]["source"] = "untrusted".into();
        assert!(select(&serde_json::to_vec(&m).unwrap()).is_err());
        m["launchers"] = json!([entry.clone(), entry]);
        assert!(select(&serde_json::to_vec(&m).unwrap()).is_err());
    }

    #[test]
    fn replace_and_recover() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        let file = temp.path().join("file");
        let old = temp.path().join("old");
        fs::write(&app, "original").unwrap();
        assert!(replace(&app, &file, &old).is_err());
        assert_eq!(fs::read(&app).unwrap(), b"original");
        if old.exists() {
            fs::remove_file(&old).unwrap();
        }
        fs::write(&file, "updated").unwrap();
        replace(&app, &file, &old).unwrap();
        assert_eq!(fs::read(&app).unwrap(), b"updated");
        assert_eq!(fs::read(&old).unwrap(), b"original");
    }
}
