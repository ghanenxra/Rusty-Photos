//! iPhone read-only transport backend.
//!
//! On Windows, installing Apple Devices (Microsoft Store) or iTunes provides Apple Mobile
//! Device Support drivers that expose the iPhone `DCIM/` folder through Windows Portable Devices
//! (WPD). [`IosTransport`] wraps the read-only WPD backend while explicitly surfacing iOS USB
//! limitations (`DCIM` only, no Favorites/user albums, HEIC + Live Photo quirks).
//!
//! A future `libimobiledevice` AFC adapter can be placed behind this same type without changing
//! callers.

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use rp_core::{
    DeviceEvent, DeviceInfo, DeviceKind, DeviceTransport, RemoteEntry, RemoteId, TransportError,
};
use tokio::io::AsyncRead;

use crate::mtp_wpd::WpdTransport;

/// iPhone transport backed by Windows WPD (via Apple Mobile Device Support).
#[derive(Debug, Clone)]
pub struct IosTransport {
    inner: WpdTransport,
}

impl IosTransport {
    pub fn new(wpd_device_id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            inner: WpdTransport::new(wpd_device_id, display_name, DeviceKind::Iphone),
        }
    }
}

#[async_trait]
impl DeviceTransport for IosTransport {
    async fn connect(&self) -> Result<DeviceInfo, TransportError> {
        let mut info = self.inner.connect().await?;
        info.kind = DeviceKind::Iphone;
        info.transport_name = "ios-wpd".to_string();
        info.supports_favorites = false;
        info.read_only_note =
            "Read-only iPhone DCIM view. User albums and Favorites are not exposed over USB."
                .to_string();
        Ok(info)
    }

    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>> {
        self.inner.list_media()
    }

    async fn read_thumbnail(&self, id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError> {
        self.inner.read_thumbnail(id).await
    }

    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError> {
        self.inner.read_range(id, range).await
    }

    async fn open_stream(
        &self,
        id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError> {
        self.inner.open_stream(id).await
    }

    fn events(&self) -> BoxStream<'static, DeviceEvent> {
        self.inner.events()
    }
}
