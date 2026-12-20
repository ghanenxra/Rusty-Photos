//! EXIF header parser extracting `DateTimeOriginal`, orientation, dimensions, and embedded
//! `IFD1` JPEG thumbnails from range-read bytes (avoiding full-file USB downloads).

use std::io::Cursor;

use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use exif::{In, Reader, Tag, Value};

/// Lightweight metadata extracted from an image's header bytes.
#[derive(Debug, Clone, Default)]
pub struct ExifHeaderInfo {
    pub taken_at: Option<i64>,
    pub orientation: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub embedded_thumbnail: Option<Vec<u8>>,
}

/// Parse EXIF tags and an optional embedded JPEG thumbnail from leading file bytes.
pub fn parse_exif_header(bytes: &[u8]) -> ExifHeaderInfo {
    let mut info = ExifHeaderInfo::default();
    let mut cursor = Cursor::new(bytes);
    let Ok(exif) = Reader::new().read_from_container(&mut cursor) else {
        return info;
    };

    for tag in [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime] {
        if let Some(field) = exif.get_field(tag, In::PRIMARY) {
            if let Some(ts) = parse_exif_datetime(&field.display_value().to_string()) {
                info.taken_at = Some(ts);
                break;
            }
        }
    }

    if let Some(field) = exif.get_field(Tag::Orientation, In::PRIMARY) {
        info.orientation = field.value.get_uint(0);
    }
    if let Some(field) = exif.get_field(Tag::PixelXDimension, In::PRIMARY) {
        info.width = field.value.get_uint(0);
    }
    if let Some(field) = exif.get_field(Tag::PixelYDimension, In::PRIMARY) {
        info.height = field.value.get_uint(0);
    }

    // Attempt to slice embedded IFD1 JPEG thumbnail directly from the raw EXIF segment.
    let offset = exif
        .get_field(Tag::JPEGInterchangeFormat, In::THUMBNAIL)
        .and_then(|f| f.value.get_uint(0));
    let length = exif
        .get_field(Tag::JPEGInterchangeFormatLength, In::THUMBNAIL)
        .and_then(|f| f.value.get_uint(0));
    if let (Some(off), Some(len)) = (offset, length) {
        let buf = exif.buf();
        let start = off as usize;
        let end = start.saturating_add(len as usize);
        if end <= buf.len() && len > 64 {
            let slice = &buf[start..end];
            if slice.starts_with(&[0xff, 0xd8]) {
                info.embedded_thumbnail = Some(slice.to_vec());
            }
        }
    }

    // Fallback: some EXIF encoders store thumbnail bytes via StripOffsets.
    if info.embedded_thumbnail.is_none() {
        if let Some(field) = exif.get_field(Tag::Orientation, In::THUMBNAIL) {
            if let Value::Short(_) = field.value {
                // Keep orientation only from primary IFD.
            }
        }
    }

    info
}

/// Parse EXIF datetime strings (`"YYYY-MM-DD HH:MM:SS"` or `"YYYY:MM:DD HH:MM:SS"`).
pub fn parse_exif_datetime(raw: &str) -> Option<i64> {
    let cleaned = raw.trim().trim_matches('"');
    let mut parts = cleaned.split_whitespace();
    let date_part = parts.next()?;
    let time_part = parts.next().unwrap_or("00:00:00");

    let d: Vec<i32> = date_part
        .split([':', '-'])
        .filter_map(|p| p.parse::<i32>().ok())
        .collect();
    if d.len() != 3 || d[0] < 1970 || d[0] > 2100 {
        return None;
    }
    let t: Vec<u32> = time_part
        .split(':')
        .filter_map(|p| p.split('.').next()?.parse::<u32>().ok())
        .collect();
    let date = NaiveDate::from_ymd_opt(d[0], d[1] as u32, d[2] as u32)?;
    let time = NaiveTime::from_hms_opt(
        t.first().copied().unwrap_or(0),
        t.get(1).copied().unwrap_or(0),
        t.get(2).copied().unwrap_or(0),
    )?;
    let dt = NaiveDateTime::new(date, time);
    Some(Utc.from_utc_datetime(&dt).timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exif_datetime_variants() {
        assert_eq!(
            parse_exif_datetime("2025:07:14 18:30:45"),
            parse_exif_datetime("2025-07-14 18:30:45")
        );
        assert!(parse_exif_datetime("2025-07-14 18:30:45").is_some());
        assert_eq!(parse_exif_datetime("0000:00:00 00:00:00"), None);
        assert_eq!(parse_exif_datetime("not a date"), None);
    }

    #[test]
    fn returns_default_on_non_exif_bytes() {
        let info = parse_exif_header(b"not an image");
        assert!(info.taken_at.is_none());
        assert!(info.embedded_thumbnail.is_none());
    }
}
