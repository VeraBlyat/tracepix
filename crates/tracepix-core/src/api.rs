//! PUBLIC CONTRACT between tracepix-core and its consumers (tracepix-cli, tracepix-app).
//! Owned by the orchestrator. Agents may ADD items, but must not rename or remove
//! existing ones without coordinating, because the app is built against them in parallel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// User-facing options (mirror the original UI's two toggles plus advanced knobs).
#[derive(Clone, Debug)]
pub struct ConvertOptions {
    /// More detail lines (higher resolution / lower simplification).
    pub detailed: bool,
    /// Remove the background and draw only the subject, with an outline layer.
    pub cutout: bool,
    /// `None` = random seed. The seed actually used is reported in `ConvertOutput`.
    pub seed: Option<u64>,
    /// Advanced overrides; `None` = tuned defaults from `Tuning::default()`.
    pub tuning: Option<Tuning>,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self { detailed: false, cutout: false, seed: None, tuning: None }
    }
}

/// Generation and vectorisation parameters. Defaults are set from the tuning lab
/// (tracepix/eval) results.
#[derive(Clone, Debug)]
pub struct Tuning {
    pub prompt: String,
    pub negative_prompt: String,
    pub steps: u32,
    pub cfg_scale: f32,
    pub control_strength: f32,
    pub sampler: String,
    pub scheduler: String,
    /// Long side of the generation canvas, in px; rounded to a multiple of 64.
    pub gen_long_side: u32,
    /// Fixed ink threshold on the generated image (0..255; darker = ink).
    /// 0 = hysteresis on `ink_high` / `ink_low` (the tuned default).
    pub threshold: u8,
    /// Free-standing strokes shorter than this are dropped (trace-grid px, see `trace_long_side`).
    pub min_stroke_px: f32,
    /// Maximum curve-fitting error (trace-grid px).
    pub simplify_tolerance: f32,

    // ---- added by tracepix-core (additive; all have defaults in `Tuning::default()`) ----
    /// Line-art annotator used to build the ControlNet control image.
    pub annotator: Annotator,
    /// Long side at which the annotator runs (multiple of 8; 0 = the generation size).
    pub annotator_long_side: u32,
    /// Long side of the generation canvas when `ConvertOptions::detailed` is set.
    pub detailed_long_side: u32,
    /// `min_stroke_px` / `simplify_tolerance` used in detailed mode.
    pub detailed_min_stroke_px: f32,
    pub detailed_simplify_tolerance: f32,
    /// img2img strength with the annotator lines (black on white) as init image; 0 = plain txt2img.
    pub img2img_strength: f32,
    /// Pass `--vae-tiling` to sd-cli (saves VRAM at 768 px and above).
    pub vae_tiling: bool,
    /// Extra sd-cli arguments, e.g. `["--backend", "te=cpu,controlnet=cpu"]` on low-VRAM GPUs.
    pub extra_sd_args: Vec<String>,
    /// Long side of the trace grid the generated image is resized to before thresholding.
    /// All vectoriser lengths below are in px of this grid.
    pub trace_long_side: u32,
    /// Hysteresis thresholds on ink darkness (0..1, 1 = black): seeds >= high, grown into >= low.
    pub ink_high: f32,
    pub ink_low: f32,
    /// Ink specks smaller than this many pixels are removed.
    pub min_area_px: u32,
    /// Side branches shorter than this are pruned.
    pub spur_px: f32,
    /// Free line ends closer than this (and facing each other) are joined.
    pub link_gap_px: f32,
    /// Gaussian smoothing of traced points before curve fitting.
    pub smooth_sigma: f32,
    /// Cutout mode: the mask is dilated by this much before clipping the lines.
    pub clip_margin_px: f32,
    /// Hybrid gate: keep generated ink only within `gate_radius_px` of annotator lines
    /// whose strength is >= `gate_threshold` (0..1). Negative radius = off.
    pub gate_radius_px: f32,
    pub gate_threshold: f32,
    /// Which image is traced and which one gates it (see `GateMode`).
    pub gate_mode: GateMode,
    /// Long side of a separate annotator pass used as tracing source / gate (0 = reuse the
    /// control-image annotation).
    pub trace_annotator_long_side: u32,
    /// Full-frame (non-cutout) photos: trace the annotator directly and skip the generative
    /// model ("direct" mode in the lab).
    pub full_frame_direct: bool,
    /// Texture suppression: strokes shorter than `texture_len_px` whose mean skeleton density
    /// (Gaussian `texture_sigma_px`) exceeds `texture_density` are dropped. Sigma 0 = off.
    pub texture_sigma_px: f32,
    pub texture_len_px: f32,
    pub texture_density: f32,
    /// Ridge non-maximum suppression before hysteresis (Gaussian sigma, trace px; 0 = off).
    pub ridge_sigma_px: f32,
    /// Cutout mode: Gaussian blur (px on a <= 1400 px photo copy) of the composited photo
    /// before the trace annotator (not the control annotator). 0 = off. Main anti-crackle fix.
    pub trace_prefilter_blur_sigma: f32,
    /// Texture-suppression sigma used for full-frame photos (no cutout). Negative = same as
    /// `texture_sigma_px`.
    pub full_frame_texture_sigma_px: f32,
    /// Cutout masks softer than this (#(25<m<230) / #(m>=128)) are rejected (full-frame path).
    pub mask_max_softness: f32,
    /// Mask islands smaller than this fraction of the largest component are removed.
    pub mask_island_frac: f32,
    /// Gap closing for dashed strokes: join free ends up to this fraction of the trace-grid
    /// diagonal apart when their tangents are collinear within `gap_close_angle_deg` and the
    /// bridge crosses no other stroke (0 = off). Remaining dashes < `min_stroke_px` are dropped.
    pub gap_close_frac: f32,
    pub gap_close_angle_deg: f32,
    /// Raw JSON overrides applied on top of everything else in normal / detailed mode
    /// (the lab config's `"normal"` / `"detailed"` sections).
    pub normal_overrides: Option<serde_json::Value>,
    pub detailed_overrides: Option<serde_json::Value>,
    /// Chain strokes straight through junctions (fewer, longer paths). Off = one path per
    /// junction-to-junction run, as in the reference style.
    pub join_through_junctions: bool,
    /// Cutout mode: also draw the silhouette as thin strokes where the drawing has none.
    pub silhouette_strokes: bool,
    /// SVG stroke widths (canvas units on the 2400 px canvas).
    pub stroke_width: f32,
    pub outline_width: f32,
}

/// Hybrid tracing: which raster is vectorised and which one gates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateMode {
    /// Trace the generated drawing; keep its ink only near annotator lines.
    GenByAnnotator,
    /// Trace the annotator lines; keep them only near generated ink.
    AnnotatorByGen,
}

/// Line-art annotator model (see docs/research.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Annotator {
    /// runtime/models/lineart.onnx (controlnet_aux LineartDetector).
    Lineart,
    /// runtime/models/contour.onnx (Informative Drawings).
    Contour,
}

/// Pipeline stages, in order. The UI shows a label for each one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Loading,      // decoding and resizing the photo
    Cutout,       // IS-Net subject mask (only when cutout = true)
    Sketching,    // line-art annotator -> control image
    LoadingModel, // sd-cli loading weights (progress = load fraction)
    Drawing,      // diffusion steps (progress = step / total)
    Vectorizing,  // threshold, skeleton, trace, curve fit
    Done,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Stage::Loading => "Reading your photo",
            Stage::Cutout => "Finding the subject",
            Stage::Sketching => "Sketching the shapes",
            Stage::LoadingModel => "Warming up the artist",
            Stage::Drawing => "Drawing",
            Stage::Vectorizing => "Turning ink into vectors",
            Stage::Done => "Done",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub stage: Stage,
    /// 0.0..=1.0 within the stage, if known.
    pub fraction: Option<f32>,
    /// Optional detail text, for example "step 7/25 - ETA 9s".
    pub detail: Option<String>,
}

pub struct ConvertOutput {
    /// Final SVG document (PixTrace-compatible conventions; see eval/reference-style.md).
    pub svg: String,
    /// Raster preview of the drawing (PNG bytes, black lines on white), same aspect ratio as the photo.
    pub preview_png: Vec<u8>,
    /// The (EXIF-oriented, resized) source photo used, as PNG bytes, for the before/after view.
    pub photo_png: Vec<u8>,
    /// Size of the SVG canvas (2400 px on the long side; same aspect ratio as the photo).
    pub width: u32,
    pub height: u32,
    pub seed: u64,
    /// Non-fatal warnings, for example "Couldn't isolate the subject; traced the whole photo".
    pub warnings: Vec<String>,
}

/// Locations of the bundled runtime. Resolution order: the `TRACEPIX_RUNTIME` env var,
/// then `<exe_dir>/runtime`, then walk up from the exe dir looking for `runtime/` (dev builds).
/// Layout:
///   runtime/sd/sd-cli.exe (+ CUDA DLLs)
///   runtime/models/{v1-5-pruned-emaonly-fp16.safetensors, control_v11p_sd15_lineart_fp16.safetensors,
///                   lineart.onnx (or contour.onnx), isnet-general-use.onnx}
#[derive(Clone, Debug)]
pub struct Runtime {
    pub root: PathBuf,
}

/// Cooperative cancellation: set to true to abort; sd-cli is killed.
pub type CancelFlag = Arc<AtomicBool>;

// Functions the core crate must provide (implemented in lib.rs / submodules):
//
//   impl Runtime {
//       pub fn locate() -> anyhow::Result<Runtime>;
//       /// Lists missing files (empty = ready). Shown on the app's setup/error screen.
//       pub fn check(&self) -> Vec<String>;
//   }
//   impl Default for Tuning { .. }   // tuned values
//
//   /// Blocking; call it from a background thread. `on_progress` may be called from any thread.
//   pub fn convert(runtime: &Runtime, input: &Path, opts: &ConvertOptions,
//                  cancel: CancelFlag, on_progress: impl Fn(Progress) + Send + Sync)
//                  -> anyhow::Result<ConvertOutput>;
//
//   /// DXF (AC1015 / R2000): layers LINES, CUTOUT_OUTLINE, MASK; SPLINE for curves.
//   pub fn svg_to_dxf(svg: &str) -> anyhow::Result<Vec<u8>>;
//
//   /// "YYYYMMDD-HHMM-tracepix.{ext}"
//   pub fn default_filename(ext: &str) -> String;
#[allow(dead_code)]
fn _contract_doc(_: &Path) {}
