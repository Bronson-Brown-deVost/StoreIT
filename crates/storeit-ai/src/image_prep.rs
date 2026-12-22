//! Prepare uploaded images for the vision model.
//!
//! Oversized uploads exceed the model's per-image limits, which makes the
//! Claude CLI attempt a shell-based resize. Since we only grant it the `Read`
//! tool, that resize is denied and the CLI exhausts its turn budget and fails.
//! Downscaling here keeps Claude on the Read-only happy path and also cuts
//! token cost and latency.

use std::io::Cursor;

use image::{ImageDecoder, ImageReader};

/// Longest-edge pixel budget. Claude downsizes images whose long edge exceeds
/// ~1568px anyway, so this loses no useful detail while staying comfortably
/// within the model's limits.
const MAX_DIM: u32 = 1568;

/// Downscale an image so its longest edge is at most [`MAX_DIM`], re-encoding as
/// WebP and applying EXIF orientation. Returns `(bytes, mime_type)`.
///
/// If the image is already within bounds, or cannot be decoded (e.g. an
/// unsupported format such as HEIC), the original bytes and mime type are
/// returned unchanged so identification still proceeds best-effort.
pub fn downscale_for_model(data: &[u8], mime_type: &str) -> (Vec<u8>, String) {
    match try_downscale(data) {
        Some(bytes) => (bytes, "image/webp".to_string()),
        None => (data.to_vec(), mime_type.to_string()),
    }
}

fn try_downscale(data: &[u8]) -> Option<Vec<u8>> {
    // Peek at EXIF orientation first (the decoder is consumed when read).
    let orientation = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()
        .and_then(|mut dec| dec.orientation().ok());

    let mut img = ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;

    // Already small enough — leave the original bytes untouched.
    if img.width() <= MAX_DIM && img.height() <= MAX_DIM {
        return None;
    }

    if let Some(orient) = orientation {
        img.apply_orientation(orient);
    }
    img = img.thumbnail(MAX_DIM, MAX_DIM);

    let encoder = webp::Encoder::from_image(&img).ok()?;
    Some(encoder.encode(80.0).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_of(w: u32, h: u32) -> Vec<u8> {
        let img = image::DynamicImage::ImageRgb8(image::RgbImage::new(w, h));
        let mut buf = Vec::new();
        img.write_to(&mut Cursor::new(&mut buf), image::ImageFormat::Png)
            .unwrap();
        buf
    }

    #[test]
    fn undecodable_input_returns_original() {
        let (bytes, mime) = downscale_for_model(b"not an image", "image/jpeg");
        assert_eq!(bytes, b"not an image".to_vec());
        assert_eq!(mime, "image/jpeg");
    }

    #[test]
    fn small_image_left_untouched() {
        let png = png_of(100, 100);
        let (bytes, mime) = downscale_for_model(&png, "image/png");
        assert_eq!(bytes, png);
        assert_eq!(mime, "image/png");
    }

    #[test]
    fn large_image_downscaled_to_webp_within_cap() {
        let png = png_of(2000, 1600);
        let (bytes, mime) = downscale_for_model(&png, "image/png");
        assert_eq!(mime, "image/webp");
        let out = ImageReader::new(Cursor::new(&bytes))
            .with_guessed_format()
            .unwrap()
            .decode()
            .unwrap();
        assert!(out.width() <= MAX_DIM && out.height() <= MAX_DIM);
        assert!(out.width() == MAX_DIM || out.height() == MAX_DIM);
    }
}
