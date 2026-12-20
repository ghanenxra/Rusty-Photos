//! Core domain models shared across crates.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Stable identifier for a physical or virtual device.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub String);

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Transport-specific opaque handle or path referencing a remote file.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RemoteId(pub String);

impl fmt::Display for RemoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Device family classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    Android,
    Iphone,
    Mock,
    Unknown,
}

impl DeviceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Android => "android",
            Self::Iphone => "iphone",
            Self::Mock => "mock",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "android" => Self::Android,
            "iphone" => Self::Iphone,
            "mock" => Self::Mock,
            _ => Self::Unknown,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Android => "Android",
            Self::Iphone => "iPhone",
            Self::Mock => "Demo",
            Self::Unknown => "Device",
        }
    }
}

/// Live connection state displayed in the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceState {
    Disconnected,
    Connecting,
    Locked,
    NotTrusted,
    Ready,
    Indexing { found: u64, thumbs_ready: u64 },
    Error(String),
}

/// Metadata describing a connected device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub id: DeviceId,
    pub name: String,
    pub kind: DeviceKind,
    pub transport_name: String,
    pub supports_favorites: bool,
    pub read_only_note: String,
}

/// Photo or video classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaKind {
    Photo,
    Video,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
        }
    }

    pub fn parse(value: &str) -> Self {
        match value {
            "video" => Self::Video,
            _ => Self::Photo,
        }
    }
}

/// On-disk thumbnail generation state persisted in SQLite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ThumbState {
    Pending = 0,
    Ready = 1,
    Failed = 2,
    SkippedTooLarge = 3,
}

impl ThumbState {
    pub fn from_i64(value: i64) -> Self {
        match value {
            1 => Self::Ready,
            2 => Self::Failed,
            3 => Self::SkippedTooLarge,
            _ => Self::Pending,
        }
    }
}

/// Entry yielded during transport media enumeration.
#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub remote_id: RemoteId,
    pub path: String,
    pub filename: String,
    pub mime_type: Option<String>,
    pub kind: MediaKind,
    pub size: u64,
    pub modified_at: i64,
    pub taken_at: Option<i64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u32>,
    pub is_favorite: bool,
}

/// Full persisted media record (used by metadata panel and exporter).
#[derive(Debug, Clone)]
pub struct MediaItem {
    pub id: i64,
    pub device_id: DeviceId,
    pub remote_id: RemoteId,
    pub path: String,
    pub filename: String,
    pub kind: MediaKind,
    pub size: u64,
    pub taken_at: Option<i64>,
    pub modified_at: i64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub duration_ms: Option<u32>,
    pub album_id: Option<i64>,
    pub album_name: String,
    pub hash: String,
    pub thumb_state: ThumbState,
    pub is_favorite: bool,
}

impl MediaItem {
    /// Timestamp used for sorting and day grouping (EXIF date taken first, then modified date).
    pub fn effective_timestamp(&self) -> i64 {
        self.taken_at.unwrap_or(self.modified_at)
    }
}

/// Compact row kept in memory by the gallery UI so 50,000-100,000 items stay small in RAM.
#[derive(Debug, Clone)]
pub struct MediaSummary {
    pub id: i64,
    pub album_id: i64,
    pub effective_ts: i64,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u32,
    pub kind: MediaKind,
    pub thumb_state: ThumbState,
    pub is_favorite: bool,
    pub hash: Arc<str>,
    pub filename: Arc<str>,
    pub remote_id: Arc<str>,
    pub path: Arc<str>,
}

/// Folder / album grouping displayed in the sidebar and Albums grid.
#[derive(Debug, Clone)]
pub struct Album {
    pub id: i64,
    pub device_id: DeviceId,
    pub name: String,
    pub path: String,
    pub cover_media_id: Option<i64>,
    pub cover_hash: Option<String>,
    pub item_count: u64,
}

/// Live events emitted by a [`crate::DeviceTransport`].
#[derive(Debug, Clone)]
pub enum DeviceEvent {
    StateChanged(DeviceState),
    Disconnected,
    Message(String),
}

/// Progress snapshot emitted by the background indexer.
#[derive(Debug, Clone, Default)]
pub struct IndexProgress {
    pub device_id: String,
    pub found: u64,
    pub added: u64,
    pub updated: u64,
    pub removed: u64,
    pub albums: u64,
    pub thumbs_ready: u64,
    pub items_per_sec: f32,
    pub done: bool,
    pub aborted: bool,
}

/// Priority levels for the bounded thumbnail decode worker pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum ThumbPriority {
    Background = 0,
    Prefetch = 1,
    Visible = 2,
    Viewer = 3,
}

/// Sort order for gallery grids.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    NewestFirst,
    OldestFirst,
}

/// Inclusive Unix-second date range filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DateRange {
    pub from_ts: Option<i64>,
    pub to_ts: Option<i64>,
}

/// Active sidebar navigation selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GalleryView {
    AllPhotos,
    AllVideos,
    Favorites,
    Albums,
    Album(i64),
    RecycleBin,
    Settings,
}

/// Combined gallery query filter.
#[derive(Debug, Clone, Default)]
pub struct MediaFilter {
    pub kind: Option<MediaKind>,
    pub album_id: Option<i64>,
    pub favorites_only: bool,
    pub only_deleted: bool,
    pub excluded_album_paths: Vec<String>,
    pub date_range: DateRange,
    pub search: String,
}

/// Conflict strategy when exporting to a PC folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportConflict {
    Skip,
    Rename,
    Overwrite,
}

/// Export progress update emitted from background IO task.
#[derive(Debug, Clone)]
pub struct ExportProgress {
    pub completed: usize,
    pub total: usize,
    pub current_file: String,
    pub bytes_copied: u64,
}

/// Summary returned when an export finishes or is cancelled.
#[derive(Debug, Clone, Default)]
pub struct ExportResult {
    pub exported: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub destination: PathBuf,
    pub first_error: Option<String>,
}

/// Theme preference persisted in settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    Dark,
    Light,
    System,
}

/// Persisted user settings (`%LOCALAPPDATA%\RustyPhotos\settings.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub cache_dir: PathBuf,
    pub max_cache_mb: u64,
    pub thumb_size_px: f32,
    pub thumb_decode_edge_px: u32,
    pub max_video_probe_mb: u64,
    pub theme: ThemeMode,
    pub sort_order: SortOrder,
    pub first_run_acknowledged: bool,
    pub prefer_adb: bool,
    #[serde(default)]
    pub excluded_all_photos_albums: Vec<String>,
}

impl AppSettings {
    /// Build defaults rooted under the given local app data directory.
    pub fn with_base_dir(base_dir: PathBuf) -> Self {
        Self {
            cache_dir: base_dir.join("cache"),
            max_cache_mb: 1024,
            thumb_size_px: 168.0,
            thumb_decode_edge_px: 256,
            max_video_probe_mb: 150,
            theme: ThemeMode::Dark,
            sort_order: SortOrder::NewestFirst,
            first_run_acknowledged: false,
            prefer_adb: false,
            excluded_all_photos_albums: Vec::new(),
        }
    }
}
