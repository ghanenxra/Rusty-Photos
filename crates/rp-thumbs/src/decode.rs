//! Image decoding, EXIF orientation normalization, SIMD downscaling, and JPEG encoding.

use std::io::Cursor;

use fast_image_resize::images::Image as FirImage;
use fast_image_resize::{PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, GenericImageView, ImageFormat};

use crate::cache::ThumbError;

/// Decoded RGBA8 pixel buffer ready for GPU texture upload.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub source_width: u32,
    pub source_height: u32,
}

/// Decode encoded image bytes (JPEG/PNG/WebP/GIF), apply EXIF orientation, and resize down so
/// the longest edge is at most `max_edge`.
pub fn decode_bytes_to_rgba(
    bytes: &[u8],
    orientation: Option<u32>,
    max_edge: u32,
) -> Result<DecodedImage, ThumbError> {
    let mut img = image::load_from_memory(bytes).map_err(|e| ThumbError::Decode(e.to_string()))?;
    img = apply_exif_orientation(img, orientation);
    let (source_width, source_height) = img.dimensions();
    resize_dynamic_to_rgba(img, source_width, source_height, max_edge)
}

/// Resize an already-decoded RGBA8 buffer (e.g. from Windows WIC or Media Foundation) to fit `max_edge`.
pub fn resize_rgba_to_jpeg(
    src_rgba: Vec<u8>,
    src_w: u32,
    src_h: u32,
    max_edge: u32,
    quality: u8,
) -> Result<(Vec<u8>, u32, u32), ThumbError> {
    let img = image::RgbaImage::from_raw(src_w, src_h, src_rgba)
        .ok_or_else(|| ThumbError::Decode("invalid RGBA buffer dimensions".to_string()))?;
    let decoded = resize_dynamic_to_rgba(DynamicImage::ImageRgba8(img), src_w, src_h, max_edge)?;
    let jpeg = encode_rgba_as_jpeg(&decoded, quality)?;
    Ok((jpeg, src_w, src_h))
}

/// Decode bytes, apply EXIF orientation, downscale via `fast_image_resize`, and encode JPEG.
pub fn decode_and_resize_to_jpeg(
    bytes: &[u8],
    orientation: Option<u32>,
    max_edge: u32,
    quality: u8,
) -> Result<(Vec<u8>, u32, u32), ThumbError> {
    let decoded = decode_bytes_to_rgba(bytes, orientation, max_edge)?;
    let jpeg = encode_rgba_as_jpeg(&decoded, quality)?;
    Ok((jpeg, decoded.source_width, decoded.source_height))
}

/// Encode an RGBA8 buffer to JPEG by dropping the alpha channel onto dark neutral RGB.
pub fn encode_rgba_as_jpeg(img: &DecodedImage, quality: u8) -> Result<Vec<u8>, ThumbError> {
    let mut rgb = Vec::with_capacity((img.width as usize) * (img.height as usize) * 3);
    for px in img.rgba.chunks_exact(4) {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, quality.clamp(40, 95));
    encoder
        .encode(&rgb, img.width, img.height, image::ExtendedColorType::Rgb8)
        .map_err(|e| ThumbError::Decode(e.to_string()))?;
    Ok(out)
}

/// Detect whether raw bytes look like JPEG/PNG/WebP/GIF before handing to `image`.
pub fn guess_format_supported(bytes: &[u8]) -> bool {
    matches!(
        image::guess_format(bytes),
        Ok(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Gif)
    )
}

/// Convert an in-memory buffer into a fast resized RGBA buffer.
fn resize_dynamic_to_rgba(
    img: DynamicImage,
    source_width: u32,
    source_height: u32,
    max_edge: u32,
) -> Result<DecodedImage, ThumbError> {
    let max_edge = max_edge.max(16);
    let src_w = img.width().max(1);
    let src_h = img.height().max(1);
    let longest = src_w.max(src_h);
    let src_rgba = img.into_rgba8().into_raw();

    if longest <= max_edge {
        return Ok(DecodedImage {
            width: src_w,
            height: src_h,
            rgba: src_rgba,
            source_width,
            source_height,
        });
    }

    let scale = (max_edge as f32) / (longest as f32);
    let dst_w = ((src_w as f32 * scale).round() as u32).max(1);
    let dst_h = ((src_h as f32 * scale).round() as u32).max(1);

    let src_fir = FirImage::from_vec_u8(src_w, src_h, src_rgba, PixelType::U8x4)
        .map_err(|e| ThumbError::Decode(e.to_string()))?;
    let mut dst_fir = FirImage::new(dst_w, dst_h, PixelType::U8x4);
    let mut resizer = Resizer::new();
    let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(
        fast_image_resize::FilterType::Bilinear,
    ));
    resizer
        .resize(&src_fir, &mut dst_fir, &options)
        .map_err(|e| ThumbError::Decode(e.to_string()))?;

    Ok(DecodedImage {
        width: dst_w,
        height: dst_h,
        rgba: dst_fir.into_vec(),
        source_width,
        source_height,
    })
}

fn apply_exif_orientation(img: DynamicImage, orientation: Option<u32>) -> DynamicImage {
    match orientation {
        Some(2) => img.fliph(),
        Some(3) => img.rotate180(),
        Some(4) => img.flipv(),
        Some(5) => img.rotate90().fliph(),
        Some(6) => img.rotate90(),
        Some(7) => img.rotate270().fliph(),
        Some(8) => img.rotate270(),
        _ => img,
    }
}

/// Encode a solid test image to PNG bytes (shared by unit tests).
pub fn encode_solid_png_for_test(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut buf = Vec::new();
    let img = image::RgbImage::from_pixel(w, h, image::Rgb(rgb));
    let _ = img.write_to(&mut Cursor::new(&mut buf), ImageFormat::Png);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resizes_large_image_and_roundtrips_jpeg() {
        let png = encode_solid_png_for_test(800, 400, [40, 120, 200]);
        let (jpeg, sw, sh) = decode_and_resize_to_jpeg(&png, None, 200, 82).expect("resize");
        assert_eq!((sw, sh), (800, 400));
        assert!(jpeg.starts_with(&[0xff, 0xd8]));

        let back = decode_bytes_to_rgba(&jpeg, None, 512).expect("decode back");
        assert_eq!(back.width, 200);
        assert_eq!(back.height, 100);
    }

    #[test]
    fn orientation_6_swaps_dimensions() {
        let png = encode_solid_png_for_test(120, 80, [10, 20, 30]);
        let out = decode_bytes_to_rgba(&png, Some(6), 256).expect("rotate");
        assert_eq!((out.width, out.height), (80, 120));
    }
}
