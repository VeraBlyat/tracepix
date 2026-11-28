//! Loading the user's photo for on-screen preview (EXIF-oriented, downscaled).

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Context as _;
use gpui_kit::{Image, ImageFormat};
use image::{DynamicImage, ImageDecoder as _, ImageReader};

pub const EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub struct Photo {
    pub path: PathBuf,
    pub name: String,
    pub image: Arc<Image>,
    pub width: u32,
    pub height: u32,
}

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Blocking: decode, apply EXIF orientation, downscale for display, re-encode.
pub fn load(path: &Path) -> anyhow::Result<Photo> {
    let reader = ImageReader::open(path)
        .with_context(|| format!("couldn't open {}", path.display()))?
        .with_guessed_format()?;
    let mut decoder = reader.into_decoder().context("unsupported or damaged image")?;
    let orientation = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).context("couldn't decode the image")?;
    img.apply_orientation(orientation);
    const MAX: u32 = 1800;
    if img.width().max(img.height()) > MAX {
        img = img.resize(MAX, MAX, image::imageops::FilterType::Triangle);
    }
    let (width, height) = (img.width(), img.height());
    let mut bytes = Vec::new();
    let format = if img.color().has_alpha() {
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)?;
        ImageFormat::Png
    } else {
        DynamicImage::ImageRgb8(img.to_rgb8())
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Jpeg)?;
        ImageFormat::Jpeg
    };
    Ok(Photo {
        path: path.to_path_buf(),
        name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        image: Arc::new(Image::from_bytes(format, bytes)),
        width,
        height,
    })
}

pub fn png(bytes: &[u8]) -> Arc<Image> {
    Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec()))
}
