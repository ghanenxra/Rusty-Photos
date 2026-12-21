# RustyPhotos: Product Requirements Document (v1)

## 1. Overview

**Product name:** RustyPhotos  
**Platform:** Windows 10/11 (x64)  
**Language:** Rust (stable)  
**License:** MIT  
**Goal:** Plug in an Android phone or iPhone via USB and browse its photos and videos on Windows in a native gallery resembling the phone's own gallery app: All Photos, All Videos, per-source folders/albums (Camera, Screenshots, WhatsApp, Downloads, DCIM date folders), and Favorites when exposed by the device.

**Design priorities (in order):**
1. Lightweight: small single portable `.exe` (<15 MB release, stretch <10 MB), low idle RAM (<100 MB with 50,000 indexed items), fast cold start (<2 s from cache), zero Electron/webview.
2. Smooth browsing after first index (60 fps virtualized date-grouped grid).
3. Strictly read-only and safe: never write, modify, delete, or rename anything on the phone in v1.
4. Transport-agnostic architecture so a future LAN/Wi-Fi `NetworkTransport` drops in without rewriting the indexer, thumbnailer, or UI.

## 2. Functional Requirements

- **FR-1 Device detection:** Live USB connect/disconnect events; display device name, kind (`Android` / `iPhone` / `Mock` / `Unknown`), and state (`Disconnected`, `NotTrusted`, `Locked`, `Connecting`, `Ready`, `Indexing`, `Error`) with plain-language guidance.
- **FR-2 Media discovery & indexing:** Background scan with live progress (items found, albums, thumbnails ready) while allowing browsing of partial results. Extract device ID, remote ID/handle, path, filename, kind (photo/video), size, date taken (EXIF first, then modified time), dimensions, video duration, parent folder/album, and stable item key. Incremental reconnect diff by `(path, size, modified_at)`. Minimum formats: JPEG, PNG, WebP, GIF, HEIC/HEIF, MP4, MOV, 3GP, MKV; unsupported files display a placeholder and never crash.
- **FR-3 Thumbnails & previews:** Bounded background worker pool with priority queue (viewport first). Disk LRU cache with configurable location and cap. Prefer device-embedded thumbnails (WPD thumbnail resource, EXIF IFD1) before full downloads. Video poster frame plus duration badge. Never block the grid.
- **FR-4 Gallery UI:** Sidebar (`All Photos`, `All Videos`, `Favorites` when exposed, `Albums`), date-grouped virtualized grid, adjustable thumbnail size (slider + `Ctrl+scroll`), sort newest/oldest, filters (photos only, videos only, album, date range, filename/album search), album cards with cover thumbnail and item count, keyboard nav (arrows, Enter, Space, Esc).
- **FR-5 Viewer:** Full-screen photo viewer with zoom, pan, next/previous, metadata panel (filename, date, size, dimensions, device path), thumbnail-first then full-res lazy load. Videos hand off to the Windows system player via a temp copy in v1 (keeps binary small).
- **FR-6 Export:** Multi-select (click, Shift/Ctrl-click, drag marquee), "Save to PC" with progress, cancel, conflict handling (Skip, Rename, Overwrite), and preserved original timestamps where possible.
- **FR-7 Settings & Offline Cache:** Cache path and max size, thumbnail size, clear cache, theme (Light, Dark, System), language-neutral UI strings table ready for localization, and offline cached gallery view on launch with items marked unavailable for full-res/export until device reconnects.

## 3. Non-Functional Targets

| Area | Target |
| --- | --- |
| Release binary size | < 15 MB (stretch: < 10 MB) |
| Idle RAM (50,000 items) | < 100 MB |
| Cold start (cached) | Gallery visible in < 2 s |
| Scroll performance | 60 fps virtualized grid |
| Reliability | Unplug-safe WAL cache; clean resume on reconnect |
| Safety & Privacy | Read-only device access; no network calls except the optional manual update check; zero telemetry |
| Packaging | Portable `.exe` plus optional installer notes |

## 4. Out of Scope (v1)

- Writing, editing, deleting, or uploading to the phone.
- Cloud sync, face recognition, AI search.
- Network/Wi-Fi transport implementation (stubbed behind `DeviceTransport` only).
- macOS and Linux builds.

## 5. Milestones

| # | Milestone | Done When |
| --- | --- | --- |
| M0 | Workspace, CI, lint, release profile | `cargo build --release` and `cargo clippy -- -D warnings` clean |
| M1 | Android MTP/WPD transport (+ ADB fallback) | Enumerates real WPD devices/media strictly read-only |
| M2 | Indexer + SQLite cache | Batched WAL schema, incremental diff verified by tests |
| M3 | Thumbnail pipeline + LRU cache | Priority pool, EXIF/WIC/MF decode, LRU eviction tested |
| M4 | Gallery UI | Virtualized date-grouped grid, sidebar, filters, 100k stress test |
| M5 | Viewer + export | Zoom/pan viewer, system video handoff, multi-select export |
| M6 | iPhone backend | WPD DCIM detection/listing and limits documented |
| M7 | Polish and packaging | Measured binary size & RAM in README, clean release build |
| M8 | Network transport (future) | LAN companion service implementing `DeviceTransport` |
