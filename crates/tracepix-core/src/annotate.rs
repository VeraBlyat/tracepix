//! Line-art annotators -> ControlNet control image (white lines on black).
//!
//! * `lineart.onnx` (controlnet_aux LineartDetector export): uint8 [N,H,W,3] BGR in,
//!   float [N,3,H,W] RGB 0..1, already inverted for ControlNet, out.
//! * `contour.onnx` (Informative Drawings): float [1,3,H,W] RGB 0..1 in,
//!   float [1,1,H,W] black-on-white out; inverted here (255 - x*255).

use anyhow::{Result, bail};
use image::RgbImage;
use ort::value::Tensor;

use crate::api::{Annotator, Runtime};
use crate::onnx::with_session;

/// Run the annotator on `img` (dimensions must be multiples of 8). Falls back to the
/// other annotator if the chosen model file is missing.
pub fn control_image(rt: &Runtime, img: &RgbImage, kind: Annotator) -> Result<RgbImage> {
    let kind = match kind {
        Annotator::Lineart if !rt.lineart_model().exists() && rt.contour_model().exists() => Annotator::Contour,
        Annotator::Contour if !rt.contour_model().exists() && rt.lineart_model().exists() => Annotator::Lineart,
        k => k,
    };
    match kind {
        Annotator::Lineart => lineart(rt, img),
        Annotator::Contour => contour(rt, img),
    }
}

fn lineart(rt: &Runtime, img: &RgbImage) -> Result<RgbImage> {
    let (w, h) = img.dimensions();
    let mut bgr = Vec::with_capacity((w * h * 3) as usize);
    for p in img.pixels() {
        bgr.extend_from_slice(&[p.0[2], p.0[1], p.0[0]]);
    }
    let input = Tensor::from_array(([1usize, h as usize, w as usize, 3], bgr))?;
    with_session(&rt.lineart_model(), |s| {
        let name = s.inputs()[0].name().to_string();
        let out = s.run(ort::inputs![name => input])?;
        let (shape, data) = out[0].try_extract_tensor::<f32>()?;
        let dims: Vec<i64> = shape.iter().copied().collect();
        if dims.len() != 4 || dims[2] != h as i64 || dims[3] != w as i64 {
            bail!("lineart.onnx returned an unexpected shape {dims:?}");
        }
        let c = dims[1] as usize;
        let plane = (w * h) as usize;
        let mut outimg = RgbImage::new(w, h);
        for (i, px) in outimg.pixels_mut().enumerate() {
            for ch in 0..3 {
                let v = data[(ch.min(c - 1)) * plane + i];
                px.0[ch] = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Ok(outimg)
    })
}

fn contour(rt: &Runtime, img: &RgbImage) -> Result<RgbImage> {
    let (w, h) = img.dimensions();
    let plane = (w * h) as usize;
    let mut chw = vec![0f32; plane * 3];
    for (i, p) in img.pixels().enumerate() {
        for c in 0..3 {
            chw[c * plane + i] = p.0[c] as f32 / 255.0;
        }
    }
    let input = Tensor::from_array(([1usize, 3, h as usize, w as usize], chw))?;
    with_session(&rt.contour_model(), |s| {
        let name = s.inputs()[0].name().to_string();
        let out = s.run(ort::inputs![name => input])?;
        let (shape, data) = out[0].try_extract_tensor::<f32>()?;
        let dims: Vec<i64> = shape.iter().copied().collect();
        if dims.len() != 4 || dims[2] != h as i64 || dims[3] != w as i64 {
            bail!("contour.onnx returned an unexpected shape {dims:?}");
        }
        let mut outimg = RgbImage::new(w, h);
        for (i, px) in outimg.pixels_mut().enumerate() {
            let v = 255.0 - data[i].clamp(0.0, 1.0) * 255.0;
            let v = v.round() as u8;
            px.0 = [v, v, v];
        }
        Ok(outimg)
    })
}

/// Black-on-white version of a control image (for img2img init or debugging).
pub fn invert(img: &RgbImage) -> RgbImage {
    let mut o = img.clone();
    for p in o.pixels_mut() {
        for c in 0..3 {
            p.0[c] = 255 - p.0[c];
        }
    }
    o
}
