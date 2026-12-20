//! Shared domain types, media classification, localization strings, and the
//! transport-agnostic [`DeviceTransport`] seam for RustyPhotos.

pub mod error;
pub mod format;
pub mod strings;
pub mod transport;
pub mod types;

pub use error::TransportError;
pub use format::{
    classify_extension, classify_mime, derive_album, stable_item_key, MediaFormat,
    SUPPORTED_EXTENSIONS,
};
pub use transport::DeviceTransport;
pub use types::{
    Album, AppSettings, DateRange, DeviceEvent, DeviceId, DeviceInfo, DeviceKind, DeviceState,
    ExportConflict, ExportProgress, ExportResult, GalleryView, IndexProgress, MediaFilter,
    MediaItem, MediaKind, MediaSummary, RemoteEntry, RemoteId, SortOrder, ThemeMode, ThumbPriority,
    ThumbState,
};
