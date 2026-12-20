//! Media format classification, album derivation, and deterministic item keys.

use std::path::Path;

use crate::types::MediaKind;

/// Extensions officially supported in v1.
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "heic", "heif", "mp4", "mov", "3gp", "mkv",
];

/// Specific media format inferred from extension or MIME type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaFormat {
    Jpeg,
    Png,
    Webp,
    Gif,
    Heic,
    Heif,
    Mp4,
    Mov,
    ThreeGp,
    Mkv,
}

impl MediaFormat {
    /// Coarse category (photo or video).
    pub fn kind(self) -> MediaKind {
        match self {
            Self::Jpeg | Self::Png | Self::Webp | Self::Gif | Self::Heic | Self::Heif => {
                MediaKind::Photo
            }
            Self::Mp4 | Self::Mov | Self::ThreeGp | Self::Mkv => MediaKind::Video,
        }
    }

    /// Whether Windows Imaging Component (WIC) is preferred for decoding.
    pub fn requires_wic(self) -> bool {
        matches!(self, Self::Heic | Self::Heif)
    }

    /// Short uppercase label suitable for placeholder badges.
    pub fn badge_label(self) -> &'static str {
        match self {
            Self::Jpeg => "JPG",
            Self::Png => "PNG",
            Self::Webp => "WEBP",
            Self::Gif => "GIF",
            Self::Heic => "HEIC",
            Self::Heif => "HEIF",
            Self::Mp4 => "MP4",
            Self::Mov => "MOV",
            Self::ThreeGp => "3GP",
            Self::Mkv => "MKV",
        }
    }
}

/// Classify a filename or extension string (case-insensitive).
pub fn classify_extension(filename_or_ext: &str) -> Option<MediaFormat> {
    let ext = Path::new(filename_or_ext)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or(filename_or_ext);

    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some(MediaFormat::Jpeg),
        "png" => Some(MediaFormat::Png),
        "webp" => Some(MediaFormat::Webp),
        "gif" => Some(MediaFormat::Gif),
        "heic" => Some(MediaFormat::Heic),
        "heif" => Some(MediaFormat::Heif),
        "mp4" | "m4v" => Some(MediaFormat::Mp4),
        "mov" => Some(MediaFormat::Mov),
        "3gp" | "3gpp" => Some(MediaFormat::ThreeGp),
        "mkv" => Some(MediaFormat::Mkv),
        _ => None,
    }
}

/// Classify a MIME type string (case-insensitive, ignores parameters).
pub fn classify_mime(mime: &str) -> Option<MediaFormat> {
    let base = mime.split(';').next().unwrap_or(mime).trim();
    match base.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => Some(MediaFormat::Jpeg),
        "image/png" => Some(MediaFormat::Png),
        "image/webp" => Some(MediaFormat::Webp),
        "image/gif" => Some(MediaFormat::Gif),
        "image/heic" => Some(MediaFormat::Heic),
        "image/heif" => Some(MediaFormat::Heif),
        "video/mp4" => Some(MediaFormat::Mp4),
        "video/quicktime" => Some(MediaFormat::Mov),
        "video/3gpp" | "video/3gpp2" => Some(MediaFormat::ThreeGp),
        "video/x-matroska" | "video/mkv" => Some(MediaFormat::Mkv),
        _ => None,
    }
}

/// Resolve a media format from MIME type first, then filename extension.
pub fn classify_media(filename: &str, mime: Option<&str>) -> Option<MediaFormat> {
    mime.and_then(classify_mime)
        .or_else(|| classify_extension(filename))
}

/// Derive `(album_name, album_path)` from a device-relative path.
///
/// Examples:
/// - `Internal storage/DCIM/Camera/IMG_001.jpg` -> `("Camera", "Internal storage/DCIM/Camera")`
/// - `DCIM/100APPLE/IMG_0001.HEIC` -> `("100APPLE", "DCIM/100APPLE")`
/// - `IMG_001.jpg` -> `("Root", "")`
pub fn derive_album(device_path: &str) -> (String, String) {
    let normalized = device_path.replace('\\', "/");
    let trimmed = normalized.trim_matches('/');
    match trimmed.rsplit_once('/') {
        Some((parent, _file)) if !parent.is_empty() => {
            let name = parent
                .rsplit_once('/')
                .map(|(_, leaf)| leaf)
                .unwrap_or(parent);
            let display = if name.is_empty() {
                "Root".to_string()
            } else {
                name.to_string()
            };
            (display, parent.to_string())
        }
        _ => ("Root".to_string(), String::new()),
    }
}

/// Compute a deterministic 128-bit hex key from device ID, path, size, and modified timestamp.
///
/// Uses dual independent FNV-1a / splitmix64 mixing lanes so thumbnail cache filenames are
/// stable across runs without adding a crypto crate dependency.
pub fn stable_item_key(device_id: &str, path: &str, size: u64, modified_at: i64) -> String {
    let h1 = mix_lane(device_id, path, size, modified_at, 0xcbf2_9ce4_8422_2325);
    let h2 = mix_lane(
        path,
        device_id,
        modified_at as u64,
        size as i64,
        0x9e37_79b9_7f4a_7c15,
    );
    format!("{h1:016x}{h2:016x}")
}

fn mix_lane(a: &str, b: &str, c: u64, d: i64, seed: u64) -> u64 {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h = seed;
    for byte in a.bytes().chain([0xff]).chain(b.bytes()).chain([0xfe]) {
        h ^= u64::from(byte);
        h = h.wrapping_mul(PRIME);
    }
    for byte in c.to_le_bytes().into_iter().chain(d.to_le_bytes()) {
        h ^= u64::from(byte);
        h = h.wrapping_mul(PRIME);
    }
    // SplitMix64 finalizer for strong avalanche across hex prefix buckets.
    h ^= h >> 30;
    h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ (h >> 31)
}

/// Format a byte count into a compact human-readable label.
pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Format a duration in milliseconds as `M:SS` or `H:MM:SS`.
pub fn format_duration(duration_ms: u32) -> String {
    let total_secs = duration_ms / 1000;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins}:{secs:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn classifies_all_supported_extensions() {
        for ext in SUPPORTED_EXTENSIONS {
            let name = format!("sample.{}", ext.to_ascii_uppercase());
            assert!(
                classify_extension(&name).is_some(),
                "expected {name} to be supported"
            );
        }
        assert_eq!(classify_extension("notes.txt"), None);
        assert_eq!(classify_extension("archive.zip"), None);
        assert_eq!(classify_extension("photo.HEIC"), Some(MediaFormat::Heic));
        assert_eq!(
            classify_media("file.bin", Some("image/jpeg")),
            Some(MediaFormat::Jpeg)
        );
    }

    #[test]
    fn derives_album_names() {
        assert_eq!(
            derive_album("Internal storage/DCIM/Camera/IMG_001.jpg"),
            ("Camera".into(), "Internal storage/DCIM/Camera".into())
        );
        assert_eq!(
            derive_album("DCIM\\100APPLE\\IMG_0001.HEIC"),
            ("100APPLE".into(), "DCIM/100APPLE".into())
        );
        assert_eq!(derive_album("lone.jpg"), ("Root".into(), String::new()));
    }

    #[test]
    fn stable_key_is_deterministic_and_unique() {
        let k1 = stable_item_key("dev-1", "DCIM/Camera/IMG_1.jpg", 1024, 1_700_000_000);
        let k2 = stable_item_key("dev-1", "DCIM/Camera/IMG_1.jpg", 1024, 1_700_000_000);
        let k3 = stable_item_key("dev-1", "DCIM/Camera/IMG_1.jpg", 1025, 1_700_000_000);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3);
        assert_eq!(k1.len(), 32);

        let mut seen = HashSet::with_capacity(10_000);
        for i in 0..10_000u64 {
            let key = stable_item_key(
                "dev-1",
                &format!("DCIM/Camera/IMG_{i}.jpg"),
                i,
                1_700_000_000,
            );
            assert!(seen.insert(key), "collision at {i}");
        }
    }

    #[test]
    fn formats_duration_and_bytes() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(65_000), "1:05");
        assert_eq!(format_duration(3_661_000), "1:01:01");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }
}
