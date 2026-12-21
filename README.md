<p align="center">
  <img src="crates/rp-app/assets/icon_256.png" alt="RustyPhotos icon" width="72" height="72" />
</p>

<h1 align="center">RustyPhotos</h1>

<p align="center">
  <a href="https://github.com/ghanenxra/Rusty-Photos/actions/workflows/ci.yml">
    <img src="https://github.com/ghanenxra/Rusty-Photos/actions/workflows/ci.yml/badge.svg" alt="CI status" />
  </a>
  <a href="https://github.com/ghanenxra/Rusty-Photos/releases/latest">
    <img src="https://img.shields.io/github/v/release/ghanenxra/Rusty-Photos?label=release" alt="Latest release" />
  </a>
  <a href="LICENSE">
    <img src="https://img.shields.io/github/license/ghanenxra/Rusty-Photos" alt="MIT license" />
  </a>
</p>

<p align="center">
  A lightweight native Windows 10/11 desktop app written in Rust that displays your USB-connected Android phone or iPhone gallery like a native phone gallery app: <strong>All Photos</strong>, <strong>All Videos</strong>, <strong>Albums/Folders</strong>, <strong>Favorites</strong> (when exposed by the device), and <strong>Recycle Bin</strong>.
</p>

<p align="center">
  <a href="https://github.com/ghanenxra/Rusty-Photos/releases/latest">Download latest release</a>
  ·
  <a href="#screenshots">Screenshots</a>
  ·
  <a href="#build--run">Build &amp; Run</a>
  ·
  <a href="docs/DEVICE_NOTES.md">Device Notes</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/gallery-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/gallery-light.png" />
    <img src="docs/screenshots/gallery-dark.png" alt="RustyPhotos gallery view" width="900" />
  </picture>
</p>

Browsing and scanning are **read-only** toward the phone; permanent device deletion is strictly gated behind explicit confirmation inside **Recycle Bin**. Zero telemetry, no network calls except the optional manual update check, and no Electron or bundled browser.

## Screenshots

| Dark theme | Light theme |
| :---: | :---: |
| ![Gallery dark theme](docs/screenshots/gallery-dark.png) | ![Gallery light theme](docs/screenshots/gallery-light.png) |
| **Selection bar and per-date select** | **Settings (centered cards)** |
| ![Selection bar and date select](docs/screenshots/selection-dark.png) | ![Settings light theme](docs/screenshots/settings-light.png) |

| Recycle Bin (contextual header, safe local staging) |
| :---: |
| <img src="docs/screenshots/recycle-bin-dark.png" alt="Recycle Bin dark theme" width="640" /> |

## Key Features

- **Live USB detection:** Monitors Windows Portable Devices (`CM_Register_Notification` on `GUID_DEVINTERFACE_WPD`) for connect/disconnect events and surfaces plain-language guidance for locked phones, Android File transfer mode, or iPhone Trust prompts.
- **Read-only device transports:**
  - Android MTP via Windows Portable Devices (`STGM_READ` only on a dedicated COM STA worker thread).
  - Optional read-only ADB CLI backend (`devices -l`, `shell find`, `shell stat`, `exec-out cat`).
  - iPhone DCIM browsing via Apple Mobile Device Support + WPD (see [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md) for platform limits).
  - Compiling `NetworkTransport` stub behind `DeviceTransport` for future LAN/Wi-Fi mode (M8).
- **Soft layered Fluent UI (v1.2):** Borderless tonal hierarchy in both **dark mode** (`#151517` / `#1B1B1E` / `#1F1F23` with muted sage accents) and **warm beige light mode** (`#F2EEE6` / `#FAF8F3` with forest green accents), matching Windows 11 title bar chrome via `DwmSetWindowAttribute`, `140 ms` ease-out transitions, embedded Lucide-style SVG icons, runtime `Segoe UI Variable` typography, rounded `6 px` thumbnails, and contextual headers on Settings and Recycle Bin.
- **All Photos folder filter (v1.1):** Choose which folders appear in **All Photos** under Settings (plus one-click **Hide messaging apps** and **Include all**); unchecked folders like Telegram Images stay visible in **Albums**.
- **Recycle Bin & undo (v1.1):** Press `Del` to move items to the local Recycle Bin without touching the phone, `Ctrl+Z` to undo the latest deletion, and confirm **Delete permanently** inside Recycle Bin to remove the file from the connected phone via a dedicated short-lived write session.
- **Full-gallery folder backup (v1.2):** Under **Settings -> Backup gallery to PC**, choose a folder to copy every photo and video organized into per-app directories (`Camera`, `WhatsApp Images`, `Telegram Images`, etc.) without duplicate `All Photos` or `All Videos` folders. Exports run with high-priority WPD preemption, paused background thumbnails, chunk-level cancellation, and an async folder picker.
- **Offline cache timeout, calmer zoom & per-date selection (v1.2.1):** Hides cached library data after 15 minutes offline (without deleting local index or thumbnail files), scales photo viewer scroll zoom proportionally for smooth trackpad control, and adds a checkbox chip beside each date header to select or deselect every item from that date in the current folder or view.
- **Custom app icon (v1.2):** Minimal flat viewfinder icon embedded in both the window/taskbar and Windows `.exe` resource.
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

- `cargo fmt --all -- --check`: pass (local LF)
- `cargo clippy --workspace --all-targets -- -D warnings`: pass
- `cargo test --workspace`: 23 passed, 0 failed (includes `read_only_guard`, incremental diff, abort safety, offline expiry boundary, viewer zoom scaling, device `last_seen` touch, LRU eviction, EXIF orientation, export conflicts, per-folder backup, and 100k grid layout).
- Current `v1.2.1` release binary: `8.21 MB` (`8,613,376` bytes, SHA-256 `09E520C52EC3D2F08D2A7E4F8D41166D91E192B68DB91CDA8897F4564E244102`). Benchmark table above reflects the earlier `v1.0` build host run.
- Live hardware check (Xiaomi Redmi Y3 over WPD/MTP): **passed** (`6,619` items / `47` albums after dot-folder and WhatsApp sticker filtering, `11.2 s` incremental rescan with `0` changes, `3/3` Camera WPD+EXIF+IFD1+full JPEG decode, Media Foundation MP4 poster+duration, exact local wall-clock timestamps, and graceful WIC `0xC00D5212` message when HEVC Video Extensions are absent). See [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md). Not yet tested on Samsung, OnePlus, ADB, or iPhone.

## Code Signing

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/) (pending approval for upcoming releases). See [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md) for signing roles and privacy disclosures.

For current unsigned releases, Windows SmartScreen may display **Unknown publisher** on first launch. Verify the download against the release's `SHA256SUMS.txt` before running, then choose **More info -> Run anyway**:

```powershell
Get-FileHash .\RustyPhotos-v1.3.0-windows-x64.exe -Algorithm SHA256
```

## License

MIT, see [LICENSE](LICENSE).
