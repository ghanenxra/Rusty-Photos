//! Background read-only exporter copying selected items or the whole library (organized by
//! per-app/album subdirectory, without flat `All Photos` or `All Videos` duplicates) to a PC folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rp_core::{
    DeviceTransport, ExportConflict, ExportProgress, ExportResult, MediaSummary, RemoteId,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tracing::warn;

/// Copy selected items flat into `dest_dir` with conflict handling and timestamp preservation.
pub async fn export_items(
    transport: Arc<dyn DeviceTransport>,
    items: Vec<MediaSummary>,
    dest_dir: PathBuf,
    conflict: ExportConflict,
    cancel: Arc<AtomicBool>,
    progress_tx: mpsc::UnboundedSender<ExportProgress>,
) -> ExportResult {
    let pairs = items.into_iter().map(|m| (m, String::new())).collect();
    export_pairs(transport, pairs, dest_dir, conflict, cancel, progress_tx).await
}

/// Backup the full library organized by each item's app/folder directory (`Camera`,
/// `WhatsApp Images`, `Telegram Images`, etc.) without creating `All Photos` / `All Videos`.
pub async fn export_library_by_folder(
    transport: Arc<dyn DeviceTransport>,
    items_with_folders: Vec<(MediaSummary, String)>,
    dest_dir: PathBuf,
    conflict: ExportConflict,
    cancel: Arc<AtomicBool>,
    progress_tx: mpsc::UnboundedSender<ExportProgress>,
) -> ExportResult {
    export_pairs(
        transport,
        items_with_folders,
        dest_dir,
        conflict,
        cancel,
        progress_tx,
    )
    .await
}

async fn export_pairs(
    transport: Arc<dyn DeviceTransport>,
    items: Vec<(MediaSummary, String)>,
    dest_dir: PathBuf,
    conflict: ExportConflict,
    cancel: Arc<AtomicBool>,
    progress_tx: mpsc::UnboundedSender<ExportProgress>,
) -> ExportResult {
    let mut result = ExportResult {
        destination: dest_dir.clone(),
        ..ExportResult::default()
    };
    if let Err(e) = fs::create_dir_all(&dest_dir) {
        result.failed = items.len();
        result.first_error = Some(format!("Cannot create folder: {e}"));
        return result;
    }

    let total = items.len();
    let mut bytes_copied = 0u64;

    for (idx, (item, folder)) in items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            result.cancelled = true;
            break;
        }
        let _ = progress_tx.send(ExportProgress {
            completed: idx,
            total,
            current_file: item.filename.to_string(),
            bytes_copied,
        });

        let target_dir = if folder.is_empty() {
            dest_dir.clone()
        } else {
            let safe_folder = sanitize_segment(folder, "Other");
            let dir = dest_dir.join(safe_folder);
            if let Err(e) = fs::create_dir_all(&dir) {
                result.failed += 1;
                if result.first_error.is_none() {
                    result.first_error = Some(format!("{}: {e}", item.filename));
                }
                continue;
            }
            dir
        };

        let target = match resolve_target_path(&target_dir, &item.filename, conflict) {
            Some(p) => p,
            None => {
                result.skipped += 1;
                continue;
            }
        };

        let tmp_path = target.with_extension("rp-export.tmp");
        let copy_res = stream_to_file(&transport, &item.remote_id, &tmp_path, &cancel).await;
        match copy_res {
            Ok(Some(written)) => {
                if item.size > 0 && written == 0 {
                    let _ = fs::remove_file(&tmp_path);
                    let msg = format!(
                        "{}: exported 0 bytes (expected {} B)",
                        item.filename, item.size
                    );
                    warn!("{msg}");
                    result.failed += 1;
                    if result.first_error.is_none() {
                        result.first_error = Some(msg);
                    }
                    continue;
                }
                if item.size > 0 && written != item.size {
                    warn!(
                        file = %item.filename,
                        expected_bytes = item.size,
                        written_bytes = written,
                        "Exported byte count differs from indexed remote size"
                    );
                }
                if let Err(e) = fs::rename(&tmp_path, &target) {
                    let _ = fs::remove_file(&tmp_path);
                    result.failed += 1;
                    if result.first_error.is_none() {
                        result.first_error = Some(format!("{}: {e}", item.filename));
                    }
                    continue;
                }
                if item.effective_ts > 0 {
                    let mtime =
                        SystemTime::UNIX_EPOCH + Duration::from_secs(item.effective_ts as u64);
                    if let Ok(f) = fs::File::open(&target) {
                        let _ = f.set_modified(mtime);
                    }
                }
                bytes_copied = bytes_copied.saturating_add(written);
                result.exported += 1;
            }
            Ok(None) => {
                let _ = fs::remove_file(&tmp_path);
                result.cancelled = true;
                break;
            }
            Err(e) => {
                let _ = fs::remove_file(&tmp_path);
                result.failed += 1;
                if result.first_error.is_none() {
                    result.first_error = Some(format!("{}: {e}", item.filename));
                }
            }
        }
    }

    let _ = progress_tx.send(ExportProgress {
        completed: result.exported + result.skipped + result.failed,
        total,
        current_file: String::new(),
        bytes_copied,
    });
    result
}

/// Choose the destination path according to conflict strategy (`None` means skip).
pub fn resolve_target_path(
    dest_dir: &Path,
    filename: &str,
    conflict: ExportConflict,
) -> Option<PathBuf> {
    let candidate = dest_dir.join(sanitize_filename(filename));
    if !candidate.exists() {
        return Some(candidate);
    }
    match conflict {
        ExportConflict::Skip => None,
        ExportConflict::Overwrite => Some(candidate),
        ExportConflict::Rename => {
            let stem = candidate
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("photo");
            let ext = candidate.extension().and_then(|s| s.to_str()).unwrap_or("");
            for n in 1..10_000u32 {
                let name = if ext.is_empty() {
                    format!("{stem} ({n})")
                } else {
                    format!("{stem} ({n}).{ext}")
                };
                let next = dest_dir.join(name);
                if !next.exists() {
                    return Some(next);
                }
            }
            None
        }
    }
}

fn sanitize_filename(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    sanitize_segment(base, "media_item")
}

fn sanitize_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.to_string()
    }
}

async fn stream_to_file(
    transport: &Arc<dyn DeviceTransport>,
    remote_id: &str,
    tmp_path: &Path,
    cancel: &AtomicBool,
) -> Result<Option<u64>, String> {
    let mut reader = transport
        .open_stream(&RemoteId(remote_id.to_string()))
        .await
        .map_err(|e| e.to_string())?;
    let mut file = tokio::fs::File::create(tmp_path)
        .await
        .map_err(|e| e.to_string())?;
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        total = total.saturating_add(n as u64);
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(Some(total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_core::{MediaKind, ThumbState};
    use rp_transport::MockTransport;

    #[test]
    fn resolves_conflicts_and_sanitizes_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        let existing = dir.path().join("IMG_1.jpg");
        fs::write(&existing, b"old").expect("write");

        assert_eq!(
            resolve_target_path(dir.path(), "IMG_1.jpg", ExportConflict::Skip),
            None
        );
        assert_eq!(
            resolve_target_path(dir.path(), "IMG_1.jpg", ExportConflict::Overwrite),
            Some(existing.clone())
        );
        assert_eq!(
            resolve_target_path(dir.path(), "IMG_1.jpg", ExportConflict::Rename),
            Some(dir.path().join("IMG_1 (1).jpg"))
        );
        assert_eq!(sanitize_filename("a/b:c?.jpg"), "b_c_.jpg");
        assert_eq!(
            sanitize_segment("WhatsApp Images.", "Other"),
            "WhatsApp Images"
        );
    }

    #[tokio::test]
    async fn backup_organizes_by_folder_without_all_photos_dir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let tr: Arc<dyn DeviceTransport> = Arc::new(MockTransport::synthetic(2));
        let item_cam = MediaSummary {
            id: 1,
            album_id: 1,
            effective_ts: 1_700_000_000,
            size: 100,
            width: 100,
            height: 100,
            duration_ms: 0,
            kind: MediaKind::Photo,
            thumb_state: ThumbState::Ready,
            is_favorite: false,
            hash: Arc::from("h1"),
            filename: Arc::from("cam.png"),
            remote_id: Arc::from("mock-0"),
            path: Arc::from("DCIM/Camera/cam.png"),
        };
        let item_tg = MediaSummary {
            id: 2,
            album_id: 2,
            remote_id: Arc::from("mock-1"),
            filename: Arc::from("tg.png"),
            path: Arc::from("Pictures/Telegram Images/tg.png"),
            ..item_cam.clone()
        };
        let (tx, _rx) = mpsc::unbounded_channel();
        let res = export_library_by_folder(
            tr,
            vec![
                (item_cam, "Camera".to_string()),
                (item_tg, "Telegram Images".to_string()),
            ],
            dir.path().to_path_buf(),
            ExportConflict::Skip,
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await;
        assert_eq!(res.exported, 2);
        assert!(dir.path().join("Camera").join("cam.png").exists());
        assert!(dir.path().join("Telegram Images").join("tg.png").exists());
        assert!(!dir.path().join("All Photos").exists());
        assert!(!dir.path().join("All Videos").exists());
    }

    #[tokio::test]
    async fn export_preserves_exact_original_bytes_and_rejects_empty_stream() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mock = Arc::new(MockTransport::synthetic(1));
        let mut reader = mock
            .open_stream(&RemoteId("mock-0".into()))
            .await
            .expect("open");
        let mut expected_bytes = Vec::new();
        reader.read_to_end(&mut expected_bytes).await.expect("read");
        assert!(!expected_bytes.is_empty());

        let tr: Arc<dyn DeviceTransport> = mock;
        let item = MediaSummary {
            id: 1,
            album_id: 1,
            effective_ts: 1_700_000_000,
            size: expected_bytes.len() as u64,
            width: 100,
            height: 100,
            duration_ms: 0,
            kind: MediaKind::Photo,
            thumb_state: ThumbState::Ready,
            is_favorite: false,
            hash: Arc::from("h1"),
            filename: Arc::from("orig.png"),
            remote_id: Arc::from("mock-0"),
            path: Arc::from("DCIM/Camera/orig.png"),
        };
        let (tx, _rx) = mpsc::unbounded_channel();
        let res = export_items(
            tr,
            vec![item],
            dir.path().to_path_buf(),
            ExportConflict::Overwrite,
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await;
        assert_eq!(res.exported, 1);
        assert_eq!(res.failed, 0);
        let written = fs::read(dir.path().join("orig.png")).expect("read exported");
        assert_eq!(written, expected_bytes);

        // A missing/empty remote stream must fail loudly when indexed size > 0.
        struct EmptyStreamTransport;
        #[async_trait::async_trait]
        impl DeviceTransport for EmptyStreamTransport {
            async fn connect(&self) -> Result<rp_core::DeviceInfo, rp_core::TransportError> {
                Err(rp_core::TransportError::Unsupported("unused".into()))
            }
            fn list_media(
                &self,
            ) -> futures_core::stream::BoxStream<
                '_,
                Result<rp_core::RemoteEntry, rp_core::TransportError>,
            > {
                Box::pin(futures_util::stream::empty())
            }
            async fn read_thumbnail(
                &self,
                _id: &RemoteId,
            ) -> Result<Option<Vec<u8>>, rp_core::TransportError> {
                Ok(None)
            }
            async fn read_range(
                &self,
                _id: &RemoteId,
                _range: std::ops::Range<u64>,
            ) -> Result<bytes::Bytes, rp_core::TransportError> {
                Ok(bytes::Bytes::new())
            }
            async fn open_stream(
                &self,
                _id: &RemoteId,
            ) -> Result<Box<dyn tokio::io::AsyncRead + Send + Unpin>, rp_core::TransportError>
            {
                Ok(Box::new(std::io::Cursor::new(Vec::<u8>::new())))
            }
            fn events(&self) -> futures_core::stream::BoxStream<'static, rp_core::DeviceEvent> {
                Box::pin(futures_util::stream::empty())
            }
        }
        let empty_tr: Arc<dyn DeviceTransport> = Arc::new(EmptyStreamTransport);
        let bad_item = MediaSummary {
            id: 2,
            album_id: 1,
            effective_ts: 1_700_000_000,
            size: 4096,
            width: 100,
            height: 100,
            duration_ms: 0,
            kind: MediaKind::Photo,
            thumb_state: ThumbState::Ready,
            is_favorite: false,
            hash: Arc::from("h2"),
            filename: Arc::from("missing.jpg"),
            remote_id: Arc::from("does-not-exist"),
            path: Arc::from("DCIM/Camera/missing.jpg"),
        };
        let (tx2, _rx2) = mpsc::unbounded_channel();
        let res2 = export_items(
            empty_tr,
            vec![bad_item],
            dir.path().to_path_buf(),
            ExportConflict::Overwrite,
            Arc::new(AtomicBool::new(false)),
            tx2,
        )
        .await;
        assert_eq!(res2.exported, 0);
        assert_eq!(res2.failed, 1);
        assert!(!dir.path().join("missing.jpg").exists());
    }
}
