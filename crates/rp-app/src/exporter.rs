//! Background read-only exporter copying selected device originals to a PC folder.
//!
//! Features progress events, cancellation, conflict resolution (Skip/Rename/Overwrite), atomic
//! temp-file writes, and original timestamp preservation.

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

/// Copy selected items sequentially into `dest_dir` with conflict handling and timestamp preservation.
pub async fn export_items(
    transport: Arc<dyn DeviceTransport>,
    items: Vec<MediaSummary>,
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

    for (idx, item) in items.iter().enumerate() {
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

        let target = match resolve_target_path(&dest_dir, &item.filename, conflict) {
            Some(p) => p,
            None => {
                result.skipped += 1;
                continue;
            }
        };

        let tmp_path = target.with_extension("rp-export.tmp");
        let copy_res = stream_to_file(&transport, &item.remote_id, &tmp_path).await;
        match copy_res {
            Ok(written) => {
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
    let cleaned: String = base
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            _ => c,
        })
        .collect();
    if cleaned.trim().is_empty() {
        "media_item".to_string()
    } else {
        cleaned
    }
}

async fn stream_to_file(
    transport: &Arc<dyn DeviceTransport>,
    remote_id: &str,
    tmp_path: &Path,
) -> Result<u64, String> {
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
        let n = reader.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).await.map_err(|e| e.to_string())?;
        total = total.saturating_add(n as u64);
    }
    file.flush().await.map_err(|e| e.to_string())?;
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
