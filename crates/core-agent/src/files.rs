use crate::api::check_auth;
use crate::process::AppState;
use axum::body::{Body, Bytes};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use futures_util::{stream, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const LIMIT: usize = 64 * 1024 * 1024;
const ROOTS: [&str; 3] = ["worlds", "mods", "backups"];
type Failure = (StatusCode, &'static str);
type Reply<T> = Result<T, Failure>;
const INVALID: Failure = (
    StatusCode::BAD_REQUEST,
    "Choose a valid name and file type.",
);
const DENIED: Failure = (StatusCode::FORBIDDEN, "This path is protected.");
const LARGE: Failure = (
    StatusCode::PAYLOAD_TOO_LARGE,
    "Each file must be 64 MiB or smaller.",
);
const BUSY: Failure = (
    StatusCode::CONFLICT,
    "A server operation is in progress. Try again shortly.",
);

#[derive(Deserialize)]
pub struct Location {
    path: String,
}

fn authorize(state: &AppState, headers: &HeaderMap) -> Reply<()> {
    check_auth(state, headers).map_err(|s| (s, "Sign in to manage files."))
}

fn io(err: std::io::Error) -> Failure {
    match err.kind() {
        ErrorKind::AlreadyExists => (StatusCode::CONFLICT, "This name is already in use."),
        ErrorKind::NotFound => (
            StatusCode::NOT_FOUND,
            "The file or folder no longer exists.",
        ),
        ErrorKind::DirectoryNotEmpty => (StatusCode::CONFLICT, "Empty the folder first."),
        ErrorKind::PermissionDenied => DENIED,
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            "File operation failed. Check permissions and free space.",
        ),
    }
}

fn valid_part(part: &str) -> bool {
    let base = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    !base.is_empty()
        && part.len() <= 180
        && !part.to_ascii_lowercase().ends_with(".players")
        && !part.starts_with(['.', ' '])
        && !part.ends_with(['.', ' '])
        && !part.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && !part
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !matches!(
            base.as_str(),
            "AUX" | "NUL" | "PRN" | "CON" | "CONIN$" | "CONOUT$"
        )
        && !((base.starts_with("COM") || base.starts_with("LPT")) && base[3..].chars().count() == 1)
}

fn valid_file(name: &str) -> bool {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "world"
            | "zip"
            | "json"
            | "txt"
            | "toml"
            | "png"
            | "glb"
            | "ogg"
            | "wav"
            | "pack"
            | "dat"
            | "bin"
            | "csv"
            | "yaml"
            | "yml"
    )
}

fn inspect(_path: &Path, meta: &Metadata) -> Reply<()> {
    if !(meta.is_dir() || meta.is_file()) {
        return Err(DENIED);
    }
    #[cfg(windows)]
    {
        use std::os::windows::{fs::MetadataExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
        };
        if meta.file_attributes() & 0x400 != 0 {
            return Err(DENIED);
        }
        if meta.is_file() {
            let file = fs::File::open(_path).map_err(io)?;
            let mut info = BY_HANDLE_FILE_INFORMATION::default();
            if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
                || info.nNumberOfLinks != 1
            {
                return Err(DENIED);
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.is_file() && meta.nlink() != 1 {
            return Err(DENIED);
        }
    }
    Ok(())
}

fn resolve(root: &Path, relative: &str, create: bool, listing: bool) -> Reply<PathBuf> {
    let parts: Vec<_> = relative.split('/').collect();
    if relative.len() > 720
        || parts.len() > 10
        || !ROOTS.contains(&parts[0])
        || (!listing && parts.len() < 2)
        || !parts.iter().all(|s| valid_part(s))
    {
        return Err(INVALID);
    }
    fs::create_dir_all(root).map_err(io)?;
    inspect(root, &fs::symlink_metadata(root).map_err(io)?)?;
    let mut path = root.to_owned();
    for (i, name) in parts.iter().enumerate() {
        path.push(name);
        let last = i + 1 == parts.len();
        if i == 0 {
            match fs::create_dir(&path) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(io(e)),
                _ => {}
            }
        }
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                inspect(&path, &m)?;
                if last && create {
                    return Err(io(ErrorKind::AlreadyExists.into()));
                }
                if (!last || listing) && !m.is_dir() {
                    return Err(INVALID);
                }
                if m.is_file() && !valid_file(name) {
                    return Err(DENIED);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound && last && create => {}
            Err(e) => return Err(io(e)),
        }
    }
    Ok(path)
}

async fn lock_area<'a>(
    state: &'a AppState,
    relative: &str,
    write: bool,
) -> Reply<(tokio::sync::MutexGuard<'a, ()>, PathBuf)> {
    let guard = state.operation.try_lock().map_err(|_| BUSY)?;
    if (write || relative.starts_with("worlds/"))
        && !relative.starts_with("backups/")
        && state.runtime.lock().await.child.is_some()
    {
        return Err((
            StatusCode::CONFLICT,
            "Stop the server first or use Backups.",
        ));
    }
    let root = state
        .config
        .read()
        .await
        .resolve_install_dir(&state.data_dir);
    Ok((guard, root))
}

pub async fn list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(loc): Query<Location>,
) -> Reply<Json<Value>> {
    authorize(&state, &headers)?;
    let root = state
        .config
        .read()
        .await
        .resolve_install_dir(&state.data_dir);
    let path = resolve(&root, &loc.path, false, true)?;
    let mut items = Vec::new();
    for entry in fs::read_dir(path).map_err(io)? {
        let entry = entry.map_err(io)?;
        let Some(name) = entry.file_name().to_str().map(String::from) else {
            continue;
        };
        if !valid_part(&name) {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if inspect(&entry.path(), &meta).is_err() || (!meta.is_dir() && !valid_file(&name)) {
            continue;
        }
        let time = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        items.push(json!({"name":name,"folder":meta.is_dir(),"size":meta.len(),"modified":time}));
    }
    Ok(Json(json!({"items":items})))
}

pub async fn folder(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(loc): Query<Location>,
) -> Reply<Json<Value>> {
    authorize(&state, &headers)?;
    let (_guard, root) = lock_area(&state, &loc.path, true).await?;
    let path = resolve(&root, &loc.path, true, false)?;
    fs::create_dir(path).map_err(io)?;
    state
        .push_log("FILE", "files", format!("Created folder {}", loc.path))
        .await;
    Ok(Json(json!({"ok":true})))
}

pub async fn remove(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(loc): Query<Location>,
) -> Reply<Json<Value>> {
    authorize(&state, &headers)?;
    let (_guard, root) = lock_area(&state, &loc.path, true).await?;
    let path = resolve(&root, &loc.path, false, false)?;
    if path.is_dir() {
        fs::remove_dir(path).map_err(io)?;
    } else {
        fs::remove_file(path).map_err(io)?;
    }
    state
        .push_log("FILE", "files", format!("Deleted {}", loc.path))
        .await;
    Ok(Json(json!({"ok":true})))
}

pub async fn download(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(loc): Query<Location>,
) -> Reply<Response> {
    authorize(&state, &headers)?;
    let (_guard, root) = lock_area(&state, &loc.path, false).await?;
    let path = resolve(&root, &loc.path, false, false)?;
    if !path.is_file() {
        return Err(INVALID);
    }
    let file = tokio::fs::File::open(&path).await.map_err(io)?;
    let data = stream::try_unfold(file, |mut file| async move {
        let mut buf = vec![0u8; 65536];
        let n = file.read(&mut buf).await?;
        buf.truncate(n);
        Ok::<_, std::io::Error>((n != 0).then(|| (Bytes::from(buf), file)))
    });
    Ok((
        [
            ("content-type", "application/octet-stream"),
            ("content-disposition", "attachment"),
            ("cache-control", "private, no-store"),
            ("x-content-type-options", "nosniff"),
        ],
        Body::from_stream(data),
    )
        .into_response())
}

pub async fn upload(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(loc): Query<Location>,
    body: Body,
) -> Reply<Json<Value>> {
    authorize(&state, &headers)?;
    if !valid_file(&loc.path) {
        return Err(INVALID);
    }
    let (guard, root) = lock_area(&state, &loc.path, true).await?;
    let path = resolve(&root, &loc.path, true, false)?;
    let temp = tempfile::NamedTempFile::new_in(path.parent().ok_or(INVALID)?).map_err(io)?;
    drop(guard);
    let (fd, temp) = temp.into_parts();
    let mut file = tokio::fs::File::from_std(fd);
    let mut stream = body.into_data_stream();
    let mut size = 0;
    while let Some(chunk) = tokio::time::timeout(Duration::from_secs(30), stream.next())
        .await
        .map_err(|_| (StatusCode::REQUEST_TIMEOUT, "Upload timed out."))?
    {
        let chunk = chunk.map_err(|_| (StatusCode::BAD_REQUEST, "Upload interrupted."))?;
        size += chunk.len();
        if size > LIMIT {
            return Err(LARGE);
        }
        file.write_all(&chunk).await.map_err(io)?;
    }
    file.flush().await.map_err(io)?;
    drop(file);
    let (_guard, current) = lock_area(&state, &loc.path, true).await?;
    if current != root || resolve(&root, &loc.path, true, false)? != path {
        return Err(BUSY);
    }
    temp.persist_noclobber(&path).map_err(|e| io(e.error))?;
    state
        .push_log(
            "FILE",
            "files",
            format!("Uploaded {} ({size} bytes)", loc.path),
        )
        .await;
    Ok(Json(json!({"ok":true,"size":size})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confines_file_operations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for p in [
            "",
            "worlds",
            "/mods/x",
            "mods/../a.world",
            "mods/./foo",
            "mods/test:run",
            "mods/CON.txt",
            "backups/.private",
            "worlds/a\\b",
            "mods/b.",
            "mods/ /x",
            "assets/a.png",
            "mods//a",
        ] {
            assert!(resolve(root, p, true, false).is_err(), "{p}");
        }
        let file = resolve(root, "worlds/Rừng.world", true, false).unwrap();
        fs::write(&file, b"one").unwrap();
        assert!(resolve(root, "worlds/Rừng.world", true, false).is_err());
        assert_eq!(
            resolve(root, "worlds/Rừng.world", false, false).unwrap(),
            file
        );
        for name in ["a.exe", "b.access", "c.lock", "d.dll", "e.key", "f.ps1"] {
            assert!(!valid_file(name));
        }
        fs::hard_link(&file, root.join("worlds/hard.json")).unwrap();
        assert!(resolve(root, "worlds/hard.json", false, false).is_err());
        assert!(resolve(root, "worlds/test.world.players/foo.json", true, false).is_err());
        #[cfg(unix)]
        {
            resolve(root, "mods", false, true).unwrap();
            std::os::unix::fs::symlink(root, root.join("mods/link")).unwrap();
            assert!(resolve(root, "mods/link/secret.json", false, false).is_err());
        }
    }
}
