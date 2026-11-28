//! Simulated `convert` (feature `mock`): walks through the real stages with sleeps and
//! a quick edge-detect, so the UI can be exercised without models or a GPU.
//! TRACEPIX_MOCK_SPEED=2 runs it twice as fast; TRACEPIX_MOCK_FAIL=1 makes it fail.
#![allow(dead_code)]

use tracepix_core::{CancelFlag, ConvertOptions, ConvertOutput, Progress, Runtime, Stage};

use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::time::Duration;

use anyhow::{Context as _, bail};
use image::{GenericImageView, ImageFormat, Luma, RgbImage};

pub fn convert(
    _runtime: &Runtime,
    input: &Path,
    opts: &ConvertOptions,
    cancel: CancelFlag,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> anyhow::Result<ConvertOutput> {
    let speed = std::env::var("TRACEPIX_MOCK_SPEED").ok().and_then(|s| s.parse::<f32>().ok()).unwrap_or(1.0);
    let nap = |ms: u64| std::thread::sleep(Duration::from_millis((ms as f32 / speed) as u64));
    let check = || -> anyhow::Result<()> {
        if cancel.load(Ordering::Relaxed) { bail!("cancelled") }
        Ok(())
    };
    on_progress(Progress { stage: Stage::Loading, fraction: None, detail: None });
    if std::env::var("TRACEPIX_MOCK_FAIL").is_ok() {
        nap(800);
        bail!("sd-cli exited with code 1: ggml_cuda_init: failed to allocate 1536 MB (out of memory)");
    }
    let img = image::open(input).with_context(|| format!("couldn't decode {}", input.display()))?;
    let img = img.resize(1024, 1024, image::imageops::FilterType::Triangle);
    nap(400);
    check()?;
    if opts.cutout {
        on_progress(Progress { stage: Stage::Cutout, fraction: None, detail: None });
        nap(700);
        check()?;
    }
    on_progress(Progress { stage: Stage::Sketching, fraction: None, detail: None });
    nap(700);
    for i in 0..=10 {
        check()?;
        on_progress(Progress { stage: Stage::LoadingModel, fraction: Some(i as f32 / 10.0), detail: None });
        nap(150);
    }
    let steps = opts.tuning.as_ref().map(|t| t.steps).unwrap_or(25);
    for s in 1..=steps {
        check()?;
        on_progress(Progress {
            stage: Stage::Drawing,
            fraction: Some(s as f32 / steps as f32),
            detail: Some(format!("step {s}/{steps}")),
        });
        nap(220);
    }
    on_progress(Progress { stage: Stage::Vectorizing, fraction: None, detail: None });
    let (w, h) = img.dimensions();
    let gray = img.to_luma8();
    let mut out = image::GrayImage::from_pixel(w, h, Luma([255]));
    let thr = if opts.detailed { 28i32 } else { 48 };
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let p = |dx: i32, dy: i32| gray.get_pixel((x as i32 + dx) as u32, (y as i32 + dy) as u32)[0] as i32;
            let gx = -p(-1, -1) - 2 * p(-1, 0) - p(-1, 1) + p(1, -1) + 2 * p(1, 0) + p(1, 1);
            let gy = -p(-1, -1) - 2 * p(0, -1) - p(1, -1) + p(-1, 1) + 2 * p(0, 1) + p(1, 1);
            if (gx.abs() + gy.abs()) / 4 > thr { out.put_pixel(x, y, Luma([20])); }
        }
    }
    nap(500);
    check()?;
    let mut preview_png = Vec::new();
    image::DynamicImage::ImageLuma8(out).write_to(&mut Cursor::new(&mut preview_png), ImageFormat::Png)?;
    let mut photo_png = Vec::new();
    let rgb: RgbImage = img.to_rgb8();
    image::DynamicImage::ImageRgb8(rgb).write_to(&mut Cursor::new(&mut photo_png), ImageFormat::Png)?;
    let seed = opts.seed.unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 % 1_000_000_000
    });
    let mut warnings = Vec::new();
    if opts.cutout {
        warnings.push("Couldn't isolate the subject; traced the whole photo".into());
    }
    on_progress(Progress { stage: Stage::Done, fraction: Some(1.0), detail: None });
    Ok(ConvertOutput {
        svg: format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><g id="LINES" fill="none" stroke="black"><path d="M10 10 L{} {}"/></g></svg>"#, w - 10, h - 10),
        preview_png,
        photo_png,
        width: w,
        height: h,
        seed,
        warnings,
    })
}

