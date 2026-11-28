//! Raster preview of the drawing (black lines on white) with tiny-skia.

use anyhow::{Result, anyhow};
use image::{DynamicImage, RgbImage};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::curves::{Path, Seg};
use crate::svg::SvgStyle;

fn build(paths: &[Path], close: bool) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for p in paths {
        pb.move_to(p.start.0, p.start.1);
        for s in &p.segs {
            match *s {
                Seg::Line(a) => pb.line_to(a.0, a.1),
                Seg::Cubic(a, b, c) => pb.cubic_to(a.0, a.1, b.0, b.1, c.0, c.1),
            }
        }
        if close && p.closed {
            pb.close();
        }
    }
    pb.finish()
}

/// Render at `scale` x the canvas size. Stroke widths are scaled but kept >= 1 px so
/// lines stay visible in downscaled previews.
pub fn render(width: u32, height: u32, outline: &[Path], lines: &[Path], style: &SvgStyle, scale: f32) -> Result<RgbImage> {
    let (pw, ph) = (((width as f32 * scale).round() as u32).max(1), ((height as f32 * scale).round() as u32).max(1));
    let mut pm = Pixmap::new(pw, ph).ok_or_else(|| anyhow!("preview too large"))?;
    pm.fill(tiny_skia::Color::WHITE);
    let tr = Transform::from_scale(scale, scale);
    let mut black = Paint::default();
    black.set_color_rgba8(0, 0, 0, 255);
    black.anti_alias = true;
    if let Some(o) = build(outline, true) {
        let mut white = Paint::default();
        white.set_color_rgba8(255, 255, 255, 255);
        pm.fill_path(&o, &white, FillRule::EvenOdd, tr, None);
        let st = Stroke { width: (style.outline_width * scale).max(1.0) / scale, ..Default::default() };
        pm.stroke_path(&o, &black, &st, tr, None);
    }
    let st = Stroke {
        width: (style.stroke_width * scale).max(1.0) / scale,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    // Stroke in batches: one huge path is slower than several medium ones in tiny-skia.
    for chunk in lines.chunks(256) {
        if let Some(l) = build(chunk, false) {
            pm.stroke_path(&l, &black, &st, tr, None);
        }
    }
    let mut out = RgbImage::new(pw, ph);
    for (o, p) in out.pixels_mut().zip(pm.pixels()) {
        let c = p.demultiply();
        o.0 = [c.red(), c.green(), c.blue()];
    }
    Ok(out)
}

pub fn render_png(width: u32, height: u32, outline: &[Path], lines: &[Path], style: &SvgStyle, scale: f32) -> Result<Vec<u8>> {
    crate::image_io::png_bytes(&DynamicImage::ImageRgb8(render(width, height, outline, lines, style, scale)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_black_lines_on_white() {
        let line = Path { start: (10.0, 50.0), segs: vec![Seg::Line((190.0, 50.0))], closed: false };
        let img = render(200, 100, &[], &[line], &SvgStyle { stroke_width: 2.0, outline_width: 4.0 }, 1.0).unwrap();
        assert_eq!(img.dimensions(), (200, 100));
        assert_eq!(img.get_pixel(5, 5).0, [255, 255, 255]);
        assert!(img.get_pixel(100, 50).0[0] < 100);
    }
}
