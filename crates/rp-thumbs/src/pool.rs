//! Bounded thumbnail decode worker pool with dynamic priority queueing.
//!
//! Visible items jump ahead of prefetch and background indexing items so scrolling stays snappy.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rp_core::{
    classify_extension, DeviceTransport, MediaKind, RemoteId, ThumbPriority, ThumbState,
};
use rp_index::{parse_exif_header, IndexDb};
use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::cache::ThumbCache;
use crate::decode::{decode_and_resize_to_jpeg, resize_rgba_to_jpeg};
use crate::windows_codecs::{decode_with_wic, extract_video_poster};

const MAX_ATTEMPTS: u8 = 3;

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
    /// Distance in rows/tiles from the center of the visible viewport (0 = closest).
    pub distance: u32,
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
    distance: u32,
    seq: u64,
    job: ThumbJob,
}

impl Eq for PrioritizedJob {}
impl PartialEq for PrioritizedJob {
    fn eq(&self, other: &Self) -> bool {
        self.priority == other.priority && self.distance == other.distance && self.seq == other.seq
    }
}
impl Ord for PrioritizedJob {
    fn cmp(&self, other: &Self) -> Ordering {
        self.priority
            .cmp(&other.priority)
            .then_with(|| other.distance.cmp(&self.distance))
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
    queued: HashMap<String, (ThumbPriority, u32, u64)>,
    running: HashSet<String>,
    attempts: HashMap<String, u8>,
    retries: Vec<(Instant, ThumbJob)>,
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
                queued: HashMap::new(),
                running: HashSet::new(),
                attempts: HashMap::new(),
                retries: Vec::new(),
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
            state.queued.clear();
            state.running.clear();
            state.attempts.clear();
            state.retries.clear();
            state.generation = state.generation.saturating_add(1);
            cvar.notify_all();
        }
    }

    /// Cancel queued jobs for rows that scrolled away so visible tiles are never starved.
    pub fn set_active_window(&self, keep_hashes: &HashSet<String>) {
        let (lock, _) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            state.heap.retain(|item| {
                item.priority == ThumbPriority::Viewer || keep_hashes.contains(&item.job.hash)
            });
            state.queued.retain(|h, (prio, _, _)| {
                *prio == ThumbPriority::Viewer || keep_hashes.contains(h)
            });
            state.retries.retain(|(_, j)| {
                j.priority == ThumbPriority::Viewer || keep_hashes.contains(&j.hash)
            });
        }
    }

    /// Clear retry history for a single hash (right-click Retry) or all hashes (Clear cache).
    pub fn reset_retries(&self, hash: Option<&str>) {
        let (lock, cvar) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            if let Some(h) = hash {
                state.attempts.remove(h);
                state.retries.retain(|(_, j)| j.hash != h);
            } else {
                state.attempts.clear();
                state.retries.clear();
            }
            cvar.notify_all();
        }
    }

    /// Enqueue a thumbnail job (or upgrade its priority/distance if already queued farther away).
    pub fn enqueue(&self, job: ThumbJob) {
        let seq = self.seq.fetch_add(1, AtomicOrdering::Relaxed);
        let (lock, cvar) = &*self.queue;
        if let Ok(mut state) = lock.lock() {
            if state.running.contains(&job.hash) {
                return;
            }
            if state.retries.iter().any(|(_, j)| j.hash == job.hash) {
                return;
            }
            if let Some(&(prev_prio, prev_dist, _)) = state.queued.get(&job.hash) {
                let is_better = job.priority > prev_prio
                    || (job.priority == prev_prio && job.distance < prev_dist);
                if !is_better {
                    return;
                }
            }
            if state.heap.len() > 2048 && job.priority == ThumbPriority::Background {
                return;
            }
            state
                .queued
                .insert(job.hash.clone(), (job.priority, job.distance, seq));
            state.heap.push(PrioritizedJob {
                priority: job.priority,
                distance: job.distance,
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

fn retry_backoff(attempt: u8) -> Duration {
    match attempt {
        1 => Duration::from_millis(400),
        2 => Duration::from_millis(1200),
        _ => Duration::from_millis(2500),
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
            'pop: loop {
                if state.shutdown || stop.load(AtomicOrdering::Relaxed) {
                    return;
                }
                if paused.load(AtomicOrdering::Relaxed) {
                    let Ok(guard) = cvar.wait(state) else {
                        return;
                    };
                    state = guard;
                    continue;
                }

                // Promote any due retry jobs back onto the priority heap.
                let now = Instant::now();
                let mut ready = Vec::new();
                state.retries.retain(|(due, j)| {
                    if *due <= now {
                        ready.push(j.clone());
                        false
                    } else {
                        true
                    }
                });
                for (offset, rj) in ready.into_iter().enumerate() {
                    let rseq = offset as u64;
                    state
                        .queued
                        .insert(rj.hash.clone(), (rj.priority, rj.distance, rseq));
                    state.heap.push(PrioritizedJob {
                        priority: rj.priority,
                        distance: rj.distance,
                        seq: rseq,
                        job: rj,
                    });
                }

                // Pop next non-stale entry matching state.queued.
                while let Some(item) = state.heap.pop() {
                    let is_current = state.queued.get(&item.job.hash).is_some_and(|&(p, d, s)| {
                        p == item.priority && d == item.distance && s == item.seq
                    });
                    if is_current {
                        state.queued.remove(&item.job.hash);
                        state.running.insert(item.job.hash.clone());
                        break 'pop (item.job, state.generation);
                    }
                }

                // No ready job: wait until notified or next retry deadline.
                if let Some(next_due) = state.retries.iter().map(|(d, _)| *d).min() {
                    let wait_for = next_due.saturating_duration_since(Instant::now());
                    let Ok((guard, _)) = cvar.wait_timeout(state, wait_for) else {
                        return;
                    };
                    state = guard;
                } else {
                    let Ok(guard) = cvar.wait(state) else {
                        return;
                    };
                    state = guard;
                }
            }
        };

        let result = process_job(&job, &transport_slot, &cache, &db, &rt, decode_edge_px);

        let (lock, cvar) = &*queue;
        let (same_gen, final_result) = if let Ok(mut state) = lock.lock() {
            state.running.remove(&job.hash);
            if state.generation != gen {
                (false, result)
            } else if result.state == ThumbState::Ready
                || result.state == ThumbState::SkippedTooLarge
            {
                state.attempts.remove(&job.hash);
                (true, result)
            } else if result.state == ThumbState::Failed {
                let tries = state.attempts.entry(job.hash.clone()).or_insert(0);
                *tries = tries.saturating_add(1);
                let attempt = *tries;
                if attempt < MAX_ATTEMPTS {
                    let delay = retry_backoff(attempt);
                    warn!(
                        file = %job.filename,
                        remote_id = %job.remote_id,
                        attempt,
                        max_attempts = MAX_ATTEMPTS,
                        delay_ms = delay.as_millis() as u64,
                        "Thumbnail generation failed; scheduling retry"
                    );
                    state.retries.push((Instant::now() + delay, job.clone()));
                    cvar.notify_one();
                    (
                        true,
                        ThumbResult {
                            state: ThumbState::Pending,
                            ..result
                        },
                    )
                } else {
                    warn!(
                        file = %job.filename,
                        remote_id = %job.remote_id,
                        attempts = attempt,
                        "Thumbnail generation permanently failed after retries"
                    );
                    let _ = db.set_thumb_state(job.media_id, ThumbState::Failed);
                    (true, result)
                }
            } else {
                (true, result)
            }
        } else {
            (false, result)
        };

        if same_gen {
            if final_result.state == ThumbState::Ready {
                let total = generated_count.fetch_add(1, AtomicOrdering::Relaxed) + 1;
                if total % 500 == 0 {
                    let elapsed = started_at.elapsed().as_secs_f32().max(0.001);
                    info!(
                        thumbs = total,
                        rate = format!("{:.1} thumbs/s", total as f32 / elapsed),
                        "Thumbnail pipeline progress"
                    );
                }
            }
            let _ = result_tx.send(final_result);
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
    match rt.block_on(transport.read_thumbnail(&rid)) {
        Ok(Some(raw_thumb)) => {
            match decode_and_resize_to_jpeg(&raw_thumb, None, decode_edge_px, 82) {
                Ok((jpeg, w, h)) => {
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
                Err(e) => {
                    debug!(
                        file = %job.filename,
                        "Device embedded thumbnail decode failed; falling back: {e}"
                    );
                }
            }
        }
        Ok(None) => {}
        Err(e) => {
            warn!(
                file = %job.filename,
                remote_id = %job.remote_id,
                "Device embedded thumbnail read failed; falling back: {e}"
            );
        }
    }

    // 3. For photos, try a 128 KB EXIF header range read for DateTimeOriginal + IFD1 thumbnail.
    let fmt = classify_extension(&job.filename);
    let mut orientation = None;
    if job.kind == MediaKind::Photo {
        match rt.block_on(transport.read_range(&rid, 0..131_072)) {
            Ok(header) if !header.is_empty() => {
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
                    match decode_and_resize_to_jpeg(&embedded, orientation, decode_edge_px, 82) {
                        Ok((jpeg, _, _)) => {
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
                        Err(e) => {
                            debug!(
                                file = %job.filename,
                                "EXIF embedded thumbnail decode failed; falling back: {e}"
                            );
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(e) => {
                warn!(
                    file = %job.filename,
                    remote_id = %job.remote_id,
                    "Partial EXIF range read failed; falling back: {e}"
                );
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
            warn!(
                file = %job.filename,
                remote_id = %job.remote_id,
                "Failed to stream full photo for thumbnail: {e}"
            );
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
            warn!(
                file = %job.filename,
                remote_id = %job.remote_id,
                "Photo decode failed for thumbnail: {e}"
            );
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
    let tmp = match tempfile::Builder::new()
        .prefix("rp-vid-")
        .suffix(&format!(".{ext}"))
        .tempfile()
    {
        Ok(t) => t,
        Err(e) => {
            warn!(file = %job.filename, "Could not create temp video file: {e}");
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            };
        }
    };

    let bytes = match rt.block_on(read_stream_capped(
        transport,
        rid,
        job.max_video_probe_bytes,
    )) {
        Ok(b) => b,
        Err(e) => {
            warn!(
                file = %job.filename,
                remote_id = %job.remote_id,
                "Failed to stream video for poster frame: {e}"
            );
            return ThumbResult {
                media_id: job.media_id,
                hash: job.hash.clone(),
                jpeg_bytes: None,
                state: ThumbState::Failed,
                from_cache: false,
            };
        }
    };
    if let Err(e) = std::fs::write(tmp.path(), &bytes) {
        warn!(file = %job.filename, "Failed to write temp video file: {e}");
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
            warn!(
                file = %job.filename,
                remote_id = %job.remote_id,
                "Video poster extraction failed: {e}"
            );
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct FlakyTransport {
        fail_times: usize,
        calls: AtomicUsize,
        png: Vec<u8>,
    }

    #[async_trait::async_trait]
    impl DeviceTransport for FlakyTransport {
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
            let n = self.calls.fetch_add(1, AtomicOrdering::Relaxed);
            if n < self.fail_times {
                Err(rp_core::TransportError::Io("transient busy".into()))
            } else {
                Ok(Some(self.png.clone()))
            }
        }
        async fn read_range(
            &self,
            _id: &RemoteId,
            _range: std::ops::Range<u64>,
        ) -> Result<bytes::Bytes, rp_core::TransportError> {
            Err(rp_core::TransportError::Io("transient busy".into()))
        }
        async fn open_stream(
            &self,
            _id: &RemoteId,
        ) -> Result<Box<dyn tokio::io::AsyncRead + Send + Unpin>, rp_core::TransportError> {
            Err(rp_core::TransportError::Io("transient busy".into()))
        }
        fn events(&self) -> futures_core::stream::BoxStream<'static, rp_core::DeviceEvent> {
            Box::pin(futures_util::stream::empty())
        }
    }

    #[tokio::test]
    async fn retries_transient_failure_and_recovers() {
        let dir = tempfile::tempdir().expect("tmp");
        let cache = ThumbCache::open(dir.path(), 1024 * 1024).expect("cache");
        let db = IndexDb::open_in_memory().expect("db");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let pool = ThumbPool::start(1, 128, cache, db, Handle::current(), tx);
        let tr: Arc<dyn DeviceTransport> = Arc::new(FlakyTransport {
            fail_times: 2,
            calls: AtomicUsize::new(0),
            png: crate::decode::encode_solid_png_for_test(64, 64, [20, 120, 80]),
        });
        pool.set_transport(Some(tr));
        pool.enqueue(ThumbJob {
            media_id: 1,
            hash: "flaky-1".into(),
            remote_id: "r1".into(),
            filename: "a.png".into(),
            kind: MediaKind::Photo,
            size: 100,
            priority: ThumbPriority::Visible,
            distance: 0,
            max_video_probe_bytes: 10_000,
        });

        let mut got_ready = false;
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            if let Ok(Some(res)) = tokio::time::timeout(Duration::from_millis(500), rx.recv()).await
            {
                if res.state == ThumbState::Ready {
                    got_ready = true;
                    break;
                }
            }
        }
        assert!(got_ready, "expected retry to recover on 3rd attempt");
    }

    #[tokio::test]
    async fn prunes_scrolled_away_queued_jobs() {
        let dir = tempfile::tempdir().expect("tmp");
        let cache = ThumbCache::open(dir.path(), 1024 * 1024).expect("cache");
        let db = IndexDb::open_in_memory().expect("db");
        let (tx, _rx) = mpsc::unbounded_channel();
        let pool = ThumbPool::start(1, 128, cache, db, Handle::current(), tx);
        pool.set_paused(true);
        for i in 0..5 {
            pool.enqueue(ThumbJob {
                media_id: i,
                hash: format!("h-{i}"),
                remote_id: format!("r-{i}"),
                filename: format!("{i}.png"),
                kind: MediaKind::Photo,
                size: 100,
                priority: ThumbPriority::Visible,
                distance: i as u32,
                max_video_probe_bytes: 10_000,
            });
        }
        let mut keep = HashSet::new();
        keep.insert("h-4".to_string());
        pool.set_active_window(&keep);
        let (lock, _) = &*pool.queue;
        let q = lock.lock().expect("lock");
        assert_eq!(q.queued.len(), 1);
        assert!(q.queued.contains_key("h-4"));
    }
}
