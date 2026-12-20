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

#[cfg(windows)]
mod win {
    use std::path::Path;

    use windows::core::PCWSTR;
    use windows::Win32::Foundation::GlobalFree;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::Media::MediaFoundation::{
        MFCreateAttributes, MFCreateSourceReaderFromURL, MFMediaType_Video, MFShutdown, MFStartup,
        MFVideoFormat_RGB32, MFSTARTUP_LITE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
        MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION,
    };
    use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, PROPVARIANT};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    use super::NativeFrame;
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

            let mut data_ptr = std::ptr::null_mut();
            let mut cur_len = 0u32;
            buffer
                .Lock(&mut data_ptr, None, Some(&mut cur_len))
                .map_err(|e| ThumbError::Decode(format!("MF lock: {e}")))?;

            let pixel_count = (width as usize) * (height as usize);
            let needed = pixel_count * 4;
            let mut rgba = vec![0u8; needed];
            let src = std::slice::from_raw_parts(data_ptr, cur_len as usize);
            let copy_px = (src.len() / 4).min(pixel_count);
            for i in 0..copy_px {
                // Convert BGRA (MF RGB32) -> RGBA.
                rgba[i * 4] = src[i * 4 + 2];
                rgba[i * 4 + 1] = src[i * 4 + 1];
                rgba[i * 4 + 2] = src[i * 4];
                rgba[i * 4 + 3] = 255;
            }
            let _ = buffer.Unlock();

            Ok(NativeFrame {
                width,
                height,
                rgba,
                duration_ms,
            })
        }
    }
}
