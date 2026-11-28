//! Subject cut-out: IS-Net (rembg `isnet-general-use`) mask, clean-up, compositing
//! onto white, and the subject outline (marching squares -> RDP -> closed polygons).

use anyhow::{Result, bail};
use image::{GrayImage, RgbImage, imageops::FilterType};
use ort::value::Tensor;

use crate::api::Runtime;
use crate::curves::Path;
use crate::onnx::with_session;
use crate::raster::{Bin, dilate, label_components, mask_contours, rdp_closed};

pub const SUBJECT_NOT_FOUND: &str = "Couldn't isolate the subject; traced the whole photo.";

const ISNET_SIZE: u32 = 1024;

/// IS-Net soft mask (0..255, min-max normalised like rembg) at the size of `img`.
pub fn isnet_soft_mask(rt: &Runtime, img: &RgbImage) -> Result<GrayImage> {
    let small = image::imageops::resize(img, ISNET_SIZE, ISNET_SIZE, FilterType::Lanczos3);
    let plane = (ISNET_SIZE * ISNET_SIZE) as usize;
    let mut chw = vec![0f32; plane * 3];
    for (i, p) in small.pixels().enumerate() {
        for c in 0..3 {
            chw[c * plane + i] = p.0[c] as f32 / 255.0 - 0.5;
        }
    }
    let input = Tensor::from_array(([1usize, 3, ISNET_SIZE as usize, ISNET_SIZE as usize], chw))?;
    let pred: Vec<f32> = with_session(&rt.isnet_model(), |s| {
        let name = s.inputs()[0].name().to_string();
        let out = s.run(ort::inputs![name => input])?;
        let (shape, data) = out[0].try_extract_tensor::<f32>()?;
        if shape.iter().product::<i64>() as usize != plane {
            bail!("IS-Net returned an unexpected shape {:?}", shape.iter().collect::<Vec<_>>());
        }
        Ok(data.to_vec())
    })?;
    let (mn, mx) = pred.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &v| (a.min(v), b.max(v)));
    let range = (mx - mn).max(1e-6);
    let g = GrayImage::from_raw(ISNET_SIZE, ISNET_SIZE, pred.iter().map(|&v| (((v - mn) / range) * 255.0).round() as u8).collect())
        .expect("size");
    Ok(image::imageops::resize(&g, img.width(), img.height(), FilterType::Lanczos3))
}

/// Mask rules of the tuning lab (`lab/lib/prep.mjs cleanMask`, RESULTS.md §5.2):
/// * softness = #(25 < m < 230) / #(m >= 128); above `max_softness` the mask is rejected
///   (`None`: full-frame path);
/// * 8-connected islands of m >= 128 smaller than `island_frac` x the largest are zeroed,
///   together with their soft fringe within 2 px; holes are kept.
///
/// Returns the cleaned soft mask (0..255), used as alpha for compositing and, thresholded
/// at 128, as the subject mask.
pub fn clean_mask(soft: &GrayImage, max_softness: f32, island_frac: f32) -> Option<GrayImage> {
    let raw = soft.as_raw();
    let solid = raw.iter().filter(|&&v| v >= 128).count();
    if solid == 0 {
        return None;
    }
    let fuzzy = raw.iter().filter(|&&v| v > 25 && v < 230).count();
    if fuzzy as f32 / solid as f32 > max_softness {
        return None;
    }
    let (w, h) = (soft.width() as usize, soft.height() as usize);
    let (labels, sizes) = label_components(w, h, true, |i| raw[i] >= 128);
    let largest = sizes.iter().skip(1).copied().max().unwrap_or(0);
    let min_keep = (largest as f32 * island_frac).ceil() as usize;
    let mut removed = Bin::new(w, h);
    let mut kept = Bin::new(w, h);
    for i in 0..w * h {
        let l = labels[i] as usize;
        if l != 0 {
            if sizes[l] < min_keep {
                removed.data[i] = 1;
            } else {
                kept.data[i] = 1;
            }
        }
    }
    let mut out = soft.clone();
    if removed.count() > 0 {
        let fringe = dilate(&removed, 2);
        for (i, v) in out.iter_mut().enumerate() {
            if fringe.data[i] != 0 && kept.data[i] == 0 {
                *v = 0;
            }
        }
    }
    Some(out)
}

/// rgb * a + 255 * (1 - a) with a = mask / 255 (soft alpha).
pub fn composite_on_white(img: &RgbImage, mask: &GrayImage) -> RgbImage {
    let m = if mask.dimensions() == img.dimensions() {
        mask.clone()
    } else {
        image::imageops::resize(mask, img.width(), img.height(), FilterType::Triangle)
    };
    let mut out = img.clone();
    for (p, a) in out.pixels_mut().zip(m.as_raw()) {
        let al = *a as f32 / 255.0;
        for c in 0..3 {
            p.0[c] = (p.0[c] as f32 * al + 255.0 * (1.0 - al)).round() as u8;
        }
    }
    out
}

/// Binary subject mask at `w` x `h` (bilinear resize, >= 128).
pub fn mask_bin(mask: &GrayImage, w: u32, h: u32) -> Bin {
    let m = if mask.dimensions() == (w, h) { mask.clone() } else { image::imageops::resize(mask, w, h, FilterType::Triangle) };
    Bin::from_gray(&m, |v| v >= 128)
}

fn area(lp: &[(f32, f32)]) -> f32 {
    let mut s = 0.0;
    for i in 0..lp.len() {
        let (a, b) = (lp[i], lp[(i + 1) % lp.len()]);
        s += a.0 * b.1 - b.0 * a.1;
    }
    (s / 2.0).abs()
}

/// Closed outline polygons of the mask (marching squares, blur 1.2, iso 0.5, 4 px padding,
/// RDP 0.6 px in mask pixels), scaled to an `out_w` x `out_h` canvas with integer
/// coordinates. Outer boundaries and holes; draw with evenodd. Specks under 4 px² are dropped.
pub fn outline_paths(mask: &Bin, out_w: f32, out_h: f32) -> Vec<Path> {
    let (sx, sy) = (out_w / mask.w as f32, out_h / mask.h as f32);
    mask_contours(mask, 1.2, 4)
        .into_iter()
        .filter(|lp| area(lp) >= 4.0)
        .map(|lp| rdp_closed(&lp, 0.6))
        .filter(|lp| lp.len() >= 3)
        .map(|lp| {
            let mut pts: Vec<(f32, f32)> = lp.iter().map(|&(x, y)| (((x + 0.5) * sx).round(), ((y + 0.5) * sy).round())).collect();
            pts.dedup();
            while pts.len() > 1 && pts[0] == pts[pts.len() - 1] {
                pts.pop();
            }
            pts
        })
        .filter(|pts| pts.len() >= 3)
        .map(|pts| Path::polygon(&pts, true))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Luma;

    fn rect(img: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32, v: u8) {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, Luma([v]));
            }
        }
    }

    #[test]
    fn mask_rules_islands_holes_softness() {
        let mut soft = GrayImage::new(200, 200);
        rect(&mut soft, 50, 40, 150, 160, 250); // subject 100x120
        rect(&mut soft, 90, 90, 110, 110, 0); // hole: kept
        rect(&mut soft, 5, 5, 30, 30, 250); // island 625 px = 5.4 % of 11600: kept
        rect(&mut soft, 170, 5, 175, 10, 250); // speck 25 px: removed
        let m = clean_mask(&soft, 0.6, 0.05).unwrap();
        let b = mask_bin(&m, 200, 200);
        assert_eq!(b.count(), 100 * 120 - 400 + 625);
        assert_eq!(m.get_pixel(172, 7).0[0], 0);
        let paths = outline_paths(&b, 2400.0, 2400.0);
        assert_eq!(paths.len(), 3, "outer, hole, island");
        assert!(paths.iter().all(|p| p.closed));
        // soft mask -> rejected
        let fuzzy = GrayImage::from_pixel(100, 100, Luma([140]));
        assert!(clean_mask(&fuzzy, 0.6, 0.05).is_none());
        assert!(clean_mask(&GrayImage::new(100, 100), 0.6, 0.05).is_none());
    }

    #[test]
    fn composite_whitens_background() {
        let img = RgbImage::from_pixel(20, 20, image::Rgb([10, 20, 30]));
        let mut m = GrayImage::new(20, 20);
        rect(&mut m, 5, 5, 15, 15, 255);
        let c = composite_on_white(&img, &m);
        assert_eq!(c.get_pixel(0, 0).0, [255, 255, 255]);
        assert_eq!(c.get_pixel(10, 10).0, [10, 20, 30]);
    }
}
