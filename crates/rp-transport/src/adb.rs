//! Optional read-only ADB transport for Android devices with USB debugging enabled.
//!
//! Only read-only invocations are used (`devices -l`, `shell find`, `shell stat`, `exec-out cat`).

use std::ops::Range;
use std::process::Stdio;

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use futures_util::stream;
use rp_core::format::classify_extension;
use rp_core::{
    DeviceEvent, DeviceId, DeviceInfo, DeviceKind, DeviceState, DeviceTransport, RemoteEntry,
    RemoteId, TransportError,
};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command;

/// Check whether `adb` is reachable on `PATH`.
pub fn adb_available() -> bool {
    std::process::Command::new("adb")
        .arg("version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Summary of an attached ADB serial discovered via `adb devices -l`.
#[derive(Debug, Clone)]
pub struct AdbDeviceRecord {
    pub serial: String,
    pub model: String,
    pub authorized: bool,
}

/// Enumerate attached Android devices seen by ADB.
pub async fn list_adb_devices() -> Result<Vec<AdbDeviceRecord>, TransportError> {
    let output = Command::new("adb")
        .args(["devices", "-l"])
        .output()
        .await
        .map_err(|e| TransportError::Backend(format!("adb unavailable: {e}")))?;

    if !output.status.success() {
        return Err(TransportError::Backend(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut records = Vec::new();
    for line in text.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let serial = parts[0].to_string();
        let state = parts[1];
        if state != "device" && state != "unauthorized" {
            continue;
        }
        let model = parts
            .iter()
            .find_map(|p| p.strip_prefix("model:"))
            .unwrap_or("Android Device")
            .replace('_', " ");
        records.push(AdbDeviceRecord {
            serial,
            model,
            authorized: state == "device",
        });
    }
    Ok(records)
}

/// Read-only ADB transport targeting one Android device serial.
#[derive(Debug, Clone)]
pub struct AdbTransport {
    serial: String,
    model: String,
}

impl AdbTransport {
    pub fn new(serial: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            serial: serial.into(),
            model: model.into(),
        }
    }

    fn base_cmd(&self) -> Command {
        let mut cmd = Command::new("adb");
        cmd.args(["-s", &self.serial]);
        cmd
    }
}

#[async_trait]
impl DeviceTransport for AdbTransport {
    async fn connect(&self) -> Result<DeviceInfo, TransportError> {
        let devices = list_adb_devices().await?;
        let found = devices
            .into_iter()
            .find(|d| d.serial == self.serial)
            .ok_or(TransportError::Disconnected)?;
        if !found.authorized {
            return Err(TransportError::NotTrusted(
                "Accept the USB debugging prompt on your Android phone.".to_string(),
            ));
        }
        let name = if found.model == "Android Device" && !self.model.is_empty() {
            self.model.clone()
        } else {
            found.model
        };
        Ok(DeviceInfo {
            id: DeviceId(format!("adb:{}", self.serial)),
            name,
            kind: DeviceKind::Android,
            transport_name: "adb".to_string(),
            supports_favorites: false,
            read_only_note: "Read-only ADB transport (shell find / stat / exec-out cat)."
                .to_string(),
        })
    }

    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>> {
        let serial = self.serial.clone();
        Box::pin(
            stream::once(async move {
                let script = concat!(
                    "for root in /sdcard/DCIM /sdcard/Pictures /sdcard/Movies /sdcard/Download ",
                    "/sdcard/Android/media/com.whatsapp/WhatsApp/Media; do ",
                    "[ -d \"$root\" ] && find \"$root\" -type f ",
                    "! -path '*/.thumbnails/*' -exec stat -c '%s|%Y|%n' {} + 2>/dev/null; ",
                    "done"
                );
                let output = Command::new("adb")
                    .args(["-s", &serial, "shell", script])
                    .output()
                    .await
                    .map_err(|e| TransportError::Io(e.to_string()))?;
                if !output.status.success() && output.stdout.is_empty() {
                    return Err(TransportError::Backend(
                        String::from_utf8_lossy(&output.stderr).trim().to_string(),
                    ));
                }
                let text = String::from_utf8_lossy(&output.stdout);
                let mut entries = Vec::new();
                for line in text.lines() {
                    let mut iter = line.splitn(3, '|');
                    let (Some(size_s), Some(mtime_s), Some(path)) =
                        (iter.next(), iter.next(), iter.next())
                    else {
                        continue;
                    };
                    let Some(fmt) = classify_extension(path) else {
                        continue;
                    };
                    let Ok(size) = size_s.trim().parse::<u64>() else {
                        continue;
                    };
                    let modified_at = mtime_s.trim().parse::<i64>().unwrap_or(0);
                    let clean_path = path.trim().to_string();
                    let filename = clean_path
                        .rsplit('/')
                        .next()
                        .unwrap_or(&clean_path)
                        .to_string();
                    entries.push(Ok(RemoteEntry {
                        remote_id: RemoteId(clean_path.clone()),
                        path: clean_path,
                        filename,
                        mime_type: None,
                        kind: fmt.kind(),
                        size,
                        modified_at,
                        taken_at: None,
                        width: None,
                        height: None,
                        duration_ms: None,
                        is_favorite: false,
                    }));
                }
                Ok::<_, TransportError>(entries)
            })
            .flat_map(|res| match res {
                Ok(list) => stream::iter(list).boxed(),
                Err(err) => stream::once(async move { Err(err) }).boxed(),
            }),
        )
    }

    async fn read_thumbnail(&self, _id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError> {
        Ok(None)
    }

    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError> {
        if range.end <= range.start {
            return Ok(Bytes::new());
        }
        let max_bytes = (range.end - range.start) as usize;
        let mut reader = self.open_stream(id).await?;
        let mut skip = range.start;
        let mut discard = [0u8; 8192];
        while skip > 0 {
            let to_read = (skip as usize).min(discard.len());
            let n = reader.read(&mut discard[..to_read]).await?;
            if n == 0 {
                return Ok(Bytes::new());
            }
            skip -= n as u64;
        }
        let mut buf = Vec::with_capacity(max_bytes.min(131_072));
        let mut chunk = [0u8; 16_384];
        while buf.len() < max_bytes {
            let remaining = (max_bytes - buf.len()).min(chunk.len());
            let n = reader.read(&mut chunk[..remaining]).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Ok(Bytes::from(buf))
    }

    async fn open_stream(
        &self,
        id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError> {
        let escaped = shell_single_quote(&id.0);
        let mut child = self
            .base_cmd()
            .args(["exec-out", &format!("cat -- {escaped}")])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| TransportError::Io(e.to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| TransportError::Backend("adb stdout unavailable".to_string()))?;
        Ok(Box::new(stdout))
    }

    fn events(&self) -> BoxStream<'static, DeviceEvent> {
        Box::pin(stream::once(async {
            DeviceEvent::StateChanged(DeviceState::Ready)
        }))
    }
}

fn shell_single_quote(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    out.push('\'');
    for ch in input.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

use futures_util::StreamExt;
