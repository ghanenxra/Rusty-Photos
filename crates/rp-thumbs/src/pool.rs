//! Bounded thumbnail decode worker pool with dynamic priority queueing.
//!
//! Visible items jump ahead of prefetch and background indexing items so scrolling stays snappy.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use rp_core::{
    classify_extension, DeviceTransport, MediaKind, RemoteId, ThumbPriority, ThumbState,
};
use rp_index::{parse_exif_header, IndexDb};
use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tracing::{debug, info};

use crate::cache::ThumbCache;
use crate::decode::{decode_and_resize_to_jpeg, resize_rgba_to_jpeg};
use crate::windows_codecs::{decode_with_wic, extract_video_poster};

/// Request queued for background thumbnail generation.
#[derive(Debug, Clone)]
pub struct ThumbJob {
    pub media_id: i64,
    pub hash: String,
    pub remote_id: String,
    pub filename: String,
    pub kind: MediaKind,
    pub size: u64,
    pub priority: ThumbPriority,
    pub max_video_probe_bytes: u64,
}

/// Result emitted back to the UI thread when a thumbnail finishes (disk hit or newly generated).
#[derive(Debug, Clone)]
pub struct ThumbResult {
    pub media_id: i64,
    pub hash: String,
    pub jpeg_bytes: Option<Vec<u8>>,
    pub state: ThumbState,
    pub from_cache: bool,
}

struct PrioritizedJob {
    priority: ThumbPriority,
    seq: u64,
    job: ThumbJob,
}

impl Eq for PrioritizedJob {}
impl PartialEq for PrioritizedJob {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.seq == other.seq
    }
}
impl Ord for PrioritizedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}
impl PartialOrd for PrioritizedJob {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

struct QueueState {
    heap: BinaryHeap<PrioritizedJob>,
    in_flight: HashSet<String>,
    generation: u64,
    shutdown: bool,
}

/// Bounded worker pool driving disk lookup, device thumbnail pull, EXIF extraction, and decoding.
pub struct ThumbPool {
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    transport: Arc<Mutex<Option<Arc<dyn DeviceTransport>>>>,
    seq: AtomicU64,
    generated_count: Arc<AtomicU64>,
    started_at: Instant,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    workers: Vec<JoinHandle<()>>,
}

impl std::fmt::Debug for ThumbPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThumbPool")
            .field("workers", &self.workers.len())
            .field(
                "generated",
                &self.generated_count.load(AtomicOrdering::Relaxed),
            )
            .finish()
    }
}

impl ThumbPool {
    /// Start a bounded pool (`worker_count` clamped to 1..=4).
    pub fn start(
        worker_count: usize,
        decode_edge_px: u32,
        cache: ThumbCache,
        db: IndexDb,
        rt: Handle,
        result_tx: mpsc::UnboundedSender<ThumbResult>,
    ) -> Self {
        let count = worker_count.clamp(1, 4);
        let queue = Arc::new((
            Mutex::new(QueueState {
                heap: BinaryHeap::new(),
                in_flight: HashSet::new(),
                generation: 1,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let transport: Arc<Mutex<Option<Arc<dyn DeviceTransport>>>> = Arc::new(Mutex::new(None));
        let generated_count = Arc::new(AtomicU64::new(0));
        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let started_at = Instant::now();

        let mut workers = Vec::with_capacity(count);
        for idx in 0..count {
            let q = Arc::clone(&queue);
            let tr = Arc::clone(&transport);
            let c = cache.clone();
            let d = db.clone();
            let h = rt.clone();
            let tx = result_tx.clone();
            let gen_cnt = Arc::clone(&generated_count);
            let paused_flag = Arc::clone(&paused);
            let stop_flag = Arc::clone(&stop);
            let handle = thread::Builder::new()
                .name(format!("rp-thumb-{idx}"))
                .spawn(move || {
                    worker_loop(
                        q,
                        tr,
                        c,
                        d,
                        h,
                        tx,
                        decode_edge_px,
                        gen_cnt,
                        paused_flag,
                        stop_flag,
                        started_at,
                    );
                })
                .expect("spawn thumb worker");
            workers.push(handle);
        }

        Self {
            queue,
            transport,
            seq: AtomicU64::new(0),
            generated_count,
            started_at,
            paused,
            stop,
            workers,
        }
    }

    /// Pause or resume background thumbnail work so USB MTP bandwidth stays dedicated to saves/backups.
    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, AtomicOrdering::Relaxed);
        if !paused {
            let (_, cvar) = &*self.queue;
            cvar.notify_all();
        }
    }

    /// Swap the active device transport (e.g., on phone connect or disconnect) and drop stale jobs.
    pub fn set_transport(&self, transport: Option<Arc<dyn DeviceTransport>>) {
        if let Ok(mut slot) = self.transport.lock() {
            *slot = transport;
        }
        let (lock, cvar) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            state.heap.clear();
            state.in_flight.clear();
            state.generation = state.generation.saturating_add(1);
            cvar.notify_all();
        }
    }

    /// Enqueue a thumbnail job if not already queued or actively decoding.
    pub fn enqueue(&self, job: ThumbJob) {
        let seq = self.seq.fetch_add(1, AtomicOrdering::Relaxed);
        let (lock, cvar) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            if state.in_flight.contains(&job.hash) {
                return;
            }
            if state.heap.len() > 2048 && job.priority == ThumbPriority::Background {
                return;
            }
            state.in_flight.insert(job.hash.clone());
            state.heap.push(PrioritizedJob {
                priority: job.priority,
                seq,
                job,
            });
            cvar.notify_one();
        }
    }

    /// Total thumbnails generated/loaded since startup.
    pub fn completed_count(&self) -> u64 {
        self.generated_count.load(AtomicOrdering::Relaxed)
    }

    /// Approximate thumbnail throughput in items per second.
    pub fn throughput(&self) -> f32 {
        let elapsed = self.started_at.elapsed().as_secs_f32().max(0.001);
        self.completed_count() as f32 / elapsed
    }
}

impl Drop for ThumbPool {
    fn drop(&mut self) {
        self.stop.store(true, AtomicOrdering::Relaxed);
        let (lock, cvar) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            state.shutdown = true;
            cvar.notify_all();
        }
        for handle in self.workers.drain(..) {
            let _ = handle.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    queue: Arc<(Mutex<QueueState>, Condvar)>,
    transport_slot: Arc<Mutex<Option<Arc<dyn DeviceTransport>>>>,
    cache: ThumbCache,
    db: IndexDb,
    rt: Handle,
    result_tx: mpsc::UnboundedSender<ThumbResult>,
    decode_edge_px: u32,
    generated_count: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    started_at: Instant,
) {
    loop {
        let (job, gen) = {
            let (lock, cvar) = &*queue;
            let Ok(mut state) = lock.lock() else {
                break;
            };
            while (state.heap.is_empty() || paused.load(AtomicOrdering::Relaxed))
                && !state.shutdown
                && !stop.load(AtomicOrdering::Relaxed)
            {
                let Ok(guard) = cvar.wait(state) else {
                    return;
                };
                state = guard;
            }
            if state.shutdown || stop.load(AtomicOrdering::Relaxed) {
                break;
            }
            let Some(item) = state.heap.pop() else {
                continue;
            };
            (item.job, state.generation)
        };

        let result = process_job(&job, &transport_slot, &cache, &db, &rt, decode_edge_px);

        let (lock, _) = &*queue;
        let current_gen = if let Ok(mut state) = lock.lock() {
            state.in_flight.remove(&job.hash);
            state.generation
        } else {
            gen
        };

        if current_gen == gen {
            let total = generated_count.fetch_add(1, AtomicOrdering::Relaxed) + 1;
            if total % 500 == 0 {
                let elapsed = started_at.elapsed().as_secs_f32().max(0.001);
                info!(
                    thumbs = total,
                    rate = format!("{:.1} thumbs/s", total as f32 / elapsed),
                    "Thumbnail pipeline progress"
                );
            }
            let _ = result_tx.send(result);
        }
    }
}

fn process_job(
    job: &ThumbJob,
    transport_slot: &Arc<Mutex<Option<Arc<dyn DeviceTransport>>>>,
    cache: &ThumbCache,
    db: &IndexDb,
    rt: &Handle,
    decode_edge_px: u32,
) -> ThumbResult {
    // 1. Instant disk LRU cache hit (works offline too).
    if let Ok(Some(cached)) = cache.get(&job.hash) {
        return ThumbResult {
            media_id: job.media_id,
            hash: job.hash.clone(),
            jpeg_bytes: Some(cached),
            state: ThumbState::Ready,
            from_cache: true,
        };
    }

    let transport = transport_slot.lock().ok().and_then(|g| g.clone());
    let Some(transport) = transport else {
        return ThumbResult {
            media_id: job.media_id,
            hash: job.hash.clone(),
            jpeg_bytes: None,
            state: ThumbState::Pending,
            from_cache: false,
        };
    };

    let rid = RemoteId(job.remote_id.clone());

    // 2. Prefer device-side embedded thumbnail (avoids full USB download).
    if let Ok(Some(raw_thumb)) = rt.block_on(transport.read_thumbnail(&rid)) {
        if let Ok((jpeg, w, h)) = decode_and_resize_to_jpeg(&raw_thumb, None, decode_edge_px, 82) {
            let _ = cache.put(&job.hash, &jpeg);
            let _ = db.set_thumb_state(job.media_id, ThumbState::Ready);
            let _ = db.update_media_metadata(job.media_id, None, Some(w), Some(h), None);
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: Some(jpeg),
                state: ThumbState::Ready,
                from_cache: false,
            };
        }
    }

    // 3. For photos, try a 128 KB EXIF header range read for DateTimeOriginal + IFD1 thumbnail.
    let fmt = classify_extension(&job.filename);
    let mut orientation = None;
    if job.kind == MediaKind::Photo {
        if let Ok(header) = rt.block_on(transport.read_range(&rid, 0..131_072)) {
            if !header.is_empty() {
                let exif = parse_exif_header(&header);
                orientation = exif.orientation;
                if exif.taken_at.is_some() || exif.width.is_some() || exif.height.is_some() {
                    let _ = db.update_media_metadata(
                        job.media_id,
                        exif.taken_at,
                        exif.width,
                        exif.height,
                        None,
                    );
                }
                if let Some(embedded) = exif.embedded_thumbnail {
                    if let Ok((jpeg, _, _)) =
                        decode_and_resize_to_jpeg(&embedded, orientation, decode_edge_px, 82)
                    {
                        let _ = cache.put(&job.hash, &jpeg);
                        let _ = db.set_thumb_state(job.media_id, ThumbState::Ready);
                        return ThumbResult {
                            media_id: job.media_id,
                            hash: job.hash.clone(),
                            jpeg_bytes: Some(jpeg),
                            state: ThumbState::Ready,
                            from_cache: false,
                        };
                    }
                }
            }
        }
    }

    // 4. Video fallback: bounded temp download + Windows Media Foundation poster frame.
    if job.kind == MediaKind::Video {
        if job.size > job.max_video_probe_bytes {
            let _ = db.set_thumb_state(job.media_id, ThumbState::SkippedTooLarge);
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::SkippedTooLarge,
                from_cache: false,
            };
        }
        return generate_video_thumb(job, &rid, &transport, cache, db, rt, decode_edge_px);
    }

    // 5. Full photo stream decode (image crate, or WIC for HEIC/HEIF).
    let raw_photo = match rt.block_on(read_stream_capped(&transport, &rid, 64 * 1024 * 1024)) {
        Ok(b) => b,
        Err(e) => {
            debug!("Failed to stream photo {}: {e}", job.filename);
            let _ = db.set_thumb_state(job.media_id, ThumbState::Failed);
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            };
        }
    };

    let encoded = if fmt.is_some_and(|f| f.requires_wic()) {
        decode_with_wic(&raw_photo).and_then(|frame| {
            resize_rgba_to_jpeg(frame.rgba, frame.width, frame.height, decode_edge_px, 82)
        })
    } else {
        decode_and_resize_to_jpeg(&raw_photo, orientation, decode_edge_px, 82).or_else(|_| {
            decode_with_wic(&raw_photo).and_then(|frame| {
                resize_rgba_to_jpeg(frame.rgba, frame.width, frame.height, decode_edge_px, 82)
            })
        })
    };

    match encoded {
        Ok((jpeg, w, h)) => {
            let _ = cache.put(&job.hash, &jpeg);
            let _ = db.set_thumb_state(job.media_id, ThumbState::Ready);
            let _ = db.update_media_metadata(job.media_id, None, Some(w), Some(h), None);
            ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: Some(jpeg),
                state: ThumbState::Ready,
                from_cache: false,
            }
        }
        Err(e) => {
            debug!("Decode failed for {}: {e}", job.filename);
            let _ = db.set_thumb_state(job.media_id, ThumbState::Failed);
            ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            }
        }
    }
}

fn generate_video_thumb(
    job: &ThumbJob,
    rid: &RemoteId,
    transport: &Arc<dyn DeviceTransport>,
    cache: &ThumbCache,
    db: &IndexDb,
    rt: &Handle,
    decode_edge_px: u32,
) -> ThumbResult {
    let ext = std::path::Path::new(&job.filename)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("mp4");
    let Ok(tmp) = tempfile::Builder::new()
        .prefix("rp-vid-")
        .suffix(&format!(".{ext}"))
        .tempfile()
    else {
        return ThumbResult {
            media_id: job.media_id,
            hash: job.hash.clone(),
            jpeg_bytes: None,
            state: ThumbState::Failed,
            from_cache: false,
        };
    };

    let bytes = match rt.block_on(read_stream_capped(
        transport,
        rid,
        job.max_video_probe_bytes,
    )) {
        Ok(b) => b,
        Err(_) => {
            let _ = db.set_thumb_state(job.media_id, ThumbState::Failed);
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            };
        }
    };
    if std::fs::write(tmp.path(), &bytes).is_err() {
        return ThumbResult {
            media_id: job.media_id,
            hash: job.hash.clone(),
            jpeg_bytes: None,
            state: ThumbState::Failed,
            from_cache: false,
        };
    }

    match extract_video_poster(tmp.path()).and_then(|f| {
        let dur = f.duration_ms;
        resize_rgba_to_jpeg(f.rgba, f.width, f.height, decode_edge_px, 82)
            .map(|(jpeg, w, h)| (jpeg, w, h, dur))
    }) {
        Ok((jpeg, w, h, dur)) => {
            let _ = cache.put(&job.hash, &jpeg);
            let _ = db.set_thumb_state(job.media_id, ThumbState::Ready);
            let _ = db.update_media_metadata(job.media_id, None, Some(w), Some(h), dur);
            ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: Some(jpeg),
                state: ThumbState::Ready,
                from_cache: false,
            }
        }
        Err(e) => {
            debug!(
                "Video poster extraction unavailable for {}: {e}",
                job.filename
            );
            let _ = db.set_thumb_state(job.media_id, ThumbState::Failed);
            ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            }
        }
    }
}

async fn read_stream_capped(
    transport: &Arc<dyn DeviceTransport>,
    rid: &RemoteId,
    max_bytes: u64,
) -> Result<Vec<u8>, rp_core::TransportError> {
    let mut reader = transport.open_stream(rid).await?;
    let mut out = Vec::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        if (out.len() as u64 + n as u64) > max_bytes {
            return Err(rp_core::TransportError::Unsupported(
                "file exceeds probe size cap".to_string(),
            ));
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}
