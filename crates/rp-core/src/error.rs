//! Typed errors returned across the [`crate::DeviceTransport`] boundary.

use thiserror::Error;

/// Errors produced by a read-only device transport.
#[derive(Debug, Error)]
pub enum TransportError {
    #[error("device is not trusted: {0}")]
    NotTrusted(String),

    #[error("device is locked: {0}")]
    Locked(String),

    #[error("device disconnected")]
    Disconnected,

    #[error("permission denied: {0}")]
    PermissionDenied(String),

    #[error("item not found: {0}")]
    NotFound(String),

    #[error("operation or format not supported: {0}")]
    Unsupported(String),

    #[error("not implemented: {0}")]
    NotImplemented(String),

    #[error("io error: {0}")]
    Io(String),

    #[error("backend error: {0}")]
    Backend(String),
}

impl TransportError {
    /// Whether this error indicates the user must take action on the phone.
    pub fn is_user_action_required(&self) -> bool {
        matches!(
            self,
            Self::NotTrusted(_) | Self::Locked(_) | Self::PermissionDenied(_)
        )
    }

    /// Whether the error indicates the device disappeared mid-operation.
    pub fn is_disconnect(&self) -> bool {
        matches!(self, Self::Disconnected)
    }
}

impl From<std::io::Error> for TransportError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}
