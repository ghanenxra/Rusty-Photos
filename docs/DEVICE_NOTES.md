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

## Verification Gap Note

- As of initial scaffold creation, no physical Android or iPhone device is attached to this build machine (Windows PnP history shows previously paired `Redmi Y3`, `ashok's M31`, and `OnePlus Nord CE4 Lite 5G`). End-to-end validation in automated CI uses `MockTransport` (including a 100,000-item stress dataset); live hardware verification steps are documented so you can run them the moment a phone is plugged in.
