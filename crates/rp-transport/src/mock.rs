//! Synthetic read-only transport for testing, demos, and 100,000-item stress benchmarks.

use std::io::Cursor;
use std::ops::Range;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use futures_core::stream::BoxStream;
use futures_util::stream;
use rp_core::{
    DeviceEvent, DeviceId, DeviceInfo, DeviceKind, DeviceState, DeviceTransport, MediaKind,
    RemoteEntry, RemoteId, TransportError,
};
use tokio::io::AsyncRead;

const ALBUMS: &[&str] = &[
    "Internal storage/DCIM/Camera",
    "Internal storage/Pictures/Screenshots",
    "Internal storage/Android/media/com.whatsapp/WhatsApp/Media/WhatsApp Images",
    "Internal storage/Download",
    "Internal storage/DCIM/Restored",
    "Internal storage/Movies/Trips",
];

/// In-memory synthetic device producing deterministic media items and valid PNG previews.
#[derive(Debug, Clone)]
pub struct MockTransport {
    info: DeviceInfo,
    entries: Arc<Mutex<Vec<RemoteEntry>>>,
}

impl MockTransport {
    /// Build a synthetic dataset of `count` mixed photos and videos spread over ~2 years.
    pub fn synthetic(count: usize) -> Self {
        let base_ts: i64 = 1_766_000_000;
        let mut entries = Vec::with_capacity(count);
        for i in 0..count {
            let album = ALBUMS[i % ALBUMS.len()];
            let is_video = i % 9 == 0;
            let (ext, mime, kind, duration_ms, size) = if is_video {
                (
                    if i % 18 == 0 { "mov" } else { "mp4" },
                    if i % 18 == 0 {
                        "video/quicktime"
                    } else {
                        "video/mp4"
                    },
                    MediaKind::Video,
                    Some(((i % 240) as u32 + 5) * 1000),
                    4_000_000 + ((i % 40) as u64) * 1_500_000,
                )
            } else {
                let (ext, mime) = match i % 5 {
                    0 => ("jpg", "image/jpeg"),
                    1 => ("png", "image/png"),
                    2 => ("webp", "image/webp"),
                    3 => ("heic", "image/heic"),
                    _ => ("jpg", "image/jpeg"),
                };
                (
                    ext,
                    mime,
                    MediaKind::Photo,
                    None,
                    650_000 + ((i % 30) as u64) * 180_000,
                )
            };
            let prefix = if is_video { "VID" } else { "IMG" };
            let filename = format!("{prefix}_{i:06}.{ext}");
            let path = format!("{album}/{filename}");
            let ts = base_ts - (i as i64) * 900;
            entries.push(RemoteEntry {
                remote_id: RemoteId(format!("mock-{i}")),
                path,
                filename,
                mime_type: Some(mime.to_string()),
                kind,
                size,
                modified_at: ts,
                taken_at: Some(ts),
                width: Some(if is_video { 1920 } else { 4032 }),
                height: Some(if is_video { 1080 } else { 3024 }),
                duration_ms,
                is_favorite: i % 23 == 0,
            });
        }

        Self {
            info: DeviceInfo {
                id: DeviceId("mock-phone-001".to_string()),
                name: format!("Demo Phone ({count} items)"),
                kind: DeviceKind::Mock,
                transport_name: "mock".to_string(),
                supports_favorites: true,
                read_only_note: "Synthetic demo library (no phone connected).".to_string(),
            },
            entries: Arc::new(Mutex::new(entries)),
        }
    }

    /// Construct a mock transport from an explicit entry list (used by unit tests).
    pub fn from_entries(device_id: impl Into<String>, entries: Vec<RemoteEntry>) -> Self {
        Self {
            info: DeviceInfo {
                id: DeviceId(device_id.into()),
                name: "Test Device".to_string(),
                kind: DeviceKind::Mock,
                transport_name: "mock".to_string(),
                supports_favorites: true,
                read_only_note: "Test transport".to_string(),
            },
            entries: Arc::new(Mutex::new(entries)),
        }
    }

    /// Parse numeric seed from a mock remote ID.
    fn seed_for(id: &RemoteId) -> u64 {
        id.0.strip_prefix("mock-")
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or_else(|| {
                id.0.bytes().fold(0u64, |acc, b| {
                    acc.wrapping_mul(31).wrapping_add(u64::from(b))
                })
            })
    }
}

#[async_trait]
impl DeviceTransport for MockTransport {
    async fn connect(&self) -> Result<DeviceInfo, TransportError> {
        Ok(self.info.clone())
    }

    fn list_media(&self) -> BoxStream<'_, Result<RemoteEntry, TransportError>> {
        let snapshot: Vec<Result<RemoteEntry, TransportError>> = self
            .entries
            .lock()
            .map(|g| g.iter().cloned().map(Ok).collect())
            .unwrap_or_default();
        Box::pin(stream::iter(snapshot))
    }

    async fn read_thumbnail(&self, id: &RemoteId) -> Result<Option<Vec<u8>>, TransportError> {
        let seed = Self::seed_for(id);
        Ok(Some(render_gradient_png(160, 120, seed)))
    }

    async fn read_range(&self, id: &RemoteId, range: Range<u64>) -> Result<Bytes, TransportError> {
        let png = render_gradient_png(320, 240, Self::seed_for(id));
        let start = (range.start as usize).min(png.len());
        let end = (range.end as usize).min(png.len());
        Ok(Bytes::copy_from_slice(&png[start..end]))
    }

    async fn open_stream(
        &self,
        id: &RemoteId,
    ) -> Result<Box<dyn AsyncRead + Send + Unpin>, TransportError> {
        let png = render_gradient_png(640, 480, Self::seed_for(id));
        Ok(Box::new(Cursor::new(png)))
    }

    fn events(&self) -> BoxStream<'static, DeviceEvent> {
        Box::pin(stream::once(async {
            DeviceEvent::StateChanged(DeviceState::Ready)
        }))
    }

    async fn delete_media(&self, id: &RemoteId) -> Result<(), TransportError> {
        let mut guard = self
            .entries
            .lock()
            .map_err(|_| TransportError::Backend("mock lock poisoned".to_string()))?;
        let before = guard.len();
        guard.retain(|e| e.remote_id != *id);
        if guard.len() == before {
            Err(TransportError::NotFound(id.0.clone()))
        } else {
            Ok(())
        }
    }
}

/// Pure-Rust uncompressed RGB PNG generator (zero external codec dependencies).
fn render_gradient_png(width: u32, height: u32, seed: u64) -> Vec<u8> {
    let palette = [
        ([34u8, 62, 108], [218u8, 146, 98]),
        ([28, 79, 76], [164, 212, 189]),
        ([58, 44, 86], [207, 134, 152]),
        ([45, 55, 72], [116, 169, 207]),
        ([74, 58, 36], [229, 198, 133]),
        ([38, 64, 48], [134, 179, 120]),
    ];
    let (c1, c2) = palette[(seed as usize) % palette.len()];
    let horizon = ((height as f32) * (0.48 + ((seed % 20) as f32) * 0.012)) as u32;
    let sun_x = ((seed.wrapping_mul(37) % u64::from(width.max(1))) as i32)
        .clamp((width / 6) as i32, (width * 5 / 6) as i32);
    let sun_y = (horizon as i32) - (height as i32 / 7);
    let sun_r2 = ((width.min(height) / 9) as i32).pow(2);

    let row_bytes = 1 + width as usize * 3;
    let mut raw = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height {
        raw.push(0); // filter type 0 (None)
        let ty = y as f32 / (height.max(1) as f32);
        for x in 0..width {
            let tx = x as f32 / (width.max(1) as f32);
            let mut r = lerp(c1[0], c2[0], ty * 0.8 + tx * 0.2);
            let mut g = lerp(c1[1], c2[1], ty * 0.85 + tx * 0.15);
            let mut b = lerp(c1[2], c2[2], ty * 0.75 + tx * 0.25);

            // Subtle horizon silhouette ridge so each mock tile looks photographic.
            let ridge_offset = (((x as f32 * 0.045 + seed as f32 * 1.7).sin() * 10.0)
                + ((x as f32 * 0.11 + seed as f32).cos() * 4.0))
                as i32;
            if y as i32 > horizon as i32 + ridge_offset {
                r = (r as f32 * 0.42) as u8;
                g = (g as f32 * 0.46) as u8;
                b = (b as f32 * 0.54) as u8;
            } else {
                let dx = x as i32 - sun_x;
                let dy = y as i32 - sun_y;
                if dx * dx + dy * dy <= sun_r2 {
                    r = r.saturating_add(75);
                    g = g.saturating_add(68);
                    b = b.saturating_add(45);
                }
            }
            raw.extend_from_slice(&[r, g, b]);
        }
    }

    encode_stored_png(width, height, &raw)
}

fn lerp(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t).round() as u8
}

fn encode_stored_png(width: u32, height: u32, scanlines: &[u8]) -> Vec<u8> {
    let mut zlib = Vec::with_capacity(scanlines.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]); // zlib header (no compression preset)
    let chunks: Vec<&[u8]> = scanlines.chunks(65_535).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(u8::from(is_last));
        let len = chunk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(scanlines).to_be_bytes());

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8-bit RGB, no interlace
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = 0xffff_ffffu32;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[tokio::test]
    async fn mock_generates_valid_png_and_entries() {
        let transport = MockTransport::synthetic(12);
        let info = transport.connect().await.expect("connect");
        assert_eq!(info.kind, DeviceKind::Mock);
        let entries: Vec<_> = transport.list_media().collect().await;
        assert_eq!(entries.len(), 12);
        let thumb = transport
            .read_thumbnail(&RemoteId("mock-0".into()))
            .await
            .expect("thumb")
            .expect("present");
        assert!(thumb.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
