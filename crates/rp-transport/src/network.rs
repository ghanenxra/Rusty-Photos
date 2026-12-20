//! Future LAN/Wi-Fi transport stub (M8).
//!
//! Design notes (see `docs/ARCHITECTURE.md` section 8):
//! - Discovery: mDNS (`_rustyphotos._tcp.local`)
//! - Pairing: QR code or 6-digit PIN from a phone companion app
//! - Security: TLS 1.3 with pinned peer certificate stored in Windows Credential Manager
//! - Wire endpoints mirror `DeviceTransport`: `/v1/info`, `/v1/media`, `/v1/thumb/{id}`,
//!   `/v1/file/{id}` (HTTP Range), `/v1/events`.

use std::ops::Range;

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use futures_util::stream;
use rp_core::{DeviceEvent, DeviceInfo, DeviceTransport, RemoteEntry, RemoteId, TransportError};
use tokio::io::AsyncRead;

/// Placeholder transport that compiles cleanly and returns `NotImplemented` in v1.
#[derive(Debug, Clone)]
pub struct NetworkTransport {
    endpoint: String,
}

impl NetworkTransport {
    /// Construct a stub handle for a future LAN endpoint (no network IO occurs in v1).
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }
}

#[async_trait]
impl DeviceTransport for NetworkTransport {
    async fn connect(&self) -> Result<DeviceInfo, TransportError> {
        Err(TransportError::NotImplemented(format!(
            "NetworkTransport ({}) is planned for M8; v1 is USB-only",
            self.endpoint
        )))
    }

    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>> {
        Box::pin(stream::once(async {
            Err(TransportError::NotImplemented(
                "NetworkTransport is not implemented in v1".to_string(),
            ))
        }))
    }

    async fn read_thumbnail(&self, _id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError> {
        Err(TransportError::NotImplemented(
            "NetworkTransport is not implemented in v1".to_string(),
        ))
    }

    async fn read_range(
        &self,
        _id: &RemoteId,
        _range: Range<u64>,
    ) -> Result<Bytes, TransportError> {
        Err(TransportError::NotImplemented(
            "NetworkTransport is not implemented in v1".to_string(),
        ))
    }

    async fn open_stream(
        &self,
        _id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError> {
        Err(TransportError::NotImplemented(
            "NetworkTransport is not implemented in v1".to_string(),
        ))
    }

    fn events(&self) -> BoxStream<'static, DeviceEvent> {
        Box::pin(stream::empty())
    }
}
