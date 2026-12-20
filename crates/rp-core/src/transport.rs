//! The transport-agnostic seam shared by the indexer, thumbnailer, and GUI.

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use tokio::io::AsyncRead;

use crate::error::TransportError;
use crate::types::{DeviceEvent, DeviceInfo, RemoteEntry, RemoteId};

/// Read-only interface to any photo-bearing device (USB MTP, ADB, iPhone, mock, or future LAN).
#[async_trait]
pub trait DeviceTransport: Send + Sync {
    /// Open or verify the read-only session and return device metadata.
    async fn connect(&self) -> Result<DeviceInfo, TransportError>;

    /// Stream media entries discovered across accessible folders.
    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>>;

    /// Fetch a device-provided embedded thumbnail when available, avoiding full downloads.
    async fn read_thumbnail(&self, id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError>;

    /// Read a byte range from a remote media object (used for EXIF header probing).
    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError>;

    /// Open a sequential read-only stream for full-size viewing, thumbnail fallback, or export.
    async fn open_stream(
        &self,
        id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError>;

    /// Subscribe to live connection/state events emitted by the transport.
    fn events(&self) -> BoxStream<'static, DeviceEvent>;

    /// Permanently delete a media object from the connected device.
    ///
    /// Callers MUST gate this behind explicit user confirmation inside the Recycle Bin.
    /// Normal browsing and scanning sessions remain strictly read-only.
    async fn delete_media(&self, _id: &RemoteId) -> Result<(), TransportError> {
        Err(TransportError::Unsupported(
            "Permanent delete on device is not supported by this transport.".to_string(),
        ))
    }
}
