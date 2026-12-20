# Device Compatibility & Platform Notes

## Android (MTP via Windows Portable Devices)

- **Setup required:** Plug in via USB, unlock the phone, tap the USB notification, and select **File transfer** (or **MTP / Transferring files**). If the phone is locked or in "Charging only" mode, WPD exposes zero storage objects or returns access denied; RustyPhotos reports `Locked` / `NotTrusted` with clear guidance.
- **Vendor quirks (observed / known):**
  - **Samsung (One UI):** Often lists an empty root until the screen is unlocked. Keep screen unlocked during the first scan.
  - **Xiaomi / Redmi (MIUI / HyperOS):** Frequently defaults to "No data transfer" on every plug-in and may occasionally stall on rapid concurrent WPD resource opens. RustyPhotos serializes WPD COM calls per device session on a dedicated apartment thread (STA) to avoid COM deadlocks and device resets.
  - **OnePlus / Oppo (ColorOS / OxygenOS):** Defaults to charging mode; select "File transfer" from the USB prompt.
  - **Google Pixel / Android 12+:** Scoped storage hides other apps' private directories (`Android/data`). Shared folders (`DCIM/Camera`, `Pictures/Screenshots`, `Pictures/WhatsApp`, `WhatsApp/Media/WhatsApp Images`, `Download`, `Movies`) are visible as expected.
- **Performance:** MTP is half-duplex and slower than mass storage for large libraries (20,000+ items). RustyPhotos pulls device-side `WPD_RESOURCE_THUMBNAIL` when available and otherwise reads only the EXIF header range before falling back to streaming the full file.
- **Read-only guarantee:** Only `STGM_READ` and enumeration/property-read COM calls are issued. No write, delete, rename, or move interfaces are ever invoked.

## Android (Optional ADB Backend)

- When `adb` is installed on `PATH` and **USB debugging** is enabled on the phone, RustyPhotos can list media faster via read-only `adb shell` commands (`find`, `stat`) and pull bytes via `adb exec-out`.
- Strictly read-only: only `devices -l`, `shell find`, `shell stat`, and `exec-out cat` are ever called. No `push`, `rm`, `mv`, `chmod`, or write commands exist.
- Falls back cleanly to WPD when `adb` is unavailable or unauthorized (`DeviceState::NotTrusted` instructs the user to accept the USB debugging prompt).

## iPhone (iOS via Windows WPD / Apple Mobile Device Support)

- **Prerequisites:** Install **Apple Devices** (Microsoft Store) or **iTunes** so Apple Mobile Device Support drivers register the iPhone with Windows WPD.
- **Pairing / Trust:** Unlock the iPhone, plug in USB, and tap **Trust This Computer** when prompted, then enter your passcode.
- **Hard platform limits (documented honestly):**
  - Over USB/WPD (and even `libimobiledevice` AFC), Apple exposes **only the `DCIM/` directory** (date/number buckets such as `100APPLE`, `101APPLE`, `202604_`).
  - User-created albums, **Favorites**, Hidden, People, and Recently Deleted are **not** exposed over USB.
  - **Live Photos** appear as separate `.HEIC` (or `.JPG`) + short `.MOV` pairs sharing a base filename rather than a unified asset.
  - **iCloud Photos ("Optimize iPhone Storage"):** Offloaded originals are not present on the phone storage and cannot be read until downloaded on the iPhone.
  - `libimobiledevice` AFC is documented as a future optional enhancement behind `ios_afc.rs`; v1 reuses the unified read-only WPD backend when Apple drivers expose the device, avoiding shipping third-party Apple binaries or DLLs.

## HEIC / HEIF Decoding

- RustyPhotos decodes `.heic`/`.heif` through **Windows Imaging Component (WIC)** so zero proprietary codecs are bundled.
- Windows 11 includes or offers the **HEIF Image Extensions** package (and HEVC Video Extensions if required by the camera encoder). If the codec is not installed on the PC, RustyPhotos catches the WIC error cleanly and displays a labeled placeholder with instructions instead of crashing.

## Video Thumbnails & Playback

- **Poster frames & duration:** Extracted via **Windows Media Foundation (`IMFSourceReader`)** using OS codecs only (no bundled FFmpeg). MKV support depends on Windows Media Extensions / installed DirectShow/MF codecs; unsupported containers show a clean placeholder badge.
- **Playback in v1:** Clicking Play in the viewer copies the selected video to a temporary file inside the local cache folder (cleaned on exit) and opens it with the user's default Windows media player. This keeps the release binary small (<15 MB, target <10 MB).

## Live Hardware Verification Log

- **Xiaomi Redmi Y3 (`USB\VID_2717&PID_FF40\F625BE6`, Android MTP over WPD):**
  - **Fix discovered (`WPD_CLIENT_DESIRED_ACCESS`):** Windows Portable Devices requires Win32 `GENERIC_READ` (`0x80000000`) when opening the device session (`IPortableDevice::Open`), **not** `STGM_READ` (`0`). Passing `STGM_READ` caused `EnumObjects` to fail with `0x80070005` (`E_ACCESSDENIED`). `GetStream` continues to use `STGM_READ`.
  - **First scan (before sticker filter, cold MTP cache):** `7,631` media items across `52` albums (`6,851` photos, `780` videos; `JPG: 5768, WEBP: 979, MP4: 768, PNG: 67, HEIC: 37, MOV: 12`) in `208.2 s` (`36.7 items/s`), zero crashes, zero missing timestamps.
  - **Re-scan (after dot-folder & sticker filter, warm MTP cache):** `6,619` media items across `47` albums (`5,845` photos, `774` videos; `JPG: 5731, MP4: 762, PNG: 59, HEIC: 37, WEBP: 18, MOV: 12`) in `13.1 s` (`504.6 items/s`).
  - **Incremental reconnect rescan:** `6,619` items verified with `added=0, updated=0, removed=0` in `11.2 s`.
  - **Camera EXIF & embedded thumbnails (`3/3` passed):** `wpd_thumb=ok` (`9,101` to `20,826` bytes), `ifd1_bytes` matched, `taken_at` and dimensions (`3264x2448`, `4000x3000`) extracted from 128 KB range reads (`0..131072`), and full JPEG decode/resize succeeded (`19,552` bytes thumb). Messaging-app re-encoded JPEGs cleanly had no WPD/EXIF thumbnails (expected).
  - **WPD properties:** `WPD_MEDIA_WIDTH`, `WPD_MEDIA_HEIGHT`, and `WPD_MEDIA_DURATION` were omitted by the device during basic enumeration (`missing_dims=6619`, `videos_with_duration=0`); RustyPhotos backfills them lazily during thumbnail decode and Media Foundation video probing.
  - **Timestamps:** WPD formats `VT_DATE` strings in local wall-clock time; `mtp_wpd.rs` parses them using `chrono::Local` (`local_time="2026-12-20 17:35:09 +0530"`, matching the phone clock instead of the previous `+05:30` UTC shift).
  - **Noise folders:** Hidden dot-folders (e.g. `.Statuses`, `.thumbnails`) and WhatsApp sticker caches (`WhatsApp Stickers`, `WhatsApp Backup Excluded Stickers`) are skipped during WPD enumeration, dropping `1,012` sticker/hidden files (`WEBP` reduced from `979` to `18`).
  - **WIC HEIC:** `CreateDecoderFromStream`, `GetFrame`, `GetSize`, and `Initialize` succeeded, while `CopyPixels` returned `0xC00D5212` (`MF_E_TOPO_CODEC_NOT_FOUND`), surfaced as a clear actionable error explaining **HEIF Image Extensions** and **HEVC Video Extensions** from the Microsoft Store.
  - **Media Foundation video poster:** Succeeded on real MP4s (`720x1280` / `7,106 ms` and `480x848` / `21,734 ms`) with zero bundled FFmpeg.
- **Not yet tested on live hardware:** Samsung (`ashok's M31`), OnePlus (`OnePlus Nord CE4 Lite 5G`), ADB transport (`adb` not installed on build host), and iPhone (`Apple Devices` / `DCIM`).
