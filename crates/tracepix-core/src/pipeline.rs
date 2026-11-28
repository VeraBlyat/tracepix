//! The conversion pipeline: photo -> (cutout) -> control image -> sd-cli -> vectors -> SVG.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use image::{DynamicImage, GrayImage, RgbImage};

use crate::api::{CancelFlag, ConvertOptions, ConvertOutput, GateMode, Progress, Runtime, Stage, Tuning};
use crate::curves::Path as VPath;
use crate::raster::mask_contours;
use crate::sd::{Cancelled, SdEvent, SdJob};
use crate::svg::{SvgStyle, canvas_size, write_svg};
use crate::{annotate, cutout, image_io, preview, sd, vectorize};

/// Long side of the working copy of the photo (mask, outline, before/after view).
const WORK_LONG_SIDE: u32 = 1600;
/// The trace pre-blur sigma is defined on photos of at most this long side (lab examples).
const PREBLUR_LONG_SIDE: u32 = 1400;

/// Extra knobs for the CLI / debugging. `convert` uses the defaults.
#[derive(Clone, Debug, Default)]
pub struct DebugOptions {
    /// Write intermediate images (photo, mask, control, generated, threshold, skeleton) here.
    pub stage_dump: Option<PathBuf>,
    /// Keep the %TEMP%\tracepix\<job> work dir after success.
    pub keep_work_dir: bool,
    /// Print the sd-cli log lines through this callback.
    pub log_sd_lines: bool,
    /// Print per-stage timings to stderr.
    pub timings: bool,
    /// Skip sd-cli and use this image as the "generated" drawing (testing / re-tracing).
    pub generated_override: Option<PathBuf>,
}

/// Blocking; call it from a background thread. `on_progress` may be called from any thread.
pub fn convert(
    runtime: &Runtime,
    input: &Path,
    opts: &ConvertOptions,
    cancel: CancelFlag,
    on_progress: impl Fn(Progress) + Send + Sync,
) -> Result<ConvertOutput> {
    convert_with(runtime, input, opts, &DebugOptions::default(), cancel, on_progress, |_| {})
}

fn check_cancel(c: &CancelFlag) -> Result<()> {
    if c.load(Ordering::Relaxed) { Err(Cancelled.into()) } else { Ok(()) }
}

fn progress(f: &(impl Fn(Progress) + ?Sized), stage: Stage, fraction: Option<f32>, detail: Option<String>) {
    f(Progress { stage, fraction, detail });
}

/// A fresh random seed (sd-cli friendly: fits in 32 bits).
pub fn random_seed() -> u64 {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let mut z = t ^ ((std::process::id() as u64) << 32) ^ 0x9E37_79B9_7F4A_7C15;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) & 0xFFFF_FFFF
}

fn job_dir() -> PathBuf {
    let t = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    std::env::temp_dir().join("tracepix").join(format!("{}-{}", t, std::process::id()))
}

fn dump(dir: &Option<PathBuf>, name: &str, img: DynamicImage) {
    if let Some(d) = dir {
        let _ = std::fs::create_dir_all(d);
        if let Err(e) = img.save(d.join(name)) {
            eprintln!("stage dump {name}: {e}");
        }
    }
}

/// Shared tail of the pipeline: vectorise `drawing` (dark lines on light) and build the outputs.
/// `mask` is the cleaned soft subject mask (any size, photo aspect).
#[allow(clippy::too_many_arguments)]
fn finish(
    drawing: &GrayImage,
    mask: Option<&GrayImage>,
    gate: Option<&GrayImage>,
    work: &RgbImage,
    photo_dims: (u32, u32),
    tuning: &Tuning,
    seed: u64,
    warnings: Vec<String>,
    debug: &DebugOptions,
) -> Result<ConvertOutput> {
    let t0 = Instant::now();
    let (cw, ch) = canvas_size(photo_dims.0, photo_dims.1);
    let (_, mut vp) = tuning.params();
    if mask.is_none() && tuning.full_frame_texture_sigma_px >= 0.0 {
        vp.texture_sigma = tuning.full_frame_texture_sigma_px;
    }
    let v = vectorize::vectorize(drawing, mask, gate, &vp, cw as f32, ch as f32);
    timing(debug, "vectorize", t0);
    dump(&debug.stage_dump, "threshold.png", DynamicImage::ImageLuma8(v.ink.to_ink_gray()));
    dump(&debug.stage_dump, "skeleton.png", DynamicImage::ImageLuma8(v.skeleton.to_ink_gray()));

    let mut lines = v.paths.clone();
    let mut outline: Vec<VPath> = Vec::new();
    if let Some(m) = mask {
        // outline and silhouette on the trace grid, like the lab
        let mb = cutout::mask_bin(m, v.trace_w, v.trace_h);
        outline = cutout::outline_paths(&mb, cw as f32, ch as f32);
        if tuning.silhouette_strokes {
            let loops: Vec<Vec<(f32, f32)>> =
                mask_contours(&mb, 1.2, 4).into_iter().map(|lp| lp.into_iter().map(|(x, y)| (x + 0.5, y + 0.5)).collect()).collect();
            lines.extend(vectorize::silhouette_strokes(&loops, &v, &vp, cw as f32, ch as f32));
            lines = vectorize::order_paths(lines);
        }
    }
    let style = SvgStyle { stroke_width: tuning.stroke_width, outline_width: tuning.outline_width };
    let svg = write_svg(cw, ch, &outline, &lines, &style);
    let t1 = Instant::now();
    let preview_png = preview::render_png(cw, ch, &outline, &lines, &style, 1.0)?;
    timing(debug, "preview", t1);
    if debug.stage_dump.is_some() {
        dump(&debug.stage_dump, "preview.png", image::load_from_memory(&preview_png)?);
    }
    let photo_png = image_io::png_bytes(&DynamicImage::ImageRgb8(work.clone()))?;
    Ok(ConvertOutput { svg, preview_png, photo_png, width: cw, height: ch, seed, warnings })
}

fn timing(debug: &DebugOptions, what: &str, since: Instant) {
    if debug.timings {
        eprintln!("  time| {what}: {:.2}s", since.elapsed().as_secs_f32());
    }
}

/// Full pipeline with debugging options. `on_log` receives sd-cli log lines when
/// `debug.log_sd_lines` is set.
///
/// Steps (lab/RESULTS.md §5): photo -> [IS-Net mask, cleaned, composited on white] ->
/// control annotator (`annotator_long_side`) -> sd-cli txt2img + ControlNet -> trace
/// annotator (`trace_annotator_long_side`, composite pre-blurred in cutout mode) gated by the
/// generated ink (`GateMode::AnnotatorByGen`) -> vectorise. Full-frame photos (no cutout, or
/// mask rejected) skip the generative model when `full_frame_direct` is set.
pub fn convert_with(
    runtime: &Runtime,
    input: &Path,
    opts: &ConvertOptions,
    debug: &DebugOptions,
    cancel: CancelFlag,
    on_progress: impl Fn(Progress) + Send + Sync,
    on_log: impl Fn(&str) + Send + Sync,
) -> Result<ConvertOutput> {
    let tuning = opts.tuning.clone().unwrap_or_default().resolved(opts.detailed);
    let (long, _) = tuning.params();
    let seed = opts.seed.unwrap_or_else(random_seed);
    let mut warnings = Vec::new();

    // 1. Photo
    let t = Instant::now();
    progress(&on_progress, Stage::Loading, None, None);
    let photo = image_io::load(input)?;
    let photo_dims = photo.dimensions();
    let work = image_io::fit_long_side(&photo, WORK_LONG_SIDE);
    drop(photo);
    dump(&debug.stage_dump, "photo.png", DynamicImage::ImageRgb8(work.clone()));
    timing(debug, "load", t);
    check_cancel(&cancel)?;

    // 2. Cutout
    let mut mask: Option<GrayImage> = None;
    if opts.cutout {
        let t = Instant::now();
        progress(&on_progress, Stage::Cutout, None, None);
        match cutout::isnet_soft_mask(runtime, &work) {
            Ok(soft) => {
                dump(&debug.stage_dump, "mask-soft.png", DynamicImage::ImageLuma8(soft.clone()));
                mask = cutout::clean_mask(&soft, tuning.mask_max_softness, tuning.mask_island_frac);
                if mask.is_none() {
                    warnings.push(cutout::SUBJECT_NOT_FOUND.to_string());
                }
            }
            Err(e) => warnings.push(format!("{} ({e:#})", cutout::SUBJECT_NOT_FOUND)),
        }
        if let Some(m) = &mask {
            dump(&debug.stage_dump, "mask.png", DynamicImage::ImageLuma8(m.clone()));
        }
        timing(debug, "cutout", t);
        check_cancel(&cancel)?;
    }
    let src = match &mask {
        Some(m) => cutout::composite_on_white(&work, m),
        None => work.clone(),
    };
    if mask.is_some() {
        dump(&debug.stage_dump, "composite.png", DynamicImage::ImageRgb8(src.clone()));
    }
    let use_sd = !(mask.is_none() && tuning.full_frame_direct);

    // 3. Annotators
    let t = Instant::now();
    progress(&on_progress, Stage::Sketching, None, None);
    let (gw, gh) = image_io::gen_size(work.width(), work.height(), long);
    let (aw, ah) = if tuning.annotator_long_side > 0 { image_io::gen_size(work.width(), work.height(), tuning.annotator_long_side) } else { (gw, gh) };
    let annotated = if use_sd {
        Some(annotate::control_image(runtime, &image_io::resize_rgb(&src, aw, ah), tuning.annotator).context("Sketching failed")?)
    } else {
        None
    };
    // Trace annotator: separate pass at the trace resolution, on a pre-blurred composite in cutout mode.
    let needs_trace_ann = !use_sd || tuning.gate_mode == GateMode::AnnotatorByGen;
    let ann_trace: Option<RgbImage> = if needs_trace_ann {
        let tl = if tuning.trace_annotator_long_side > 0 { tuning.trace_annotator_long_side } else { aw.max(ah) };
        let blur = if mask.is_some() { tuning.trace_prefilter_blur_sigma } else { 0.0 };
        match (&annotated, blur > 0.0 || tl != aw.max(ah)) {
            (Some(a), false) => Some(a.clone()),
            _ => {
                let pre = if blur > 0.0 {
                    let base = image_io::fit_long_side(&src, PREBLUR_LONG_SIDE);
                    image::imageops::blur(&base, blur)
                } else {
                    src.clone()
                };
                let (tw, th) = image_io::gen_size(work.width(), work.height(), tl);
                Some(annotate::control_image(runtime, &image_io::resize_rgb(&pre, tw, th), tuning.annotator).context("Sketching failed")?)
            }
        }
    } else {
        None
    };
    timing(debug, "annotators", t);
    if let Some(a) = &ann_trace {
        dump(&debug.stage_dump, "trace-annotator.png", DynamicImage::ImageRgb8(a.clone()));
    }
    // dark lines on white, for tracing
    let ann_lines = ann_trace.as_ref().map(|a| DynamicImage::ImageRgb8(annotate::invert(a)).into_luma8());
    check_cancel(&cancel)?;

    if !use_sd {
        progress(&on_progress, Stage::Vectorizing, None, None);
        let out = finish(ann_lines.as_ref().expect("trace annotator"), None, None, &work, photo_dims, &tuning, seed, warnings, debug)?;
        progress(&on_progress, Stage::Done, Some(1.0), None);
        return Ok(out);
    }
    let annotated = annotated.expect("control annotator");
    let control = image_io::resize_rgb(&annotated, gw, gh);
    dump(&debug.stage_dump, "control.png", DynamicImage::ImageRgb8(control.clone()));

    // 4. sd-cli
    let dir = job_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("Couldn't create {}", dir.display()))?;
    let control_path = dir.join("control.png");
    control.save(&control_path)?;
    let init_image = if tuning.img2img_strength > 0.0 {
        let p = dir.join("init.png");
        annotate::invert(&control).save(&p)?;
        Some((p, tuning.img2img_strength))
    } else {
        None
    };
    let job = SdJob {
        exe: runtime.sd_cli(),
        model: runtime.sd_model(),
        control_net: runtime.controlnet_model(),
        control_image: control_path,
        init_image,
        prompt: tuning.prompt.replace("{subject}", "the subject"),
        negative_prompt: tuning.negative_prompt.clone(),
        width: gw,
        height: gh,
        steps: tuning.steps,
        cfg_scale: tuning.cfg_scale,
        control_strength: tuning.control_strength,
        sampler: tuning.sampler.clone(),
        scheduler: tuning.scheduler.clone(),
        seed,
        vae_tiling: tuning.vae_tiling,
        extra_args: tuning.extra_sd_args.clone(),
        output: dir.join("gen.png"),
    };
    if debug.log_sd_lines {
        on_log(&job.command_line());
    }
    // sd-cli needs free RAM for its graphs; release the ONNX sessions (IS-Net alone keeps
    // about 1 GB of arenas) before starting it.
    crate::onnx::clear_cache();
    progress(&on_progress, Stage::LoadingModel, None, None);
    let on_event = |ev: SdEvent| match ev {
        SdEvent::Loading(f) => progress(&on_progress, Stage::LoadingModel, Some(f.clamp(0.0, 1.0)), None),
        SdEvent::Step { current, total, eta_secs, speed } => {
            let mut d = format!("step {current}/{total}");
            if let Some(e) = eta_secs {
                d.push_str(&format!(" · ETA {e}s"));
            } else if !speed.is_empty() {
                d.push_str(&format!(" · {speed}"));
            }
            progress(&on_progress, Stage::Drawing, Some(current as f32 / total as f32), Some(d));
        }
        SdEvent::Finishing => progress(&on_progress, Stage::Drawing, Some(1.0), Some("finishing".into())),
        SdEvent::Log(l) => {
            if debug.log_sd_lines {
                on_log(&l);
            }
        }
    };
    let t = Instant::now();
    if let Some(g) = &debug.generated_override {
        std::fs::copy(g, &job.output).with_context(|| format!("Couldn't read {}", g.display()))?;
    }
    // On a memory error, retry with sd.cpp's automatic weight placement (GPU, then RAM).
    let mut attempt = 0;
    let mut job = job;
    while debug.generated_override.is_none() {
        match sd::run(&job, &cancel, &on_event) {
            Ok(()) => break,
            Err(e) if attempt < 2 && !crate::is_cancelled(&e) && is_transient(&format!("{e:#}")) => {
                attempt += 1;
                if let Some(i) = job.extra_args.iter().position(|a| a == "--params-backend") {
                    job.extra_args.drain(i..(i + 2).min(job.extra_args.len()));
                }
                on_log(&format!("sd-cli failed with a memory error; retrying with automatic placement ({attempt}/2)"));
                progress(&on_progress, Stage::LoadingModel, None, Some("retrying".into()));
                for _ in 0..50 {
                    check_cancel(&cancel)?;
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
            Err(e) => return Err(e),
        }
    }
    timing(debug, "sd-cli", t);
    let generated = image::open(&job.output).with_context(|| format!("Couldn't read {}", job.output.display()))?;
    dump(&debug.stage_dump, "generated.png", generated.clone());
    let gray = DynamicImage::ImageRgb8(image_io::flatten_on_white(generated)).into_luma8();
    check_cancel(&cancel)?;

    // 5. Vectorise
    progress(&on_progress, Stage::Vectorizing, None, None);
    let out = match tuning.gate_mode {
        GateMode::GenByAnnotator => {
            let gate = DynamicImage::ImageRgb8(annotated).into_luma8();
            finish(&gray, mask.as_ref(), Some(&gate), &work, photo_dims, &tuning, seed, warnings, debug)?
        }
        GateMode::AnnotatorByGen => {
            let mut gen_ink = gray;
            image::imageops::invert(&mut gen_ink);
            let src = ann_lines.as_ref().expect("trace annotator");
            finish(src, mask.as_ref(), Some(&gen_ink), &work, photo_dims, &tuning, seed, warnings, debug)?
        }
    };
    if !debug.keep_work_dir {
        let _ = std::fs::remove_dir_all(&dir);
    }
    progress(&on_progress, Stage::Done, Some(1.0), None);
    Ok(out)
}

fn is_transient(msg: &str) -> bool {
    ["capacity exceeded", "out of memory", "failed to allocate", "cudaMalloc"].iter().any(|k| msg.contains(k))
}

/// Vectorise an existing line drawing (dark lines on light) without running the
/// generative model. Cutout masks are not computed. Useful for testing and for
/// re-tracing a generated image with other tuning values.
pub fn trace_drawing(input: &Path, opts: &ConvertOptions, debug: &DebugOptions) -> Result<ConvertOutput> {
    let tuning = opts.tuning.clone().unwrap_or_default().resolved(opts.detailed);
    let (long, _) = tuning.params();
    let img = image_io::load(input)?;
    let dims = img.dimensions();
    let small = image_io::fit_long_side(&img, long);
    let work = image_io::fit_long_side(&img, WORK_LONG_SIDE);
    let gray = DynamicImage::ImageRgb8(small).into_luma8();
    finish(&gray, None, None, &work, dims, &tuning, opts.seed.unwrap_or(0), Vec::new(), debug)
}

/// "YYYYMMDD-HHMM-tracepix.{ext}" in local time.
pub fn default_filename(ext: &str) -> String {
    let (y, mo, d, h, mi) = local_time();
    format!("{y:04}{mo:02}{d:02}-{h:02}{mi:02}-tracepix.{}", ext.trim_start_matches('.'))
}

#[cfg(windows)]
fn local_time() -> (u16, u16, u16, u16, u16) {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        day_of_week: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(st: *mut SystemTime);
    }
    let mut st = SystemTime::default();
    // SAFETY: GetLocalTime only writes the SYSTEMTIME struct we pass.
    unsafe { GetLocalTime(&mut st) };
    (st.year, st.month, st.day, st.hour, st.minute)
}

#[cfg(not(windows))]
fn local_time() -> (u16, u16, u16, u16, u16) {
    // UTC fallback (civil-from-days, Howard Hinnant).
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    (y as u16, m as u16, d as u16, (rem / 3600) as u16, (rem % 3600 / 60) as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filename_format() {
        let f = default_filename("svg");
        assert_eq!(f.len(), "20261126-1234-tracepix.svg".len(), "{f}");
        assert!(f.ends_with("-tracepix.svg"));
        assert!(f.starts_with("20"));
        assert_eq!(&f[8..9], "-");
        assert!(default_filename(".dxf").ends_with("tracepix.dxf"));
    }

    #[test]
    fn seeds_fit_32_bits() {
        assert!(random_seed() <= u32::MAX as u64);
    }
}
