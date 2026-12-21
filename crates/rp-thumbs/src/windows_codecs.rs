//! Windows-native codec helpers using WIC (HEIC/HEIF) and Media Foundation (video poster + duration).
//!
//! Reuses OS codecs so RustyPhotos ships zero bundled proprietary codecs or FFmpeg binaries.
//! Missing Store extensions (for example HEIF Image Extensions) return `ThumbError::CodecUnavailable`
//! so callers degrade cleanly to placeholders.

use std::path::Path;

use crate::cache::ThumbError;

/// Decoded RGBA8 frame from WIC or Media Foundation.
#[derive(Debug, Clone)]
pub struct NativeFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub duration_ms: Option<u32>,
}

/// Decode HEIC/HEIF (or any OS-supported image) from raw bytes via Windows Imaging Component.
pub fn decode_with_wic(bytes: &[u8]) -> Result<NativeFrame, ThumbError> {
    #[cfg(windows)]
    {
        win::decode_wic_bytes(bytes)
    }
    #[cfg(not(windows))]
    {
        let _ = bytes;
        Err(ThumbError::CodecUnavailable(
            "WIC is only available on Windows".to_string(),
        ))
    }
}

/// Extract a video poster frame and duration in milliseconds from a local temporary video file.
pub fn extract_video_poster(path: &Path) -> Result<NativeFrame, ThumbError> {
    #[cfg(windows)]
    {
        win::extract_mf_poster(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err(ThumbError::CodecUnavailable(
            "Media Foundation is only available on Windows".to_string(),
        ))
    }
}

/// Copy a contiguous Media Foundation RGB32 (BGRA) buffer into tightly packed top-down RGBA8.
///
/// Honors row padding (`|stride| >= width * 4`) and flips vertically when `stride < 0`
/// (bottom-up DIB stored starting at row `height - 1`).
pub fn copy_bgra_strided_to_rgba(
    src: &[u8],
    width: u32,
    height: u32,
    stride: i32,
) -> Result<Vec<u8>, ThumbError> {
    if width == 0 || height == 0 {
        return Err(ThumbError::Decode("zero frame dimensions".to_string()));
    }
    let row_bytes = (width as usize)
        .checked_mul(4)
        .ok_or_else(|| ThumbError::Decode("row byte overflow".to_string()))?;
    let abs_stride = stride.unsigned_abs() as usize;
    if abs_stride < row_bytes {
        return Err(ThumbError::Decode(format!(
            "invalid stride {stride} for width {width} (need >= {row_bytes})"
        )));
    }
    let needed_src = abs_stride
        .checked_mul((height as usize).saturating_sub(1))
        .and_then(|v| v.checked_add(row_bytes))
        .ok_or_else(|| ThumbError::Decode("source buffer size overflow".to_string()))?;
    if src.len() < needed_src {
        return Err(ThumbError::Decode(format!(
            "short MF video buffer: got {} bytes, need >= {needed_src} (width={width}, height={height}, stride={stride})",
            src.len()
        )));
    }

    let mut rgba = vec![0u8; row_bytes * (height as usize)];
    let bottom_up = stride < 0;
    for y in 0..(height as usize) {
        let src_row = if bottom_up {
            (height as usize - 1) - y
        } else {
            y
        };
        let s_off = src_row * abs_stride;
        let d_off = y * row_bytes;
        let s_slice = &src[s_off..s_off + row_bytes];
        let d_slice = &mut rgba[d_off..d_off + row_bytes];
        for (px_s, px_d) in s_slice.chunks_exact(4).zip(d_slice.chunks_exact_mut(4)) {
            px_d[0] = px_s[2];
            px_d[1] = px_s[1];
            px_d[2] = px_s[0];
            px_d[3] = 255;
        }
    }
    Ok(rgba)
}

/// Rotate a tightly packed RGBA8 buffer clockwise by 0, 90, 180, or 270 degrees.
pub fn rotate_rgba_cw(rgba: Vec<u8>, width: u32, height: u32, degrees: u32) -> (Vec<u8>, u32, u32) {
    let norm = degrees % 360;
    if norm == 0 {
        return (rgba, width, height);
    }
    let Some(img) = image::RgbaImage::from_raw(width, height, rgba) else {
        return (Vec::new(), 0, 0);
    };
    let rotated = match norm {
        90 => image::DynamicImage::ImageRgba8(img).rotate90().into_rgba8(),
        180 => image::DynamicImage::ImageRgba8(img)
            .rotate180()
            .into_rgba8(),
        270 => image::DynamicImage::ImageRgba8(img)
            .rotate270()
            .into_rgba8(),
        _ => img,
    };
    let (rw, rh) = rotated.dimensions();
    (rotated.into_raw(), rw, rh)
}

#[cfg(windows)]
mod win {
    use std::path::Path;

    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::Media::MediaFoundation::{
        IMF2DBuffer, MFCreateAttributes, MFCreateSourceReaderFromURL, MFMediaType_Video,
        MFShutdown, MFStartup, MFVideoFormat_RGB32, MFSTARTUP_LITE, MF_MT_DEFAULT_STRIDE,
        MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_PD_DURATION,
        MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, PROPVARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    use super::{copy_bgra_strided_to_rgba, rotate_rgba_cw, NativeFrame};
    use crate::cache::ThumbError;

    struct ComScope;
    impl ComScope {
        fn new() -> Self {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            }
            Self
        }
    }
    impl Drop for ComScope {
        fn drop(&mut self) {
            unsafe {
                CoUninitialize();
            }
        }
    }

    pub fn decode_wic_bytes(bytes: &[u8]) -> Result<NativeFrame, ThumbError> {
        let _com = ComScope::new();
        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes.len())
                .map_err(|e| ThumbError::Decode(format!("GlobalAlloc: {e}")))?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err(ThumbError::Decode("GlobalLock failed".to_string()));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr as *mut u8, bytes.len());
            let _ = GlobalUnlock(hmem);

            let stream = CreateStreamOnHGlobal(hmem, true)
                .map_err(|e| ThumbError::Decode(format!("CreateStreamOnHGlobal: {e}")))?;

            let factory: IWICImagingFactory =
                CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| ThumbError::CodecUnavailable(format!("WIC factory: {e}")))?;

            let decoder = factory
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
                .map_err(|e| {
                    ThumbError::CodecUnavailable(format!(
                        "WIC could not decode format (install Microsoft HEIF Image Extensions for HEIC): {e}"
                    ))
                })?;

            let frame = decoder
                .GetFrame(0)
                .map_err(|e| ThumbError::Decode(format!("WIC GetFrame: {e}")))?;
            let mut width = 0u32;
            let mut height = 0u32;
            frame
                .GetSize(&mut width, &mut height)
                .map_err(|e| ThumbError::Decode(format!("WIC GetSize: {e}")))?;

            let converter = factory
                .CreateFormatConverter()
                .map_err(|e| ThumbError::Decode(format!("WIC CreateFormatConverter: {e}")))?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|e| ThumbError::Decode(format!("WIC Initialize: {e}")))?;

            let stride = width
                .checked_mul(4)
                .ok_or_else(|| ThumbError::Decode("image width overflow".to_string()))?;
            let total = (stride as usize)
                .checked_mul(height as usize)
                .ok_or_else(|| ThumbError::Decode("image size overflow".to_string()))?;
            let mut rgba = vec![0u8; total];
            converter
                .CopyPixels(std::ptr::null(), stride, &mut rgba)
                .map_err(|e| {
                    if e.code().0 as u32 == 0xC00D_5212 {
                        ThumbError::CodecUnavailable(
                            "HEIC pixel decoder missing (0xC00D5212): install HEIF Image Extensions and HEVC Video Extensions from the Microsoft Store.".to_string(),
                        )
                    } else {
                        ThumbError::Decode(format!("WIC CopyPixels: {e}"))
                    }
                })?;

            Ok(NativeFrame {
                width,
                height,
                rgba,
                duration_ms: None,
            })
        }
    }

    pub fn extract_mf_poster(path: &Path) -> Result<NativeFrame, ThumbError> {
        let _com = ComScope::new();
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)
                .map_err(|e| ThumbError::CodecUnavailable(format!("MFStartup: {e}")))?;
            let result = extract_mf_inner(path);
            let _ = MFShutdown();
            result
        }
    }

    fn extract_mf_inner(path: &Path) -> Result<NativeFrame, ThumbError> {
        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1)
                .map_err(|e| ThumbError::CodecUnavailable(format!("MFCreateAttributes: {e}")))?;
            let attrs =
                attrs.ok_or_else(|| ThumbError::CodecUnavailable("no MF attrs".to_string()))?;
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);

            let wide: Vec<u16> = path
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let reader =
                MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attrs).map_err(|e| {
                    ThumbError::CodecUnavailable(format!("Media Foundation cannot open video: {e}"))
                })?;

            let duration_ms = reader
                .GetPresentationAttribute(
                    windows::Win32::Media::MediaFoundation::MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                    &MF_PD_DURATION,
                )
                .ok()
                .and_then(|pv: PROPVARIANT| pv.to_string().parse::<u64>().ok())
                .map(|hns| (hns / 10_000).min(u64::from(u32::MAX)) as u32);

            let out_type = windows::Win32::Media::MediaFoundation::MFCreateMediaType()
                .map_err(|e| ThumbError::Decode(format!("MFCreateMediaType: {e}")))?;
            out_type
                .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                .map_err(|e| ThumbError::Decode(format!("MF major type: {e}")))?;
            out_type
                .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
                .map_err(|e| ThumbError::Decode(format!("MF subtype: {e}")))?;
            reader
                .SetCurrentMediaType(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    None,
                    &out_type,
                )
                .map_err(|e| ThumbError::CodecUnavailable(format!("MF RGB32 unsupported: {e}")))?;

            let media_type = reader
                .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
                .map_err(|e| ThumbError::Decode(format!("MF GetCurrentMediaType: {e}")))?;
            let packed = media_type
                .GetUINT64(&windows::Win32::Media::MediaFoundation::MF_MT_FRAME_SIZE)
                .map_err(|e| ThumbError::Decode(format!("MF frame size: {e}")))?;
            let width = (packed >> 32) as u32;
            let height = (packed & 0xffff_ffff) as u32;
            if width == 0 || height == 0 {
                return Err(ThumbError::Decode(
                    "video reported zero frame size".to_string(),
                ));
            }

            let rotation_deg = media_type.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            let default_stride = media_type
                .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                .ok()
                .map(|raw| raw as i32)
                .filter(|&s| s != 0);

            let mut flags = 0u32;
            let mut sample = None;
            reader
                .ReadSample(
                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )
                .map_err(|e| ThumbError::Decode(format!("MF ReadSample: {e}")))?;

            let sample =
                sample.ok_or_else(|| ThumbError::Decode("no video sample decoded".to_string()))?;
            let buffer = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| ThumbError::Decode(format!("MF buffer: {e}")))?;

            let raw_rgba = if let Ok(buf2d) = buffer.cast::<IMF2DBuffer>() {
                let mut scan0 = std::ptr::null_mut();
                let mut pitch: i32 = 0;
                buf2d
                    .Lock2D(&mut scan0, &mut pitch)
                    .map_err(|e| ThumbError::Decode(format!("MF Lock2D: {e}")))?;
                let res = copy_bgra_scan0_to_rgba(scan0, width, height, pitch);
                let _ = buf2d.Unlock2D();
                res?
            } else {
                let mut data_ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                buffer
                    .Lock(&mut data_ptr, None, Some(&mut cur_len))
                    .map_err(|e| ThumbError::Decode(format!("MF lock: {e}")))?;
                let stride = default_stride.unwrap_or_else(|| (cur_len / height) as i32);
                let src = std::slice::from_raw_parts(data_ptr, cur_len as usize);
                let res = copy_bgra_strided_to_rgba(src, width, height, stride);
                let _ = buffer.Unlock();
                res?
            };

            let (rgba, out_w, out_h) = rotate_rgba_cw(raw_rgba, width, height, rotation_deg);
            if out_w == 0 || out_h == 0 {
                return Err(ThumbError::Decode(
                    "failed to rotate video poster frame".to_string(),
                ));
            }

            Ok(NativeFrame {
                width: out_w,
                height: out_h,
                rgba,
                duration_ms,
            })
        }
    }

    unsafe fn copy_bgra_scan0_to_rgba(
        scan0: *const u8,
        width: u32,
        height: u32,
        pitch: i32,
    ) -> Result<Vec<u8>, ThumbError> {
        if scan0.is_null() || width == 0 || height == 0 {
            return Err(ThumbError::Decode("invalid Lock2D buffer".to_string()));
        }
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| ThumbError::Decode("row byte overflow".to_string()))?;
        if (pitch.unsigned_abs() as usize) < row_bytes {
            return Err(ThumbError::Decode(format!(
                "invalid Lock2D pitch {pitch} for width {width}"
            )));
        }
        let mut rgba = vec![0u8; row_bytes * (height as usize)];
        // In IMF2DBuffer::Lock2D, scan0 always points to row 0 (top row), so row y = scan0 + y * pitch
        // even when pitch is negative.
        for y in 0..(height as usize) {
            let row_ptr = unsafe { scan0.offset((y as isize) * (pitch as isize)) };
            let s_slice = unsafe { std::slice::from_raw_parts(row_ptr, row_bytes) };
            let d_slice = &mut rgba[y * row_bytes..(y + 1) * row_bytes];
            for (px_s, px_d) in s_slice.chunks_exact(4).zip(d_slice.chunks_exact_mut(4)) {
                px_d[0] = px_s[2];
                px_d[1] = px_s[1];
                px_d[2] = px_s[0];
                px_d[3] = 255;
            }
        }
        Ok(rgba)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_bgra_handles_padded_positive_stride() {
        // 2x2 image, stride = 12 (8 bytes pixels + 4 bytes padding per row)
        // Row 0: (R=10,G=20,B=30), (R=40,G=50,B=60) + pad
        // Row 1: (R=70,G=80,B=90), (R=11,G=22,B=33) + pad
        let src: Vec<u8> = vec![
            30, 20, 10, 0, 60, 50, 40, 0, 99, 99, 99, 99, 90, 80, 70, 0, 33, 22, 11, 0, 88, 88, 88,
            88,
        ];
        let rgba = copy_bgra_strided_to_rgba(&src, 2, 2, 12).expect("positive padded");
        assert_eq!(
            rgba,
            vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 11, 22, 33, 255]
        );
    }

    #[test]
    fn copy_bgra_flips_negative_padded_stride() {
        // Bottom-up contiguous buffer: memory row 0 is visual bottom row (70,80,90 / 11,22,33).
        let src: Vec<u8> = vec![
            90, 80, 70, 0, 33, 22, 11, 0, 88, 88, 88, 88, 30, 20, 10, 0, 60, 50, 40, 0, 99, 99, 99,
            99,
        ];
        let rgba = copy_bgra_strided_to_rgba(&src, 2, 2, -12).expect("negative padded");
        assert_eq!(
            rgba,
            vec![10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 11, 22, 33, 255]
        );
    }

    #[test]
    fn rotate_rgba_swaps_portrait_dimensions() {
        let src = vec![
            1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255, 5, 0, 0, 255, 6, 0, 0, 255,
        ];
        let (rot, rw, rh) = rotate_rgba_cw(src, 3, 2, 90);
        assert_eq!((rw, rh), (2, 3));
        assert_eq!(rot[0], 4);
    }
}
