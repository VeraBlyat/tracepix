//! Photo loading: JPEG / PNG / WebP, EXIF orientation, alpha flattened onto white, resizing.

use std::io::Cursor;
use std::path::Path;

use anyhow::{Context, Result};
use image::{DynamicImage, GrayImage, ImageDecoder, ImageReader, RgbImage, imageops::FilterType};

/// Load a photo from disk (orientation applied, alpha composited over white).
pub fn load(path: &Path) -> Result<RgbImage> {
    let bytes = std::fs::read(path).with_context(|| format!("Couldn't read {}", path.display()))?;
    decode(&bytes)
}

pub fn decode(bytes: &[u8]) -> Result<RgbImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    match reader.format() {
        Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP) => {}
        _ => anyhow::bail!("Unsupported image format. Please use a JPEG, PNG or WebP photo."),
    }
    let mut decoder = reader.into_decoder().context("This image file looks damaged")?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).context("This image file looks damaged")?;
    img.apply_orientation(orientation);
    Ok(flatten_on_white(img))
}

/// Composite any transparency over white and drop alpha.
pub fn flatten_on_white(img: DynamicImage) -> RgbImage {
    if !img.color().has_alpha() {
        return img.into_rgb8();
    }
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut out = RgbImage::new(w, h);
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let a = p.0[3] as u32;
        for c in 0..3 {
            o.0[c] = ((p.0[c] as u32 * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    out
}

/// Downscale so the long side is at most `long` (never upscales).
pub fn fit_long_side(img: &RgbImage, long: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    if w.max(h) <= long {
        return img.clone();
    }
    let s = long as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * s).round() as u32).max(1), ((h as f64 * s).round() as u32).max(1));
    image::imageops::resize(img, nw, nh, FilterType::CatmullRom)
}

pub fn resize_rgb(img: &RgbImage, w: u32, h: u32) -> RgbImage {
    if img.dimensions() == (w, h) {
        return img.clone();
    }
    image::imageops::resize(img, w, h, FilterType::CatmullRom)
}

pub fn resize_gray(img: &GrayImage, w: u32, h: u32) -> GrayImage {
    if img.dimensions() == (w, h) {
        return img.clone();
    }
    image::imageops::resize(img, w, h, FilterType::Triangle)
}

/// Generation size: long side `long` (multiple of 64), short side keeps the aspect ratio
/// rounded to a multiple of 64 (min 256).
pub fn gen_size(w: u32, h: u32, long: u32) -> (u32, u32) {
    let long = ((long.max(256) + 32) / 64 * 64).max(256);
    let short = |a: u32, b: u32| -> u32 {
        let v = long as f64 * a as f64 / b as f64;
        (((v / 64.0).round() as u32) * 64).clamp(256, long)
    };
    if w >= h { (long, short(h, w)) } else { (short(w, h), long) }
}

pub fn png_bytes(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    img.write_to(&mut Cursor::new(&mut out), image::ImageFormat::Png)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, Rgba, RgbaImage};

    /// A JPEG with an EXIF APP1 segment carrying `orientation`.
    fn jpeg_with_orientation(img: &RgbImage, orientation: u16) -> Vec<u8> {
        let mut jpg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, 95).encode_image(img).unwrap();
        // TIFF (little endian) with one IFD entry: 0x0112 SHORT 1 value
        let mut tiff = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0];
        tiff.extend_from_slice(&0x0112u16.to_le_bytes());
        tiff.extend_from_slice(&3u16.to_le_bytes());
        tiff.extend_from_slice(&1u32.to_le_bytes());
        tiff.extend_from_slice(&orientation.to_le_bytes());
        tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut seg = vec![0xFF, 0xE1];
        seg.extend_from_slice(&((app1.len() + 2) as u16).to_be_bytes());
        seg.extend(app1);
        let mut out = jpg[..2].to_vec();
        out.extend(seg);
        out.extend_from_slice(&jpg[2..]);
        out
    }

    fn red_left_blue_right() -> RgbImage {
        RgbImage::from_fn(32, 16, |x, _| if x < 16 { Rgb([220, 20, 20]) } else { Rgb([20, 20, 220]) })
    }

    fn is_red(p: &Rgb<u8>) -> bool {
        p.0[0] > 150 && p.0[2] < 100
    }
    fn is_blue(p: &Rgb<u8>) -> bool {
        p.0[2] > 150 && p.0[0] < 100
    }

    #[test]
    fn exif_orientation_rotate_90_cw() {
        let bytes = jpeg_with_orientation(&red_left_blue_right(), 6);
        let img = decode(&bytes).unwrap();
        assert_eq!(img.dimensions(), (16, 32));
        // rotating clockwise moves the left half to the top
        assert!(is_red(img.get_pixel(8, 4)), "{:?}", img.get_pixel(8, 4));
        assert!(is_blue(img.get_pixel(8, 28)));
    }

    #[test]
    fn exif_orientation_rotate_180_and_identity() {
        let img = decode(&jpeg_with_orientation(&red_left_blue_right(), 3)).unwrap();
        assert_eq!(img.dimensions(), (32, 16));
        assert!(is_blue(img.get_pixel(4, 8)));
        let img = decode(&jpeg_with_orientation(&red_left_blue_right(), 1)).unwrap();
        assert!(is_red(img.get_pixel(4, 8)));
        let img = decode(&jpeg_with_orientation(&red_left_blue_right(), 8)).unwrap();
        assert_eq!(img.dimensions(), (16, 32));
        assert!(is_blue(img.get_pixel(8, 4)));
    }

    #[test]
    fn alpha_is_flattened_onto_white() {
        let mut rgba = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        rgba.put_pixel(1, 1, Rgba([0, 0, 0, 255]));
        rgba.put_pixel(2, 2, Rgba([0, 0, 0, 128]));
        let png = png_bytes(&DynamicImage::ImageRgba8(rgba)).unwrap();
        let img = decode(&png).unwrap();
        assert_eq!(img.get_pixel(0, 0), &Rgb([255, 255, 255]));
        assert_eq!(img.get_pixel(1, 1), &Rgb([0, 0, 0]));
        assert!((img.get_pixel(2, 2).0[0] as i32 - 127).abs() <= 1);
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode(b"definitely not an image").is_err());
    }

    #[test]
    fn generation_size() {
        assert_eq!(gen_size(4000, 3000, 768), (768, 576));
        assert_eq!(gen_size(3000, 4000, 768), (576, 768));
        assert_eq!(gen_size(1000, 1000, 700), (704, 704));
        assert_eq!(gen_size(4000, 500, 768), (768, 256));
    }
}
