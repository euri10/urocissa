//! Owner-only resumable uploads. Each acknowledged chunk is durable on disk;
//! an incomplete HTTP body never advances the confirmed offset.
use super::post_upload::{build_presigned_metadata, set_last_modified_time};
use crate::public::constant::storage::get_data_path;
use crate::public::constant::{VALID_IMAGE_EXTENSIONS, VALID_VIDEO_EXTENSIONS};
use crate::public::error::{AppError, ErrorKind, ResultExt};
use crate::public::structure::config::AppConfig;
use crate::router::builder::extract_limit;
use crate::router::fairing::guard_auth::GuardAuth;
use crate::router::fairing::guard_read_only_mode::GuardReadOnlyMode;
use crate::router::{AppResult, GuardResult};
use crate::tasks::actor::deduplicate::PresignedMetadata;
use crate::workflow::index_with_presigned_metadata;
use rocket::State;
use rocket::data::{Data, ToByteUnit};
use rocket::serde::json::Json;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;
use uuid::Uuid;

const CHUNK_BYTES: u64 = 8 * 1024 * 1024;
const TTL: Duration = Duration::from_hours(24);
const MAX_ACTIVE: usize = 4;
const MAX_RESERVED: u64 = 20 * 1024 * 1024 * 1024;
// Owner's upload queue is sequential. Serialize session mutation/finalization;
// never hold this lock while waiting for a chunk's network body.
static SESSIONS: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadRequest {
    name: String,
    size: u64,
    last_modified: u64,
    #[serde(default)]
    album_ids: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    publish_immediately: bool,
    autotag: Option<bool>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct UploadStatus {
    offset: u64,
    complete: bool,
}

fn invalid(message: &str) -> AppError {
    AppError::new(ErrorKind::InvalidInput, message)
}

fn io_error(error: std::io::Error) -> AppError {
    AppError::from_err(ErrorKind::IO, error.into())
}

fn root() -> PathBuf {
    get_data_path().join("resumable-uploads")
}

fn session_path(root: &Path, id: &str) -> AppResult<PathBuf> {
    let id = Uuid::parse_str(id).map_err(|_| invalid("Invalid upload ID"))?;
    Ok(root.join(id.to_string()))
}

fn validate_request(request: &UploadRequest, limit: u64) -> AppResult<PresignedMetadata> {
    if request.size == 0 || request.size > limit || request.size > MAX_RESERVED {
        return Err(invalid("File exceeds the upload limit or is empty"));
    }
    let (stem, ext) = request
        .name
        .rsplit_once('.')
        .ok_or_else(|| invalid("Missing file extension"))?;
    if stem.is_empty()
        || request.name.len() > 180
        || request.name.contains(['/', '\\'])
        || request.name.chars().any(char::is_control)
    {
        return Err(invalid("Invalid upload filename"));
    }
    let ext = ext.to_ascii_lowercase();
    if !VALID_IMAGE_EXTENSIONS.contains(&ext.as_str())
        && !VALID_VIDEO_EXTENSIONS.contains(&ext.as_str())
    {
        return Err(invalid("Unsupported file format"));
    }
    let mut metadata = build_presigned_metadata(
        None,
        Some(serde_json::to_string(&request.album_ids).map_err(anyhow::Error::from)?),
        Some(serde_json::to_string(&request.tags).map_err(anyhow::Error::from)?),
    )?;
    metadata.publish_immediately = request.publish_immediately;
    metadata.auto_tags_off = !request.autotag.unwrap_or(true);
    Ok(metadata)
}

fn read_request(path: &Path) -> AppResult<UploadRequest> {
    let bytes = fs::read(path.join("request.json")).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            AppError::new(
                ErrorKind::NotFound,
                "Upload session expired; restart upload",
            )
        } else {
            io_error(error)
        }
    })?;
    serde_json::from_slice(&bytes).map_err(|e| AppError::from_err(ErrorKind::IO, e.into()))
}

fn status(path: &Path, request: &UploadRequest) -> AppResult<UploadStatus> {
    let complete = path.join("complete").is_file();
    let offset = if complete {
        request.size
    } else {
        fs::metadata(path.join("part")).map_err(io_error)?.len()
    };
    if offset > request.size {
        return Err(invalid("Invalid stored upload size"));
    }
    Ok(UploadStatus { offset, complete })
}

fn reserve(root: &Path) -> AppResult<(usize, u64)> {
    fs::create_dir_all(root).map_err(io_error)?;
    let mut count = 0;
    let mut reserved = 0u64;
    for entry in fs::read_dir(root).map_err(io_error)? {
        let entry = entry.map_err(io_error)?;
        if !entry.file_type().map_err(io_error)?.is_dir()
            || Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err()
        {
            continue;
        }
        let path = entry.path();
        let latest = ["request.json", "part", "complete"]
            .iter()
            .filter_map(|name| fs::metadata(path.join(name)).ok()?.modified().ok())
            .max()
            .unwrap_or(
                entry
                    .metadata()
                    .map_err(io_error)?
                    .modified()
                    .map_err(io_error)?,
            );
        if SystemTime::now().duration_since(latest).unwrap_or_default() > TTL {
            fs::remove_dir_all(&path).map_err(io_error)?;
            continue;
        }
        if path.join("complete").is_file() {
            // A process can stop just after publishing the completion marker.
            match fs::remove_file(path.join("part")) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(io_error(e)),
            }
            continue;
        }
        let request = read_request(&path)?;
        count += 1;
        reserved = reserved.saturating_add(request.size);
    }
    Ok((count, reserved))
}

fn start_session(
    root: &Path,
    id: &str,
    request: &UploadRequest,
    limit: u64,
) -> AppResult<UploadStatus> {
    validate_request(request, limit)?;
    let (count, reserved) = reserve(root)?;
    let path = session_path(root, id)?;
    if path.exists() {
        if read_request(&path)? != *request {
            return Err(AppError::new(
                ErrorKind::Conflict,
                "Upload session metadata changed",
            ));
        }
        return status(&path, request);
    }
    if count >= MAX_ACTIVE || reserved.saturating_add(request.size) > MAX_RESERVED {
        return Err(AppError::new(
            ErrorKind::Conflict,
            "Too many incomplete uploads; retry existing uploads first",
        ));
    }
    fs::create_dir(&path).map_err(io_error)?;
    let create = (|| -> AppResult<()> {
        fs::File::create(path.join("part")).map_err(io_error)?;
        let mut request_file = fs::File::create(path.join("request.json")).map_err(io_error)?;
        request_file
            .write_all(&serde_json::to_vec(request).map_err(anyhow::Error::from)?)
            .map_err(io_error)?;
        request_file.sync_all().map_err(io_error)?;
        Ok(())
    })();
    if let Err(error) = create {
        let _ = fs::remove_dir_all(&path);
        return Err(error);
    }
    status(&path, request)
}

async fn append_chunk(path: &Path, offset: u64, bytes: &[u8]) -> AppResult<UploadStatus> {
    let request = read_request(path)?;
    let current = status(path, &request)?;
    if current.complete || current.offset != offset {
        // The previous response may have been lost. Return the authoritative
        // offset, rather than append duplicate bytes or trust client progress.
        return Ok(current);
    }
    let expected = CHUNK_BYTES.min(request.size - current.offset);
    if expected == 0 || bytes.len() as u64 != expected {
        return Err(invalid("Incomplete or invalid upload chunk"));
    }
    let mut part = tokio::fs::OpenOptions::new()
        .append(true)
        .open(path.join("part"))
        .await
        .map_err(io_error)?;
    part.write_all(bytes).await.map_err(io_error)?;
    part.sync_data().await.map_err(io_error)?;
    status(path, &request)
}

#[post("/post/upload/resumable/<id>/start", data = "<request>")]
pub async fn start(
    _auth: GuardAuth,
    read_only: GuardResult<GuardReadOnlyMode>,
    config: &State<AppConfig>,
    id: &str,
    request: Json<UploadRequest>,
) -> AppResult<Json<UploadStatus>> {
    let _ = read_only?;
    let _guard = SESSIONS.lock().await;
    Ok(Json(start_session(
        &root(),
        id,
        &request,
        upload_limit(config),
    )?))
}

#[post("/post/upload/resumable/<id>/chunk?<offset>", data = "<data>")]
pub async fn chunk(
    _auth: GuardAuth,
    read_only: GuardResult<GuardReadOnlyMode>,
    id: &str,
    offset: Option<u64>,
    data: Data<'_>,
) -> AppResult<Json<UploadStatus>> {
    let _ = read_only?;
    let offset = offset.ok_or_else(|| invalid("Missing upload offset"))?;
    let path = session_path(&root(), id)?;
    let bytes = data
        .open(CHUNK_BYTES.bytes())
        .into_bytes()
        .await
        .map_err(io_error)?;
    if !bytes.is_complete() {
        return Err(invalid("Upload chunk exceeds size limit"));
    }
    let bytes = bytes.into_inner();
    let result = tokio::spawn(async move {
        let _guard = SESSIONS.lock().await;
        append_chunk(&path, offset, &bytes).await
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(result))
}

#[post("/post/upload/resumable/<id>/finish")]
pub async fn finish(
    _auth: GuardAuth,
    read_only: GuardResult<GuardReadOnlyMode>,
    config: &State<AppConfig>,
    id: &str,
) -> AppResult<Json<UploadStatus>> {
    let _ = read_only?;
    let path = session_path(&root(), id)?;
    let limit = upload_limit(config);
    // A disconnected HTTP client must not cancel indexing halfway through.
    let result = tokio::spawn(async move {
        let _guard = SESSIONS.lock().await;
        let request = read_request(&path)?;
        let current = status(&path, &request)?;
        if current.complete {
            return Ok(current);
        }
        if current.offset != request.size {
            return Err(invalid("Upload is incomplete"));
        }
        let metadata = validate_request(&request, limit)?;
        let (stem, ext) = request
            .name
            .rsplit_once('.')
            .ok_or_else(|| invalid("Invalid filename"))?;
        let session = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| invalid("Invalid session"))?;
        let final_path = get_data_path()
            .join("upload")
            .join(format!("{stem}-{session}.{}", ext.to_ascii_lowercase()));
        let part = path.join("part");
        set_last_modified_time(&part, request.last_modified)?;
        // Keep the confirmed bytes until indexing succeeds. The temporary
        // upload link uses the normal upload directory and deletion workflow.
        match fs::hard_link(&part, &final_path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(io_error(e)),
        }
        index_with_presigned_metadata(final_path, metadata)
            .await
            .or_raise(|| (ErrorKind::Internal, "Failed to index uploaded file"))?;
        fs::File::create(path.join("complete"))
            .map_err(io_error)?
            .sync_all()
            .map_err(io_error)?;
        fs::remove_file(part).map_err(io_error)?;
        Ok(UploadStatus {
            offset: request.size,
            complete: true,
        })
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(result))
}

#[post("/post/upload/resumable/<id>/discard")]
pub async fn discard(
    _auth: GuardAuth,
    read_only: GuardResult<GuardReadOnlyMode>,
    id: &str,
) -> AppResult<()> {
    let _ = read_only?;
    let path = session_path(&root(), id)?;
    let _guard = SESSIONS.lock().await;
    discard_session(&path)
}

fn discard_session(path: &Path) -> AppResult<()> {
    if !path.exists() || path.join("complete").is_file() {
        return Ok(());
    }
    fs::remove_dir_all(path).map_err(io_error)
}

fn upload_limit(config: &AppConfig) -> u64 {
    extract_limit(config, "file", "10GiB")
        .min(extract_limit(config, "data-form", "10GiB"))
        .as_u64()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(size: u64) -> UploadRequest {
        UploadRequest {
            name: "drone.mp4".into(),
            size,
            last_modified: 1_700_000_000_000,
            album_ids: vec!["album".into()],
            tags: vec!["travel".into()],
            publish_immediately: false,
            autotag: Some(false),
        }
    }

    #[tokio::test]
    async fn interrupted_and_duplicate_chunks_resume_from_durable_offset() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let request = request(CHUNK_BYTES + 3);
        let first = start_session(root.path(), &id, &request, request.size).unwrap();
        assert_eq!(first.offset, 0);
        let path = session_path(root.path(), &id).unwrap();
        assert!(append_chunk(&path, 0, b"truncated").await.is_err());
        assert_eq!(status(&path, &request).unwrap().offset, 0);
        let chunk = vec![5; usize::try_from(CHUNK_BYTES).unwrap()];
        assert_eq!(
            append_chunk(&path, 0, &chunk).await.unwrap().offset,
            CHUNK_BYTES
        );
        // Simulate a lost acknowledgement and a new start/status request.
        assert_eq!(
            start_session(root.path(), &id, &request, request.size)
                .unwrap()
                .offset,
            CHUNK_BYTES
        );
        assert_eq!(
            append_chunk(&path, 0, &chunk).await.unwrap().offset,
            CHUNK_BYTES
        );
        assert_eq!(
            append_chunk(&path, CHUNK_BYTES, b"end")
                .await
                .unwrap()
                .offset,
            request.size
        );
        let bytes = fs::read(path.join("part")).unwrap();
        assert_eq!(&bytes[..chunk.len()], chunk);
        assert_eq!(&bytes[chunk.len()..], b"end");
    }

    #[test]
    fn session_metadata_limits_and_cleanup_are_bounded() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let mut req = request(10);
        assert!(start_session(root.path(), &id, &req, 9).is_err());
        assert!(start_session(root.path(), "../escape", &req, 10).is_err());
        req.name = "../drone.mp4".into();
        assert!(start_session(root.path(), &id, &req, 10).is_err());
        req.name = "drone.mp4".into();
        start_session(root.path(), &id, &req, 10).unwrap();
        let mut changed = req.clone();
        changed.name = "other.mp4".into();
        assert!(start_session(root.path(), &id, &changed, 10).is_err());
        for _ in 1..MAX_ACTIVE {
            start_session(root.path(), &Uuid::new_v4().to_string(), &req, 10).unwrap();
        }
        assert!(start_session(root.path(), &Uuid::new_v4().to_string(), &req, 10).is_err());
        let path = session_path(root.path(), &id).unwrap();
        let stale = filetime::FileTime::from_unix_time(1_000, 0);
        for name in ["part", "request.json"] {
            filetime::set_file_mtime(path.join(name), stale).unwrap();
        }
        start_session(root.path(), &Uuid::new_v4().to_string(), &req, 10).unwrap();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn completion_ack_and_cleanup_are_idempotent() {
        let root = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4().to_string();
        let req = request(3);
        start_session(root.path(), &id, &req, 3).unwrap();
        let path = session_path(root.path(), &id).unwrap();
        append_chunk(&path, 0, b"abc").await.unwrap();
        fs::File::create(path.join("complete")).unwrap();
        assert_eq!(
            start_session(root.path(), &id, &req, 3).unwrap(),
            UploadStatus {
                offset: 3,
                complete: true
            }
        );
        assert!(!path.join("part").exists());
        assert_eq!(append_chunk(&path, 0, b"abc").await.unwrap().offset, 3);
        discard_session(&path).unwrap();
        assert!(path.join("complete").exists());
        let other = Uuid::new_v4().to_string();
        start_session(root.path(), &other, &req, 3).unwrap();
        let other_path = session_path(root.path(), &other).unwrap();
        discard_session(&other_path).unwrap();
        discard_session(&other_path).unwrap();
        assert!(!other_path.exists());
    }
}
