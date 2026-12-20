# RustyPhotos Architecture

## 1. Design Goals

RustyPhotos is structured around three hard invariants:
1. **Transport isolation:** `rp-index`, `rp-thumbs`, and `rp-app` depend exclusively on `rp_core::DeviceTransport`. Zero USB, COM, WPD, or ADB types leak outside `rp-transport`.
2. **Strict read-only access:** No write, delete, move, rename, or object-creation API is permitted in `rp-transport`. This is enforced by a static guard test (`crates/rp-transport/tests/read_only_guard.rs`) that fails if forbidden WPD/COM/ADB tokens appear in transport source files.
3. **Small footprint, responsive UI:** Pure native Rust GUI (`eframe`/`egui` with `glow`), zero bundled browser/webview, zero bundled video codecs, WAL SQLite cache, bounded worker pool, and disk-backed LRU thumbnail cache with a capped GPU texture set.

## 2. Crate Choices & Justification

| Concern | Choice | Why |
| --- | --- | --- |
| GUI | `eframe` + `egui` (`glow` backend, minimal features) | Pure Rust, MIT/Apache-2.0, tiny binary vs `wgpu` or webviews, immediate-mode makes 100,000-item variable-height date-grouped virtualization and drag-marquee selection straightforward with minimal retained RAM. |
| Async / IO | `tokio` (`rt-multi-thread`, `sync`, `time`, `io-util`, `macros`) + `async-trait` + `futures-core` + `bytes` | Standard async IO seam matching `DeviceTransport`; minimal feature flags avoid pulling unused runtime components. |
| Decoding Pool | `std::thread` bounded pool + `parking_lot` / `std::sync` priority queue (`BinaryHeap`) | Supports dynamic viewport re-prioritization (unlike fire-and-forget `rayon` tasks) so scrolling immediately jumps new visible items ahead of background indexing. |
| Image Decode / Resize | `image` (`jpeg`, `png`, `webp`, `gif` only), `fast_image_resize`, `kamadak-exif` | Minimal codec surface; SIMD downscaling; zero-copy-style EXIF parsing for `DateTimeOriginal`, orientation, and embedded `IFD1` thumbnails. |
| HEIC / Video Posters | Windows Imaging Component (`WIC`) + Media Foundation (`IMFSourceReader`) via `windows` crate | Reuses OS codecs and hardware decoding with zero bundled C libraries or licensing baggage. Gracefully falls back to placeholder when Windows HEIF extension is absent. |
| Storage | `rusqlite` (`bundled`, WAL mode) | Single portable `.exe` without shipping `sqlite3.dll`. WAL + batched transactions prevent cache corruption on sudden USB unplug. |
| Windows USB / WPD | `windows` crate (`PortableDevices`, `DeviceAndDriverInstallation`, `Com`, `Variant`, `PropertiesSystem`) | Direct read-only COM access to Android MTP and iPhone DCIM plus `CM_Register_Notification` live plug/unplug events with no hidden window loop. |
| File Picker / Temp / Time | `rfd` (native `IFileOpenDialog`), `filetime` (preserve mtime on export) | Tiny footprint, native Windows experience. |
| Logging & Errors | `tracing`, `tracing-subscriber`, `tracing-appender` (rolling daily file); `thiserror` (libs), `anyhow` (app) | Structured throughput logging (items/s, thumbs/s, frame time, RAM) without runtime bloat. |
| Settings | `serde` + `serde_json` | Human-readable config stored in `%LOCALAPPDATA%\RustyPhotos\settings.json`. |

## 3. Workspace Layout

```
crates/
  rp-core/       Domain types, errors, MediaFormat rules, Filter/Sort types,
                 DeviceTransport trait, localization string table (i18n-ready).
  rp-transport/  Read-only transports:
                   mtp_wpd.rs   Windows WPD/MTP (Android + iPhone DCIM)
                   adb.rs       Optional read-only ADB CLI backend
                   ios_afc.rs   iPhone classification/wrapper + AFC roadmap notes
                   monitor.rs   Live USB connect/disconnect (CM_Register_Notification)
                   mock.rs      Synthetic transport + 100,000-item stress generator
                   network.rs   Compiling stub returning NotImplemented
  rp-index/      SQLite WAL database, schema migrations, batched indexer,
                 incremental diff, EXIF date helper, gallery query APIs.
  rp-thumbs/     Priority decode pool, WPD/EXIF/WIC/MF thumbnail pipeline,
                 disk LRU cache with atomic writes and byte-budget eviction.
  rp-app/        eframe/egui shell, design-token themes (dark/light/system),
                 custom painter icons, virtualized date-grouped grid, viewer,
                 multi-select export manager, settings, offline cached mode.
```

## 4. Transport Seam (`DeviceTransport`)

```rust
#[async_trait]
pub trait DeviceTransport: Send + Sync {
    async fn connect(&self) -> Result<DeviceInfo, TransportError>;
    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>>;
    async fn read_thumbnail(&self, id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError>;
    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError>;
    async fn open_stream(&self, id: &RemoteId) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError>;
    fn events(&self) -> BoxStream<'static, DeviceEvent>;
}
```

Every `DeviceTransport` implementation guarantees idempotent read-only operations and returns typed `TransportError` variants (`NotTrusted`, `Locked`, `Disconnected`, `PermissionDenied`, `NotFound`, `Unsupported`, `NotImplemented`, `Io`).

## 5. Threading & Concurrency Model

1. **Main UI Thread (`eframe`/`egui`):**
   - Strictly non-blocking. Renders from an in-memory compact slice of `MediaSummary` rows (projected from SQLite; interned album names via `album_id` keep 50,000 items under ~8 MB and 100,000 items under ~16 MB).
   - Polls `crossbeam`/std `mpsc` event channel each frame and requests repaint only while work is active or user interacts.
   - Maintains a bounded LRU GPU texture cache (default max 240 textures at 256px max edge -> ~60 MB worst-case RGBA in GPU/RAM; evicts off-screen entries promptly).
2. **Tokio Background Runtime (2 worker threads):**
   - Runs USB arrival/removal watcher (`monitor.rs`).
   - Runs indexing coordinator: streams `list_media()`, diffs against cached `(remote_id/path, size, modified_at)`, commits batches of 500 rows per SQLite transaction, logs items/s.
   - Runs full-res viewer loader (with generation counter so rapid next/prev cancels stale reads).
   - Runs export jobs with cancellation flag (`AtomicBool`), streaming copy into `.rp-export.tmp`, atomic rename, conflict resolution (`Skip`, `Rename`, `Overwrite`), and `filetime` timestamp preservation.
3. **Bounded Thumbnail Worker Pool (2 to 4 OS threads):**
   - Consumes jobs from a shared `PriorityQueue` (`BinaryHeap`):
     - `Priority::Viewer = 0`
     - `Priority::Visible = 1`
     - `Priority::Prefetch = 2`
     - `Priority::Background = 3`
   - Deduplicates in-flight keys and cancels obsolete jobs on device disconnect.
   - Pipeline per item:
     1. Disk LRU cache lookup (`thumbs/<2-hex>/<key>.jpg`).
     2. `transport.read_thumbnail(id)` (preferred; avoids full download).
     3. Range read (`0..131072`) for EXIF `IFD1` embedded JPEG thumbnail + `DateTimeOriginal` + orientation.
     4. Photo fallback: `open_stream`, decode (`image` or Windows WIC for HEIC/HEIF), apply EXIF orientation, SIMD resize (`fast_image_resize`), JPEG encode (Q82), atomic temp-file write + rename.
     5. Video fallback: only for files within the configured max auto-probe size (default 150 MB), stream to temporary file, probe Media Foundation `IMFSourceReader` for poster frame + duration, delete temp file immediately. Larger videos get a clean poster placeholder until opened or explicitly requested.
4. **Dedicated SQLite Access Layer (`rp-index`):**
   - WAL journal mode (`PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;`).
   - Single serialized writer connection with explicit transactions for batched inserts/updates/deletes so abrupt USB unplug rolls back only the in-flight batch.
   - Separate fast read queries for startup snapshot loading (50,000 items read in tens of milliseconds).

## 6. SQLite Schema

```sql
CREATE TABLE IF NOT EXISTS devices (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL,
    last_seen INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS albums (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    path TEXT NOT NULL,
    cover_media_id INTEGER,
    item_count INTEGER NOT NULL DEFAULT 0,
    UNIQUE(device_id, path)
);

CREATE TABLE IF NOT EXISTS media (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id TEXT NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
    remote_id TEXT NOT NULL,
    path TEXT NOT NULL,
    filename TEXT NOT NULL,
    kind TEXT NOT NULL CHECK(kind IN ('photo', 'video')),
    size INTEGER NOT NULL,
    taken_at INTEGER,
    modified_at INTEGER NOT NULL,
    width INTEGER,
    height INTEGER,
    duration_ms INTEGER,
    album_id INTEGER REFERENCES albums(id) ON DELETE SET NULL,
    hash TEXT NOT NULL,
    thumb_state INTEGER NOT NULL DEFAULT 0,
    is_favorite INTEGER NOT NULL DEFAULT 0,
    UNIQUE(device_id, path)
);

CREATE INDEX IF NOT EXISTS idx_media_device_taken ON media(device_id, taken_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_device_kind_taken ON media(device_id, kind, taken_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_album_taken ON media(album_id, taken_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_media_device_hash ON media(device_id, hash);
```

## 7. Virtualized Date-Grouped Grid

- Group sorted items into `Vec<GridSection>` (day bucket `YYYY-MM-DD`, slice `Range<usize>`).
- For current viewport width `W`, tile size `S`, and gap `G`, compute columns `C = max(1, floor((W + G) / (S + G)))` and build a prefix-sum row table (`Vec<RowDescriptor>`) in O(sections) time (cached until width, tile size, or filter changes).
- Use `binary_search` on vertical scroll offset `y` to locate the first and last visible rows; draw **only** those rows plus 1 prefetch row above/below.
- Guarantees O(log N + visible) work per frame, keeping 100,000+ items at 60 fps.

## 8. Future Network Mode (M8 Design)

`crates/rp-transport/src/network.rs` compiles today as a stub implementing `DeviceTransport` and returning `TransportError::NotImplemented`. When built later:
- **Discovery & Pairing:** mDNS (`_rustyphotos._tcp.local`) plus QR code or 6-digit PIN displayed by a lightweight Android/iOS companion app.
- **Security:** TLS 1.3 with mutual certificate/public-key pinning established during pairing (stored in Windows Credential Manager). No plaintext HTTP, no cloud relay.
- **Wire Protocol:** Simple multiplexed HTTP/2 or QUIC endpoints mirroring the trait methods: `/v1/info`, `/v1/media` (cursor-paginated NDJSON/CBOR), `/v1/thumb/{id}`, `/v1/file/{id}` (HTTP `Range` streaming), `/v1/events` (SSE/stream).
- **Zero upstream changes:** `rp-index`, `rp-thumbs`, and `rp-app` require only a new transport selector entry.

## 9. Risk Matrix

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Slow MTP enumeration / reads on 20k+ Android files | High | Prefer WPD thumbnail resources and 128 KB EXIF range reads; stream into SQLite incrementally so partial browsing works immediately; optional ADB backend. |
| Sudden USB unplug mid-scan | High | SQLite WAL + 500-row transactions; atomic temp-file writes for thumbnails and exports; graceful error mapping to `DeviceState::Disconnected`. |
| Windows HEIF extension missing | Medium | Detect WIC decode failure cleanly; render labeled placeholder with guidance to install Microsoft Store HEIF extension rather than crashing. |
| Video codec missing or huge files over MTP | Medium | Size cap on automatic poster extraction; clean fallback badge; v1 system-player handoff avoids bundling FFmpeg. |
| iPhone USB restrictions | High | Document DCIM-only, missing user albums/Favorites, Apple driver requirement, and HEIC/Live Photo behavior in `DEVICE_NOTES.md`. |
| Release binary bloat | Medium | `opt-level = "z"` vs `3` benchmarked, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `strip = true`, minimal crate features, measured via `cargo tree` and file size check. |
| Static UI/transport regressions | Low | Unit tests for diff, EXIF, LRU eviction, SQL queries, 100k stress test, and read-only source guard test. |
