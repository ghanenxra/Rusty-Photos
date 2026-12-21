//! Background media indexer with batched WAL writes and unplug-safe incremental diffing.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use rp_core::format::{derive_album, stable_item_key};
use rp_core::{DeviceInfo, DeviceTransport, IndexProgress, RemoteEntry, ThumbState};
use tokio::sync::mpsc;
use tracing::{info, warn};

use crate::db::{ExistingRow, IndexDb, IndexError, MediaUpsert};

/// Tuning parameters for a scan pass.
#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub batch_size: usize,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self { batch_size: 500 }
    }
}

/// Pure incremental diff result comparing remote entries against cached SQLite fingerprints.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ScanDiff {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub removed_ids: Vec<i64>,
}

/// Compute an incremental diff by `(path, size, modified_at, remote_id)` without mutating storage.
pub fn compute_diff(existing: &HashMap<String, ExistingRow>, remote: &[RemoteEntry]) -> ScanDiff {
    let mut seen = HashSet::with_capacity(remote.len());
    let mut diff = ScanDiff::default();

    for entry in remote {
        seen.insert(entry.path.as_str());
        match existing.get(&entry.path) {
            None => diff.added += 1,
            Some(prev)
                if prev.size == entry.size
                    && prev.modified_at == entry.modified_at
                    && prev.remote_id == entry.remote_id.0 =>
            {
                diff.unchanged += 1;
            }
            Some(_) => diff.updated += 1,
        }
    }

    for (path, prev) in existing {
        if !seen.contains(path.as_str()) {
            diff.removed_ids.push(prev.id);
        }
    }
    diff
}

/// Stream media from `transport`, incrementally upsert changed batches into `db`, and emit progress.
///
/// Safety: if cancelled or disconnected before reaching the end of the remote stream, already
/// committed batches remain intact in WAL mode and **no** existing rows are deleted.
pub async fn run_index_scan(
    transport: Arc<dyn DeviceTransport>,
    info: &DeviceInfo,
    db: IndexDb,
    opts: ScanOptions,
    cancel: Arc<AtomicBool>,
    progress_tx: mpsc::UnboundedSender<IndexProgress>,
) -> Result<IndexProgress, IndexError> {
    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    db.upsert_device(info, now_ts)?;

    let existing = db.load_existing_fingerprints(&info.id.0)?;
    let mut seen_paths = HashSet::with_capacity(existing.len());
    let mut pending_batch = Vec::with_capacity(opts.batch_size.max(1));

    let started = Instant::now();
    let mut progress = IndexProgress {
        device_id: info.id.0.clone(),
        ..IndexProgress::default()
    };
    let mut stream_failed = false;

    let mut stream = transport.list_media();
    if cancel.load(Ordering::Relaxed) {
        progress.aborted = true;
    } else {
        while let Some(item_res) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                progress.aborted = true;
                break;
            }
            let entry = match item_res {
                Ok(e) => e,
                Err(e) => {
                    warn!("Index stream stopped early for {}: {e}", info.name);
                    stream_failed = true;
                    progress.aborted = true;
                    break;
                }
            };

            progress.found += 1;
            seen_paths.insert(entry.path.clone());

            let unchanged = existing.get(&entry.path).is_some_and(|prev| {
                prev.size == entry.size
                    && prev.modified_at == entry.modified_at
                    && prev.remote_id == entry.remote_id.0
            });
            if unchanged {
                continue;
            }

            if existing.contains_key(&entry.path) {
                progress.updated += 1;
            } else {
                progress.added += 1;
            }

            let (album_name, album_path) = derive_album(&entry.path);
            let hash = stable_item_key(&info.id.0, &entry.path, entry.size, entry.modified_at);
            pending_batch.push(MediaUpsert {
                remote_id: entry.remote_id.0,
                path: entry.path,
                filename: entry.filename,
                kind: entry.kind,
                size: entry.size,
                taken_at: entry.taken_at,
                modified_at: entry.modified_at,
                width: entry.width,
                height: entry.height,
                duration_ms: entry.duration_ms,
                album_name,
                album_path,
                hash,
                thumb_state: ThumbState::Pending,
                is_favorite: entry.is_favorite,
            });

            if pending_batch.len() >= opts.batch_size.max(1) {
                db.upsert_media_batch(&info.id.0, &pending_batch)?;
                pending_batch.clear();
                progress.albums = db.refresh_albums(&info.id.0)?;
                let elapsed = started.elapsed().as_secs_f32().max(0.001);
                progress.items_per_sec = progress.found as f32 / elapsed;
                let _ = progress_tx.send(progress.clone());
            }
        }
    }
    if cancel.load(Ordering::Relaxed) {
        progress.aborted = true;
    }

    if !pending_batch.is_empty() {
        db.upsert_media_batch(&info.id.0, &pending_batch)?;
        pending_batch.clear();
    }

    // Only remove vanished items after a complete, uninterrupted enumeration.
    if !progress.aborted && !stream_failed {
        let removed_ids: Vec<i64> = existing
            .iter()
            .filter(|(path, _)| !seen_paths.contains(path.as_str()))
            .map(|(_, row)| row.id)
            .collect();
        if !removed_ids.is_empty() {
            progress.removed = removed_ids.len() as u64;
            db.delete_media_ids(&removed_ids)?;
        }
    }

    progress.albums = db.refresh_albums(&info.id.0)?;
    if let Ok(albums) = db.list_albums(&info.id.0) {
        let summary: Vec<String> = albums
            .iter()
            .map(|a| format!("{}={}", a.name, a.item_count))
            .collect();
        info!(
            device = %info.name,
            total_found = progress.found,
            album_count = albums.len(),
            folders = %summary.join(", "),
            "Indexed folder breakdown"
        );
    }
    let elapsed = started.elapsed().as_secs_f32().max(0.001);
    progress.items_per_sec = progress.found as f32 / elapsed;
    progress.done = !progress.aborted;
    let _ = progress_tx.send(progress.clone());

    info!(
        device = %info.name,
        found = progress.found,
        added = progress.added,
        updated = progress.updated,
        removed = progress.removed,
        aborted = progress.aborted,
        rate = format!("{:.0} items/s", progress.items_per_sec),
        "Index scan finished"
    );
    Ok(progress)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rp_core::{MediaFilter, MediaKind, RemoteId, SortOrder};
    use rp_transport::MockTransport;

    fn sample_entry(path: &str, size: u64, modified_at: i64) -> RemoteEntry {
        let filename = path.rsplit('/').next().unwrap_or(path).to_string();
        RemoteEntry {
            remote_id: RemoteId(path.to_string()),
            path: path.to_string(),
            filename,
            mime_type: Some("image/jpeg".to_string()),
            kind: MediaKind::Photo,
            size,
            modified_at,
            taken_at: Some(modified_at),
            width: Some(1920),
            height: Some(1080),
            duration_ms: None,
            is_favorite: false,
        }
    }

    #[test]
    fn incremental_diff_detects_add_update_unchanged_and_remove() {
        let mut existing = HashMap::new();
        existing.insert(
            "DCIM/a.jpg".into(),
            ExistingRow {
                id: 1,
                remote_id: "DCIM/a.jpg".into(),
                size: 100,
                modified_at: 10,
            },
        );
        existing.insert(
            "DCIM/b.jpg".into(),
            ExistingRow {
                id: 2,
                remote_id: "DCIM/b.jpg".into(),
                size: 200,
                modified_at: 20,
            },
        );
        existing.insert(
            "DCIM/c.jpg".into(),
            ExistingRow {
                id: 3,
                remote_id: "DCIM/c.jpg".into(),
                size: 300,
                modified_at: 30,
            },
        );

        let remote = vec![
            sample_entry("DCIM/a.jpg", 100, 10), // unchanged
            sample_entry("DCIM/b.jpg", 250, 25), // updated
            sample_entry("DCIM/d.jpg", 400, 40), // added
        ];
        let diff = compute_diff(&existing, &remote);
        assert_eq!(diff.added, 1);
        assert_eq!(diff.updated, 1);
        assert_eq!(diff.unchanged, 1);
        assert_eq!(diff.removed_ids, vec![3]);
    }

    #[tokio::test]
    async fn full_scan_rescan_and_queries_work() {
        let db = IndexDb::open_in_memory().expect("open mem db");
        let transport: Arc<dyn DeviceTransport> = Arc::new(MockTransport::from_entries(
            "dev-test",
            vec![
                sample_entry("DCIM/Camera/one.jpg", 1000, 1_700_000_001),
                sample_entry("Pictures/Screenshots/two.jpg", 2000, 1_700_000_002),
            ],
        ));
        let info = transport.connect().await.expect("connect");
        let (tx, _rx) = mpsc::unbounded_channel();
        let p1 = run_index_scan(
            Arc::clone(&transport),
            &info,
            db.clone(),
            ScanOptions { batch_size: 1 },
            Arc::new(AtomicBool::new(false)),
            tx.clone(),
        )
        .await
        .expect("first scan");
        assert_eq!(p1.added, 2);
        assert_eq!(p1.albums, 2);

        // Rescan with identical files should add/update/remove nothing.
        let p2 = run_index_scan(
            transport,
            &info,
            db.clone(),
            ScanOptions::default(),
            Arc::new(AtomicBool::new(false)),
            tx.clone(),
        )
        .await
        .expect("second scan");
        assert_eq!(p2.added, 0);
        assert_eq!(p2.updated, 0);
        assert_eq!(p2.removed, 0);

        // Reconnect with one deleted and one added item.
        let t3: Arc<dyn DeviceTransport> = Arc::new(MockTransport::from_entries(
            "dev-test",
            vec![
                sample_entry("DCIM/Camera/one.jpg", 1000, 1_700_000_001),
                sample_entry("Download/three.jpg", 3000, 1_700_000_003),
            ],
        ));
        let p3 = run_index_scan(
            t3,
            &info,
            db.clone(),
            ScanOptions::default(),
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await
        .expect("third scan");
        assert_eq!(p3.added, 1);
        assert_eq!(p3.removed, 1);
        assert_eq!(db.count_media("dev-test").expect("count"), 2);

        let all = db
            .query_summaries("dev-test", &MediaFilter::default(), SortOrder::NewestFirst)
            .expect("query");
        assert_eq!(all[0].filename.as_ref(), "three.jpg");
        assert_eq!(all[1].filename.as_ref(), "one.jpg");
    }

    #[tokio::test]
    async fn aborted_scan_never_deletes_cached_items() {
        let db = IndexDb::open_in_memory().expect("open mem db");
        let transport: Arc<dyn DeviceTransport> = Arc::new(MockTransport::synthetic(20));
        let info = transport.connect().await.expect("connect");
        let (tx, _rx) = mpsc::unbounded_channel();

        run_index_scan(
            transport,
            &info,
            db.clone(),
            ScanOptions::default(),
            Arc::new(AtomicBool::new(false)),
            tx.clone(),
        )
        .await
        .expect("initial scan");
        assert_eq!(db.count_media(&info.id.0).expect("count"), 20);

        let empty_transport: Arc<dyn DeviceTransport> =
            Arc::new(MockTransport::from_entries(info.id.0.clone(), Vec::new()));
        let cancelled = Arc::new(AtomicBool::new(true));
        let aborted = run_index_scan(
            empty_transport,
            &info,
            db.clone(),
            ScanOptions::default(),
            cancelled,
            tx,
        )
        .await
        .expect("aborted scan");
        assert!(aborted.aborted);
        assert_eq!(db.count_media(&info.id.0).expect("preserved"), 20);
    }

    #[tokio::test]
    async fn recycle_bin_and_excluded_albums_work() {
        let db = IndexDb::open_in_memory().expect("open mem db");
        let transport: Arc<dyn DeviceTransport> = Arc::new(MockTransport::from_entries(
            "dev-bin",
            vec![
                sample_entry("Internal storage/DCIM/Camera/cam.jpg", 100, 1_700_000_010),
                sample_entry(
                    "Internal storage/Pictures/Telegram Images/tg.jpg",
                    200,
                    1_700_000_020,
                ),
            ],
        ));
        let info = transport.connect().await.expect("connect");
        let (tx, _rx) = mpsc::unbounded_channel();
        run_index_scan(
            transport,
            &info,
            db.clone(),
            ScanOptions::default(),
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await
        .expect("scan");

        // Excluding Telegram from All Photos hides it there while keeping it in Albums.
        let filtered = db
            .query_summaries(
                "dev-bin",
                &MediaFilter {
                    excluded_album_paths: vec![
                        "Internal storage/Pictures/Telegram Images".to_string()
                    ],
                    ..MediaFilter::default()
                },
                SortOrder::NewestFirst,
            )
            .expect("filtered");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].filename.as_ref(), "cam.jpg");
        assert_eq!(db.list_albums("dev-bin").expect("albums").len(), 2);

        // Soft delete moves to Recycle Bin; restore (Ctrl+Z undo) brings it back.
        let cam_id = filtered[0].id;
        assert_eq!(
            db.move_to_recycle_bin(&[cam_id], 1_700_000_100)
                .expect("bin"),
            1
        );
        assert_eq!(db.count_recycle_bin("dev-bin").expect("bin count"), 1);
        let in_bin = db
            .query_summaries(
                "dev-bin",
                &MediaFilter {
                    only_deleted: true,
                    ..MediaFilter::default()
                },
                SortOrder::NewestFirst,
            )
            .expect("in bin");
        assert_eq!(in_bin.len(), 1);
        assert_eq!(in_bin[0].id, cam_id);

        assert_eq!(db.restore_from_recycle_bin(&[cam_id]).expect("restore"), 1);
        assert_eq!(db.count_recycle_bin("dev-bin").expect("empty bin"), 0);
        let active = db
            .query_summaries("dev-bin", &MediaFilter::default(), SortOrder::NewestFirst)
            .expect("active");
        assert_eq!(active.len(), 2);
    }

    #[tokio::test]
    async fn indexed_folder_counts_match_device_listing() {
        let db = IndexDb::open_in_memory().expect("open mem db");
        let entries = vec![
            sample_entry("DCIM/Camera/a.jpg", 100, 1_700_000_001),
            sample_entry("DCIM/Camera/b.jpg", 100, 1_700_000_002),
            sample_entry("DCIM/Camera/c.jpg", 100, 1_700_000_003),
            sample_entry("Pictures/Screenshots/s1.png", 100, 1_700_000_004),
            sample_entry("Pictures/WhatsApp Images/w1.jpg", 100, 1_700_000_005),
            sample_entry("Pictures/WhatsApp Images/w2.jpg", 100, 1_700_000_006),
        ];
        let expected_total = entries.len() as u64;
        let transport: Arc<dyn DeviceTransport> =
            Arc::new(MockTransport::from_entries("dev-counts", entries));
        let info = transport.connect().await.expect("connect");
        let (tx, _rx) = mpsc::unbounded_channel();
        let prog = run_index_scan(
            transport,
            &info,
            db.clone(),
            ScanOptions::default(),
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await
        .expect("scan");

        assert_eq!(prog.found, expected_total);
        assert_eq!(db.count_media("dev-counts").expect("count"), expected_total);
        let albums = db.list_albums("dev-counts").expect("albums");
        let map: HashMap<String, u64> =
            albums.into_iter().map(|a| (a.name, a.item_count)).collect();
        assert_eq!(map.get("Camera").copied(), Some(3));
        assert_eq!(map.get("WhatsApp Images").copied(), Some(2));
        assert_eq!(map.get("Screenshots").copied(), Some(1));
        assert_eq!(map.values().sum::<u64>(), expected_total);
    }
}
