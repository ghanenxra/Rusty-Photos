# RustyPhotos

A lightweight native Windows 10/11 desktop app written in Rust that displays your USB-connected Android phone or iPhone gallery like a native phone gallery app: **All Photos**, **All Videos**, **Albums/Folders**, **Favorites** (when exposed by the device), and **Recycle Bin**.

Browsing and scanning are **read-only** toward the phone; permanent device deletion is strictly gated behind explicit confirmation inside **Recycle Bin**. Zero telemetry, zero network calls, and no Electron or bundled browser.

## Key Features

- **Live USB detection:** Monitors Windows Portable Devices (`CM_Register_Notification` on `GUID_DEVINTERFACE_WPD`) for connect/disconnect events and surfaces plain-language guidance for locked phones, Android File transfer mode, or iPhone Trust prompts.
- **Read-only device transports:**
  - Android MTP via Windows Portable Devices (`STGM_READ` only on a dedicated COM STA worker thread).
  - Optional read-only ADB CLI backend (`devices -l`, `shell find`, `shell stat`, `exec-out cat`).
  - iPhone DCIM browsing via Apple Mobile Device Support + WPD (see [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md) for platform limits).
  - Compiling `NetworkTransport` stub behind `DeviceTransport` for future LAN/Wi-Fi mode (M8).
- **Themes & Fluent UI (v1.1):** Single 48 px toolbar with reusable 32 px controls, embedded Lucide-style SVG vector icons (zero extra crates), runtime `Segoe UI Variable` typography, 2 px accent focus rings, **pitch-dark neutral mode** (`#000000`), and **beige + forest-green light mode** (`#F3EDE2` / `#22543D`).
- **All Photos folder filter (v1.1):** Choose which folders appear in **All Photos** under Settings (plus one-click **Hide messaging apps** and **Include all**); unchecked folders like Telegram Images stay visible in **Albums**.
- **Recycle Bin & undo (v1.1):** Press `Del` to move items to the local Recycle Bin without touching the phone, `Ctrl+Z` to undo the latest deletion, and confirm **Delete permanently** inside Recycle Bin to remove the file from the connected phone via a dedicated short-lived write session.
- **Full-gallery folder backup (v1.2):** Under **Settings -> Backup gallery to PC**, choose a folder to copy every photo and video organized into per-app directories (`Camera`, `WhatsApp Images`, `Telegram Images`, etc.) without duplicate `All Photos` or `All Videos` folders. Exports run with high-priority WPD preemption, paused background thumbnails, chunk-level cancellation, and an async folder picker.
- **Custom app icon (v1.2):** Minimal flat viewfinder icon (pitch black, warm beige, forest green) embedded in both the window/taskbar and Windows `.exe` resource.
- **Static safety guard:** `crates/rp-transport/tests/read_only_guard.rs` enforces that write/rename/create/set APIs are absent everywhere and `.Delete(` / `GENERIC_WRITE` exist exclusively inside `mtp_wpd.rs::delete_object_permanently`.
- **WAL SQLite cache & incremental diff:** Fast startup from local cache (`%LOCALAPPDATA%\RustyPhotos\cache\index.db`) with batched transactions and reconnect diffing by `(path, size, modified_at, remote_id)`. Aborted or unplugged scans never wipe unvisited cached rows.
- **Priority thumbnail pipeline & LRU disk cache:** Bounded background worker pool (`BinaryHeap` priority queue: viewer > visible > prefetch > background). Prefers device-side WPD thumbnails and 128 KB EXIF `IFD1` range reads before full downloads. Uses Windows WIC for HEIC/HEIF and Windows Media Foundation for video poster frames + duration.
- **Virtualized date-grouped gallery (`eframe`/`egui` + `glow`):** O(log N) prefix-sum binary search renders only visible rows so 100,000+ items stay smooth. Supports search, date filter, sort toggle, album cards, thumbnail size slider + `Ctrl+scroll`, keyboard navigation, Shift/Ctrl-click, and drag-marquee selection.
- **Viewer & Export:** Full-screen photo viewer with thumbnail-first lazy full-res loading, zoom/pan, next/previous, metadata drawer, and system-player video handoff via temp copy. Multi-select "Save to PC" copies originals with progress, cancellation, conflict handling (`Rename`, `Skip`, `Overwrite`), and preserved timestamps.
- **Themes & Settings:** Dark, Light, and System themes, configurable cache path/size cap, clear cache with confirmation, video poster probe size cap, and rolling daily log files.

## Workspace Layout

| Crate | Responsibility |
| --- | --- |
| `crates/rp-core` | Domain models, format/MIME classifier, deterministic 128-bit item keys, localization strings, and the `DeviceTransport` trait. |
| `crates/rp-transport` | Read-only WPD/MTP, ADB, iPhone WPD wrapper, USB arrival/removal watcher, `MockTransport` (with 100k generator), and `NetworkTransport` stub. |
| `crates/rp-index` | SQLite WAL schema (`rusqlite` bundled), batched scanner, incremental diff, and EXIF header parser (`kamadak-exif`). |
| `crates/rp-thumbs` | Disk LRU cache, `fast_image_resize` SIMD downscaler, EXIF orientation, WIC HEIC + Media Foundation video helpers, bounded priority pool. |
| `crates/rp-app` | `eframe`/`egui` desktop UI, design-token palettes, custom vector icons, virtualized grid, zoom/pan viewer, exporter, and headless stress bench. |

See [docs/PRD.md](docs/PRD.md), [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md) for full specs and limitations.

## Build & Run

Requires Windows 10/11 (x64), Rust stable (`x86_64-pc-windows-msvc`), and MSVC Build Tools.

```powershell
# Lint, format, and run all tests (including read-only guard and 100k layout test)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build optimized single portable executable (opt-level = 3, fat LTO, stripped)
cargo build --release -p rp-app

# Optional smallest-binary build (opt-level = "z")
cargo build --profile release-size -p rp-app

# Launch normally
.\target\release\rustyphotos.exe

# Launch with a synthetic demo library (no phone required)
.\target\release\rustyphotos.exe --mock-count 2000

# Run the headless stress benchmark
.\target\release\rustyphotos.exe --bench-stress 50000
```

## Measured Performance & Size (Windows x64)

Measured on this repository's build host with `rustc 1.100.1` (`x86_64-pc-windows-msvc`):

| Build profile | Binary size | 50k index scan | 50k SQLite query | 50k grid layout | Thumbnail rate (200 sample) |
| --- | --- | --- | --- | --- | --- |
| `release` (`opt-level = 3`, fat LTO, stripped) | **8.00 MB** (`8,390,656` B) | `4,029 ms` (`12,420/s`) | `238 ms` | `12 ms` | **`976.6 thumbs/s`** |
| `release-size` (`opt-level = "z"`, fat LTO, stripped) | **7.32 MB** (`7,678,976` B) | `4,190 ms` (`11,941/s`) | `252 ms` | `13 ms` | `520.7 thumbs/s` |

100,000-item stress benchmark (`opt-level = "z"`):
- Scan: `11,160 ms` (`8,964 items/s`)
- SQLite query all 100,000 rows: `592 ms`
- Date-grouped grid layout build (`15,627` rows): `25 ms`
- Visible-row binary search slice: `7 us`
- Thumbnail throughput (200 sample): `518.8 thumbs/s`

Live GUI memory with 50,000 items loaded (`release`, `opt-level = "z"`):
- Cached startup (no `MockTransport` in RAM): **`82.42 MB` private commit**, `132.89 MB` working set (includes shared Windows OpenGL/GPU driver DLL pages).
- Live `--mock-count 50000` (`MockTransport` holds 50k entries in RAM): `85.33 MB` private commit, `135.26 MB` working set.

Target check:
- Binary size < 15 MB (stretch < 10 MB): **met** (`8.00 MB` default, `7.32 MB` size-tuned).
- Cold cached query < 2 s: **met** (`238 ms` for 50,000 items).
- Idle private RAM < 100 MB (50,000 items): **met** (`82.42 MB` private). Total working set (`132.89 MB`) exceeds 100 MB due to shared Windows OpenGL driver pages; documented honestly rather than hidden.

## Device Setup Prerequisites

- **Android (MTP/WPD):** Unlock the phone, tap the USB notification, and select **File transfer**. Keep the screen unlocked during the first scan.
- **Android (ADB, optional):** Install Android Platform Tools (`adb` on `PATH`), enable USB debugging, authorize the PC, and toggle "Prefer ADB" in Settings.
- **iPhone:** Install **Apple Devices** (Microsoft Store) or **iTunes**, unlock the phone, and tap **Trust This Computer**. Only `DCIM/` is exposed over USB by iOS.
- **HEIC / HEIF:** Install Microsoft Store **HEIF Image Extensions** if WIC cannot decode `.heic`/`.heif` files on your machine.

## Verification Notes

- `cargo fmt --all -- --check`: pass
- `cargo clippy --workspace --all-targets -- -D warnings`: pass
- `cargo test --workspace`: 17 passed, 0 failed (includes `read_only_guard`, incremental diff, abort safety, LRU eviction, EXIF orientation, export conflicts, and 100k grid layout).
- Live hardware check (Xiaomi Redmi Y3 over WPD/MTP): **passed** (`6,619` items / `47` albums after dot-folder and WhatsApp sticker filtering, `11.2 s` incremental rescan with `0` changes, `3/3` Camera WPD+EXIF+IFD1+full JPEG decode, Media Foundation MP4 poster+duration, exact local wall-clock timestamps, and graceful WIC `0xC00D5212` message when HEVC Video Extensions are absent). See [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md). Not yet tested on Samsung, OnePlus, ADB, or iPhone.

## License

MIT, see [LICENSE](LICENSE).
