<p align="center">
  <img src="crates/rp-app/assets/icon_256.png" alt="RustyPhotos icon" width="64" height="64" />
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
  A native Windows 10/11 desktop app written in Rust for browsing, exporting, and cleaning up photos and videos on a USB-connected Android phone or iPhone without wrestling with Windows File Explorer over MTP.
</p>

<p align="center">
  <a href="https://github.com/ghanenxra/Rusty-Photos/releases/latest">Download v1.3.0 (.exe)</a>
  ·
  <a href="https://ghanenxra.github.io/Rusty-Photos/">Website</a>
  ·
  <a href="#what-it-does">What It Does</a>
  ·
  <a href="#known-limitations">Limitations</a>
  ·
  <a href="#build--run">Build &amp; Run</a>
  ·
  <a href="docs/DEVICE_NOTES.md">Device Notes</a>
</p>

![RustyPhotos main gallery with multi-selection bar, folder sidebar, and export actions](docs/screenshots/selection-dark.png)

<sub>Shown with the built-in `--mock-count 120` demo library: date-grouped grid, folder sidebar, per-date selection, `Save to PC` conflict rule, and local `Move to Recycle Bin` staging. See also [Recycle Bin view](docs/screenshots/recycle-bin-dark.png).</sub>

## Why This Exists

Windows File Explorer over MTP is slow to thumbnail large folders, buries camera photos next to WhatsApp and Telegram clutter, and makes bulk review painful. RustyPhotos connects over USB as a single portable executable (`8.35 MB`), keeps browsing **read-only**, and stays completely offline unless you manually click **Check for updates**.

No Electron, no bundled browser, no accounts, and no telemetry.

## What It Does

- **USB device detection and honest empty states:** Listens for Windows Portable Devices arrival/removal (`CM_Register_Notification` on `GUID_DEVINTERFACE_WPD`). On startup or after unplugging, the grid stays empty with clear connect/scanning/empty states instead of showing stale cached photos. The SQLite index stays on disk only to speed up incremental rescans on reconnect.
- **Read-only device transports:**
  - Android MTP via Windows Portable Devices (`STGM_READ` on a dedicated COM STA worker thread).
  - Optional read-only ADB backend (`devices -l`, `shell find`, `shell stat`, `exec-out cat`).
  - iPhone `DCIM/` browsing via Apple Mobile Device Support + WPD.
  - A static test (`crates/rp-transport/tests/read_only_guard.rs`) enforces that write/rename/create APIs stay absent everywhere and `.Delete(` / `GENERIC_WRITE` exist only inside `mtp_wpd.rs::delete_object_permanently`.
- **Reliable thumbnail pipeline:** Bounded worker pool prioritized by distance from the visible viewport, with stale-job cancellation when scrolling fast, 3-attempt backoff retries, logged failure reasons, and a distinct no-preview icon with right-click **Retry thumbnail**. Fallback order: device embedded thumbnail -> 128 KB EXIF `IFD1` range read -> full download + SIMD resize. Video posters read Media Foundation `IMF2DBuffer::Lock2D` pitch, `MF_MT_DEFAULT_STRIDE` (including bottom-up negative strides), and `MF_MT_VIDEO_ROTATION` so portrait and padded frames do not shear.
- **Noisy folder filtering:** Exclude messaging folders (WhatsApp, Telegram, or any device folder) from **All Photos** under Settings while leaving them browsable under **Albums**.
- **Selection, navigation, and viewer:** Virtualized date-grouped grid with independent scroll positions per folder, search, date filter, sort toggle, thumbnail scaling, `Ctrl+A` (matching offscreen items too), Shift/Ctrl-click, marquee drag, and per-date select checkboxes. The full-screen viewer loads thumbnails first, then full resolution with proportional scroll zoom and pan. Pressing `Del` in the viewer keeps it open on the neighbor item (previous first, then next, tracked by `media_id`).
- **Original-quality export and backup:** Multi-select **Save to PC** copies originals with conflict handling (`Rename`, `Skip`, `Overwrite`), preserved timestamps, cancellation, an **Open folder** toast, and a byte-count check against the indexed remote size. **Settings -> Backup gallery to PC** copies every photo and video into per-app directories without duplicating **All Photos** or **All Videos**.
- **Safe Recycle Bin staging:** Pressing `Del` moves items into the local Recycle Bin without touching the phone; `Ctrl+Z` restores the latest removal. Permanent deletion on the phone only happens after explicit confirmation inside **Recycle Bin**.
- **Local cache and manual updates:** Stores its WAL SQLite index, LRU thumbnail cache, settings, and logs under `%LOCALAPPDATA%\RustyPhotos\`. **Clear thumbnail cache** deletes only local cache files and never sends commands to the phone. Under **Settings -> About**, a manual **Check for updates** button queries GitHub Releases, verifies `SHA256SUMS.txt` using Windows BCrypt, and replaces the running executable safely.
- **Basic UI preferences:** Light, dark, and system themes, configurable cache path/size cap, video poster probe limit, and rolling daily logs.

## Known Limitations

- **Unsigned executable (for now):** Windows SmartScreen will display **Unknown publisher** on first launch until SignPath Foundation code signing is approved and configured. See [Code Signing](#code-signing).
- **Hardware coverage:** Live-tested on a Xiaomi Redmi Y3 over WPD/MTP. Not yet tested on Samsung, OnePlus, ADB mode, or a physical iPhone.
- **iPhone USB limits:** iOS only exposes `DCIM/` over USB; user albums and Favorites are not exposed to Windows WPD.
- **HEIC / HEVC codecs:** Decoding depends on Microsoft Store **HEIF Image Extensions** and **HEVC Video Extensions**. Missing codecs fail gracefully with an error message.
- **No Wi-Fi / LAN mode yet:** `NetworkTransport` in `rp-transport` is only a compiling stub behind `DeviceTransport`.
- **Single-platform app:** Windows 10/11 (x64) only.

## Repository Layout

| Path | Responsibility |
| --- | --- |
| `crates/rp-core` | Domain models, format/MIME classifier, deterministic item keys, strings, and `DeviceTransport` trait. |
| `crates/rp-transport` | Read-only WPD/MTP, ADB, iPhone WPD wrapper, USB arrival/removal watcher, `MockTransport`, and `NetworkTransport` stub. |
| `crates/rp-index` | Bundled SQLite WAL index (`rusqlite`), batched scanner, incremental diff, and EXIF parser (`kamadak-exif`). |
| `crates/rp-thumbs` | Disk LRU cache (v2), `fast_image_resize` downscaler, EXIF orientation, WIC HEIC + Media Foundation video helpers, retry priority pool. |
| `crates/rp-app` | `eframe`/`egui` desktop UI, virtualized grid, zoom/pan viewer, exporter, WinHTTP/BCrypt updater, and headless stress bench. |
| `website/` | Standalone React + TypeScript + Vite landing page (PR #2), deployed via [`.github/workflows/pages.yml`](.github/workflows/pages.yml) to [ghanenxra.github.io/Rusty-Photos](https://ghanenxra.github.io/Rusty-Photos/). |
| `docs/` | [PRD](docs/PRD.md), [Architecture](docs/ARCHITECTURE.md), [Device Notes](docs/DEVICE_NOTES.md), [Privacy Policy](docs/PRIVACY.md), and [Code Signing Policy](docs/CODE_SIGNING_POLICY.md). |

## Build & Run

### Desktop app (Windows 10/11 x64)

Requires Rust stable (`x86_64-pc-windows-msvc`) and MSVC Build Tools.

```powershell
# Format, lint, and run all tests (including read_only_guard and 100k grid layout)
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Build optimized single portable executable (opt-level = 3, fat LTO, stripped)
cargo build --release -p rp-app

# Optional smallest-binary build (opt-level = "z")
cargo build --profile release-size -p rp-app

# Run normally
.\target\release\rustyphotos.exe

# Run with synthetic demo data (no phone required)
.\target\release\rustyphotos.exe --mock-count 2000

# Run the headless stress benchmark
.\target\release\rustyphotos.exe --bench-stress 50000
```

### Landing page (`website/`)

Requires Node.js and npm. Builds to `website/dist/` with relative asset paths (`base: './'`).

```powershell
cd website
npm install
npm run dev
npm run build
```

## Measured Performance & Size (Windows x64)

Benchmarks below were measured on the `v1.0` build host with `rustc 1.100.1` (`x86_64-pc-windows-msvc`):

| Build profile | Binary size (`v1.0`) | 50k index scan | 50k SQLite query | 50k grid layout | Thumbnail rate (200 sample) |
| --- | --- | --- | --- | --- | --- |
| `release` (`opt-level = 3`, fat LTO, stripped) | `8.00 MB` (`8,390,656` B) | `4,029 ms` (`12,420/s`) | `238 ms` | `12 ms` | `976.6 thumbs/s` |
| `release-size` (`opt-level = "z"`, fat LTO, stripped) | `7.32 MB` (`7,678,976` B) | `4,190 ms` (`11,941/s`) | `252 ms` | `13 ms` | `520.7 thumbs/s` |

100,000-item stress benchmark (`opt-level = "z"`, `v1.0`):
- Scan: `11,160 ms` (`8,964 items/s`)
- SQLite query all 100,000 rows: `592 ms`
- Date-grouped grid layout build (`15,627` rows): `25 ms`
- Visible-row binary search slice: `7 us`
- Thumbnail throughput (200 sample): `518.8 thumbs/s`

Live GUI memory with 50,000 items loaded (`v1.0`, `opt-level = "z"`):
- Cached startup: `82.42 MB` private commit, `132.89 MB` working set (includes shared Windows OpenGL/GPU driver DLL pages).
- Live `--mock-count 50000` (`MockTransport` holds 50k entries in RAM): `85.33 MB` private commit, `135.26 MB` working set.

## Current Release Verification (`v1.3.0`)

- Published release asset (`windows-latest` CI): `RustyPhotos-v1.3.0-windows-x64.exe` (`8.35 MB` / `8,752,128` bytes, SHA-256 `c5b9edc8eaf5cf072baf268a1898b9a614cc7cf463aa156c680befe79279a0f5`).
- Test suite (`cargo test --workspace --offline`): `33` tests passed (includes `read_only_guard`, incremental diff, abort safety, viewer neighbor deletion, video stride/negative-stride row copy, thumbnail retry/fallback, export byte-count check, LRU eviction, EXIF orientation, and 100k grid layout).
- Live hardware check (Xiaomi Redmi Y3 over WPD/MTP, earlier `v1.0` run): `6,619` items / `47` albums after dot-folder and WhatsApp sticker filtering, `11.2 s` incremental rescan with `0` changes, WPD + EXIF + `IFD1` + full JPEG decode, Media Foundation MP4 poster + duration, exact local wall-clock timestamps, and graceful WIC `0xC00D5212` message when HEVC Video Extensions were absent. See [docs/DEVICE_NOTES.md](docs/DEVICE_NOTES.md).

## Device Setup Prerequisites

- **Android (MTP/WPD):** Unlock the phone, tap the USB notification, and select **File transfer**. Keep the screen unlocked during the first scan.
- **Android (ADB, optional):** Install Android Platform Tools (`adb` on `PATH`), enable USB debugging, authorize the PC, and toggle "Prefer ADB" in Settings.
- **iPhone:** Install **Apple Devices** (Microsoft Store) or **iTunes**, unlock the phone, and tap **Trust This Computer**. Only `DCIM/` is exposed over USB by iOS.
- **HEIC / HEIF:** Install Microsoft Store **HEIF Image Extensions** (and **HEVC Video Extensions** for HEVC videos) if Windows cannot decode them.

## Code Signing

Free code signing provided by [SignPath.io](https://signpath.io/), certificate by [SignPath Foundation](https://signpath.org/) (pending approval for upcoming releases). See [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md) and [docs/PRIVACY.md](docs/PRIVACY.md) for signing roles and privacy disclosures.

For current unsigned releases, Windows SmartScreen may display **Unknown publisher** on first launch. Verify the download against `SHA256SUMS.txt` before choosing **More info -> Run anyway**:

```powershell
Get-FileHash .\RustyPhotos-v1.3.0-windows-x64.exe -Algorithm SHA256
```

## License

MIT, see [LICENSE](LICENSE).
