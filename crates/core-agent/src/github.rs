use crate::config::LauncherConfig;
use crate::process::{AppState, SyncProgressEvent, WsEvent};
use anyhow::{bail, ensure, Context, Result};
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub const PUBLIC_REPO: &str = "foxstudio-201/AshenWilds-Server";
mod updater;
pub use updater::{on_launch, watch_updates};

const MANIFEST: &str = "server-manifest.json";
const PLATFORM: &str = if cfg!(windows) { "windows" } else { "linux" };
const SERVER: &str = if cfg!(windows) {
    "AshenWildsServer.exe"
} else {
    "AshenWildsServer"
};
const LIBRARY: &str = if cfg!(windows) {
    "assets/worldgen/streams/win64/ashenstreams.dll"
} else {
    "assets/worldgen/streams/libashenstreams.so"
};

#[derive(Deserialize)]
struct Head {
    sha: String,
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    version: String,
    #[serde(default = "default_resource_branch")]
    resource_branch: String,
    windows: Vec<Asset>,
    linux: Vec<Asset>,
    shared: Vec<Asset>,
    #[serde(default)]
    launchers: Vec<Asset>,
}

fn default_resource_branch() -> String {
    "resources".to_owned()
}

#[derive(Deserialize)]
struct Asset {
    source: String,
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Serialize)]
pub struct BranchCheckResult {
    repo: String,
    branch: String,
    latest_commit: String,
    short_commit: String,
    game_commit: String,
    installed_commit: String,
    update_available: bool,
    binary_present: bool,
    binary_path: String,
    file_count: usize,
    pending: usize,
    download_bytes: u64,
}

struct Plan {
    commit: String,
    version: String,
    resource_branch: String,
    bytes: Vec<u8>,
    pending: Vec<Asset>,
    count: usize,
}

fn hexadecimal(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn safe_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 220
        && value.split('/').all(|part| {
            !part.is_empty()
                && !part.ends_with('.')
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                && !matches!(
                    part.to_ascii_lowercase().as_str(),
                    "worlds" | "launcher.json"
                )
        })
}

fn destination(root: &Path, name: &str) -> Result<PathBuf> {
    ensure!(safe_path(name), "Unsafe path in manifest");
    let mut path = root.to_owned();
    for part in name.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure!(
                    !m.file_type().is_symlink(),
                    "Linked path in runtime: {name}"
                );
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        m.file_attributes() & 0x400 == 0,
                        "Reparse point in runtime: {name}"
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn matches_file(path: &Path, asset: &Asset) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    let meta = fs::metadata(path)?;
    ensure!(meta.is_file(), "Expected a file at {}", path.display());
    if meta.len() != asset.size {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut fs::File::open(path)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()) == asset.sha256)
}

fn inspect(root: &Path, commit: String, bytes: Vec<u8>) -> Result<Plan> {
    let manifest: Manifest = serde_json::from_slice(&bytes).context("Invalid server manifest")?;
    ensure!(
        manifest.schema == 1 && hexadecimal(&manifest.version, 40),
        "Unsupported server manifest"
    );
    let native = if cfg!(windows) {
        manifest.windows
    } else {
        manifest.linux
    };
    let count = native.len() + manifest.shared.len();
    ensure!(count <= 2048, "Too many files in manifest");
    let mut names = HashSet::new();
    let mut pending = Vec::new();
    for asset in native.into_iter().chain(manifest.shared) {
        let name = asset.path.as_str();
        let source = if name == SERVER {
            format!("{PLATFORM}/{SERVER}")
        } else {
            ensure!(
                matches!(name, "enet-LICENSE.txt" | "monocypher-LICENCE.md")
                    || name.starts_with("assets/worldgen/")
                        && (!name.starts_with("assets/worldgen/streams/") || name == LIBRARY),
                "Unsupported server file: {name}"
            );
            name.to_owned()
        };
        ensure!(
            asset.source == source
                && safe_path(name)
                && hexadecimal(&asset.sha256, 64)
                && (1..=100 * 1024 * 1024).contains(&asset.size)
                && names.insert(name.to_ascii_lowercase()),
            "Invalid or duplicate asset: {name}"
        );
        let file = destination(root, name)?;
        if !matches_file(&file, &asset)? {
            pending.push(asset);
        }
    }
    for key in [
        SERVER,
        LIBRARY,
        "assets/worldgen/26.3/surface.json",
        "assets/worldgen/expedition.bin",
        "assets/worldgen/groves.bin",
        "assets/worldgen/extra_sites.bin",
        "assets/worldgen/settlements.bin",
        "enet-LICENSE.txt",
        "monocypher-LICENCE.md",
    ] {
        ensure!(
            names.contains(&key.to_ascii_lowercase()),
            "Manifest is missing {key}"
        );
    }
    Ok(Plan {
        commit,
        version: manifest.version,
        resource_branch: manifest.resource_branch,
        bytes,
        pending,
        count,
    })
}

fn client(cfg: &LauncherConfig) -> Result<Client> {
    let mut headers = reqwest::header::HeaderMap::new();
    let secret = if cfg.github_token.trim().is_empty() {
        std::env::var("ASHEN_GITHUB_TOKEN").unwrap_or_default()
    } else {
        cfg.github_token.clone()
    };
    if !secret.trim().is_empty() && !cfg.github_repo.trim().eq_ignore_ascii_case(PUBLIC_REPO) {
        let mut value =
            reqwest::header::HeaderValue::from_str(&format!("Bearer {}", secret.trim()))?;
        value.set_sensitive(true);
        headers.insert(reqwest::header::AUTHORIZATION, value);
    }
    Ok(Client::builder()
        .user_agent("AshenWilds-Server-Launcher/0.2")
        .default_headers(headers)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(150))
        .redirect(reqwest::redirect::Policy::none())
        .build()?)
}

async fn get(client: &Client, cfg: &LauncherConfig, endpoint: &str, raw: bool) -> Result<Response> {
    let repo = cfg.github_repo.trim();
    ensure!(
        safe_path(repo) && repo.split('/').count() == 2 && safe_path(cfg.github_branch.trim()),
        "Check the repository and branch in Settings"
    );
    let request = if raw && repo.eq_ignore_ascii_case(PUBLIC_REPO) {
        let (name, sha) = endpoint
            .strip_prefix("contents/")
            .and_then(|v| v.split_once("?ref="))
            .context("Invalid asset URL")?;
        ensure!(
            (hexadecimal(sha, 40) || safe_path(sha)) && safe_path(name),
            "Invalid asset path"
        );
        client.get(format!(
            "https://raw.githubusercontent.com/{PUBLIC_REPO}/{sha}/{name}"
        ))
    } else {
        client.get(format!("https://api.github.com/repos/{repo}/{endpoint}"))
    };
    let response = if raw {
        request.header("Accept", "application/vnd.github.raw+json")
    } else {
        request
    }
    .send()
    .await?;
    match response.status().as_u16(){
        200=>Ok(response),
        401|403|404=>bail!("Update service returned {}. Check access and try later.",response.status()),
        code=>bail!("Server download failed (HTTP {code})"),
    }
}

async fn manifest_at_head(client: &Client, cfg: &LauncherConfig) -> Result<(String, Vec<u8>)> {
    if cfg.github_repo.trim().eq_ignore_ascii_case(PUBLIC_REPO) {
        let branch = cfg.github_branch.trim();
        ensure!(safe_path(branch), "Check the repository and branch in Settings");
        let advertisement = client
            .get(format!("https://github.com/{PUBLIC_REPO}.git/info/refs?service=git-upload-pack"))
            .send()
            .await?
            .error_for_status()?
            .text()
            .await?;
        let needle = format!(" refs/heads/{branch}");
        let end = advertisement.find(&needle).context("Public branch not found")?;
        let start = end.checked_sub(40).context("Invalid public branch advertisement")?;
        let sha = advertisement.get(start..end).context("Invalid public branch advertisement")?;
        ensure!(hexadecimal(sha, 40), "Invalid distribution commit");
        let mut response = get(
            client,
            cfg,
            &format!("contents/{MANIFEST}?ref={sha}"),
            true,
        )
        .await?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                bytes.len() + chunk.len() <= 1024 * 1024,
                "Manifest exceeds 1 MiB"
            );
            bytes.extend_from_slice(&chunk);
        }
        let manifest: Manifest = serde_json::from_slice(&bytes).context("Invalid server manifest")?;
        ensure!(hexadecimal(&manifest.version, 40), "Invalid distribution commit");
        return Ok((sha.to_owned(), bytes));
    }
    let head: Head = get(
        client,
        cfg,
        &format!("commits/{}", cfg.github_branch.trim()),
        false,
    )
    .await?
    .json()
    .await?;
    ensure!(hexadecimal(&head.sha, 40), "Invalid distribution commit");
    let mut response = get(
        client,
        cfg,
        &format!("contents/{MANIFEST}?ref={}", head.sha),
        true,
    )
    .await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(
            bytes.len() + chunk.len() <= 1024 * 1024,
            "Manifest exceeds 1 MiB"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok((head.sha, bytes))
}

async fn remote_plan(client: &Client, cfg: &LauncherConfig, root: &Path) -> Result<Plan> {
    let (sha, bytes) = manifest_at_head(client, cfg).await?;
    let root = root.to_owned();
    tokio::task::spawn_blocking(move || inspect(&root, sha, bytes)).await?
}

pub async fn check_branch(state: &Arc<AppState>) -> Result<BranchCheckResult> {
    let _operation = state
        .operation
        .try_lock()
        .context("Another operation is in progress")?;
    let cfg = state.config.read().await.clone();
    let plan = remote_plan(
        &client(&cfg)?,
        &cfg,
        &cfg.resolve_install_dir(&state.data_dir),
    )
    .await?;
    let binary = cfg.resolve_binary(&state.data_dir);
    Ok(BranchCheckResult {
        repo: cfg.github_repo,
        branch: cfg.github_branch,
        short_commit: plan.commit[..8].into(),
        update_available: !plan.pending.is_empty() || cfg.installed_commit != plan.commit,
        installed_commit: cfg.installed_commit,
        latest_commit: plan.commit,
        game_commit: plan.version,
        binary_present: binary.is_file(),
        binary_path: binary.display().to_string(),
        file_count: plan.count,
        pending: plan.pending.len(),
        download_bytes: plan.pending.iter().map(|a| a.size).sum(),
    })
}
fn progress(state: &AppState, stage: &str, percent: f32, message: String, done: bool) {
    let error = if stage == "error" {
        Some(message.clone())
    } else {
        None
    };
    let _ = state.events.send(WsEvent::SyncProgress(SyncProgressEvent {
        stage: stage.into(),
        percent,
        message,
        commit: None,
        done,
        error,
    }));
}

async fn download(
    client: &Client,
    cfg: &LauncherConfig,
    commit: &str,
    resource_branch: &str,
    asset: &Asset,
    temp: &Path,
) -> Result<()> {
    let reference = if asset.path.starts_with("assets/") {
        resource_branch
    } else {
        commit
    };
    let mut stream = get(
        client,
        cfg,
        &format!("contents/{}?ref={reference}", asset.source),
        true,
    )
    .await?;
    let mut file = tokio::fs::File::create(temp).await?;
    let mut size = 0;
    let mut hash = Sha256::new();
    while let Some(chunk) = stream.chunk().await? {
        size += chunk.len() as u64;
        ensure!(size <= asset.size, "Unexpected size for {}", asset.path);
        hash.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    file.sync_all().await?;
    ensure!(
        size == asset.size && format!("{:x}", hash.finalize()) == asset.sha256,
        "Size or SHA-256 mismatch for {}",
        asset.path
    );
    Ok(())
}

fn executable(root: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = destination(root, SERVER)?;
        if fs::metadata(&file)?.permissions().mode() & 0o100 == 0 {
            fs::set_permissions(file, fs::Permissions::from_mode(0o755))?;
        }
    }
    #[cfg(windows)]
    let _ = root;
    Ok(())
}

fn install(root: &Path, stage: tempfile::TempDir, files: &[&str]) -> Result<()> {
    let mut backups: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let apply = (|| -> Result<()> {
        for (i, name) in files.iter().enumerate() {
            let dest = destination(root, name)?;
            fs::create_dir_all(dest.parent().unwrap())?;
            let backup = if dest.try_exists()? {
                ensure!(dest.is_file(), "Invalid server file {name}");
                let backup = stage.path().join(format!("old-{i}"));
                fs::rename(&dest, &backup)?;
                Some(backup)
            } else {
                None
            };
            backups.push((dest.clone(), backup));
            fs::rename(stage.path().join(i.to_string()), dest)?;
        }
        executable(root)
    })();
    if let Err(err) = apply {
        let mut failed = false;
        for (dest, backup) in backups.into_iter().rev() {
            if let Some(old) = backup {
                failed |= fs::rename(old, dest).is_err();
            } else if dest.exists() {
                failed |= fs::remove_file(dest).is_err();
            }
        }
        if failed {
            bail!(
                "Recovery files kept in {} after {err}",
                stage.keep().display()
            )
        }
        return Err(err);
    }
    Ok(())
}

fn verified_cache(cfg: &LauncherConfig, root: &Path) -> Result<()> {
    let bytes = fs::read(destination(root, MANIFEST)?)?;
    ensure!(
        hexadecimal(&cfg.installed_commit, 40) && digest(&bytes) == cfg.installed_manifest_hash,
        "Unverified manifest"
    );
    let local = inspect(root, cfg.installed_commit.clone(), bytes)?;
    ensure!(local.pending.is_empty(), "Incomplete cache");
    executable(root)
}

async fn run_sync(state: &Arc<AppState>, allow_cached: bool) -> Result<String> {
    let mut cfg = state.config.read().await.clone();
    let root = cfg.resolve_install_dir(&state.data_dir);
    fs::create_dir_all(&root)?;
    let http = client(&cfg)?;
    progress(
        state,
        "checking",
        2.0,
        "Checking server files…".into(),
        false,
    );
    let plan = match remote_plan(&http, &cfg, &root).await {
        Ok(plan) => plan,
        Err(err) if allow_cached && verified_cache(&cfg, &root).is_ok() => {
            state
                .push_log("WARN", "update", format!("Update unavailable. {err}"))
                .await;
            return Ok("Starting with the last verified server files.".into());
        }
        Err(err) => return Err(err),
    };
    let count = plan.pending.len();
    let bytes: u64 = plan.pending.iter().map(|a| a.size).sum();
    let mut done = 0;
    let stage = tempfile::Builder::new()
        .prefix(".ashen-update-")
        .tempdir_in(&root)?;
    let mut files = Vec::new();
    for (i, asset) in plan.pending.iter().enumerate() {
        let message = format!("Downloading {}/{} · {}", i + 1, count, asset.path);
        state.push_log("SYNC", "update", &message).await;
        progress(
            state,
            "downloading",
            5.0 + 88.0 * done as f32 / bytes as f32,
            message,
            false,
        );
        download(
            &http,
            &cfg,
            &plan.commit,
            &plan.resource_branch,
            asset,
            &stage.path().join(i.to_string()),
        )
        .await?;
        files.push(asset.path.as_str());
        done += asset.size;
    }
    let hash = digest(&plan.bytes);
    let manifest_path = destination(&root, MANIFEST)?;
    if fs::read(&manifest_path).ok().as_deref() != Some(&plan.bytes) {
        fs::write(stage.path().join(count.to_string()), &plan.bytes)?;
        files.push(MANIFEST);
    }
    progress(
        state,
        "installing",
        96.0,
        "Applying verified files…".into(),
        false,
    );
    install(&root, stage, &files)?;
    if cfg.installed_commit != plan.commit || cfg.installed_manifest_hash != hash {
        cfg.installed_commit = plan.commit;
        cfg.installed_manifest_hash = hash;
        cfg.save(&state.data_dir)?;
        *state.config.write().await = cfg.clone();
        let _ = state.events.send(WsEvent::ConfigUpdated(cfg.masked()));
    }
    if count==0 {
        Ok(format!("All {} server files verified.", plan.count))
    } else {
        Ok(format!("Verified {} files · Updated {count} ({:.2} MiB)",plan.count,bytes as f64 / 1048576.0))
    }
}

async fn sync_locked(state: &Arc<AppState>, auto: bool) -> Result<()> {
    ensure!(
        state.runtime.lock().await.child.is_none(),
        "Stop the server before syncing files"
    );
    *state.syncing.write().await = true;
    let result = run_sync(state, auto).await;
    *state.syncing.write().await = false;
    let (level, stage, message) = match &result {
        Ok(message) => ("SYNC", "done", message.clone()),
        Err(error) => ("ERROR", "error", format!("Sync failed: {error}")),
    };
    state.push_log(level, "update", &message).await;
    progress(
        state,
        stage,
        if result.is_ok() { 100.0 } else { 0.0 },
        message,
        true,
    );
    result.map(|_| ())
}

pub async fn sync_before_start(state: &Arc<AppState>) -> Result<()> {
    sync_locked(state, true).await
}

pub async fn sync_from_github(state: Arc<AppState>) -> Result<()> {
    let _operation = state
        .operation
        .try_lock()
        .context("Server operation in progress")?;
    sync_locked(&state, false).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(root: &Path) -> serde_json::Value {
        let mut files = Vec::new();
        for name in [
            SERVER,
            LIBRARY,
            "assets/worldgen/26.3/surface.json",
            "assets/worldgen/expedition.bin",
            "assets/worldgen/groves.bin",
            "assets/worldgen/extra_sites.bin",
            "assets/worldgen/settlements.bin",
            "enet-LICENSE.txt",
            "monocypher-LICENCE.md",
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"sample").unwrap();
            files.push(json!({"source":if name==SERVER{format!("{PLATFORM}/{name}")}else{name.to_string()},"path":name,"sha256":digest(b"sample"),"size":6}));
        }
        let mut data =
            json!({"schema":1,"version":"a".repeat(40),"windows":[],"linux":[],"shared":[]});
        data[PLATFORM] = files.into();
        data
    }

    #[test]
    fn repair_same_size_and_missing() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let bytes = serde_json::to_vec(&fixture(root)).unwrap();
        let cfg = LauncherConfig {
            installed_commit: "1".repeat(40),
            installed_manifest_hash: digest(&bytes),
            ..Default::default()
        };
        fs::write(root.join(MANIFEST), &bytes).unwrap();
        verified_cache(&cfg, root).unwrap();
        fs::write(root.join(SERVER), b"broken").unwrap();
        fs::remove_file(root.join(LIBRARY)).unwrap();
        assert!(verified_cache(&cfg, root).is_err());
        let plan = inspect(root, cfg.installed_commit, bytes).unwrap();
        assert_eq!(plan.pending.len(), 2);
        assert_eq!(plan.pending[0].path, SERVER);
        assert_eq!(plan.pending[1].path, LIBRARY);
    }

    #[test]
    fn reject_foreign_and_duplicate_paths() {
        let dir = tempfile::tempdir().unwrap();
        let data = fixture(dir.path());
        for path in [
            "worlds/save",
            "launcher.json",
            "assets/worldgen/../worlds/a",
            "assets/worldgen/a:stream",
            "assets/worldgen/some\\secret",
            "/tmp/a",
            "other",
            "assets/worldgen/groves.bin",
        ] {
            let mut bad = data.clone();
            bad["shared"] = json!([{"source":path,"path":path,"sha256":digest(b"a"),"size":1}]);
            assert!(inspect(
                dir.path(),
                "1".repeat(40),
                serde_json::to_vec(&bad).unwrap()
            )
            .is_err());
        }
    }

    #[test]
    fn failed_replacement_restores_previous_files() {
        let root = tempfile::tempdir().unwrap();
        let stage = tempfile::tempdir_in(root.path()).unwrap();
        fs::write(root.path().join(SERVER), b"before").unwrap();
        fs::write(root.path().join(MANIFEST), b"original").unwrap();
        fs::write(stage.path().join("0"), b"after").unwrap();
        assert!(install(root.path(), stage, &[SERVER, MANIFEST]).is_err());
        assert_eq!(fs::read(root.path().join(SERVER)).unwrap(), b"before");
        assert_eq!(fs::read(root.path().join(MANIFEST)).unwrap(), b"original");
    }

    #[test]
    fn existing_settings_keep_world_and_custom_branches() {
        let dir = tempfile::tempdir().unwrap();
        let path = LauncherConfig::config_path(dir.path());
        fs::write(
            &path,
            br#"{"github_repo":"foxstudio-201/AshenWilds","github_branch":"server-dist","github_token":"old","world_file":"worlds/survival.world"}"#,
        )
        .unwrap();
        let cfg = LauncherConfig::load(dir.path());
        assert!(cfg.auto_sync);
        assert_eq!(cfg.github_branch, "main");
        assert_eq!(cfg.github_repo, PUBLIC_REPO);
        assert!(cfg.auto_update_app);
        assert_eq!(cfg.world_file, "worlds/survival.world");
        fs::write(&path, br#"{"github_branch":"custom","auto_sync":false}"#).unwrap();
        let cfg = LauncherConfig::load(dir.path());
        assert!(!cfg.auto_sync);
        assert_eq!(cfg.github_branch, "custom");
    }
}
