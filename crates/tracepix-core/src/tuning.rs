//! `Tuning` defaults and JSON overrides.
//!
//! Defaults come from docs/research.md section 5 until the tuning lab publishes
//! `lab/best-config.json`. `Tuning::from_json` accepts partial objects: keys are
//! matched case-insensitively, ignoring `_`/`-` (so `cfg_scale`, `cfgScale` and
//! `cfg-scale` all work), nested objects such as `{"generation": {...}, "vectorize": {...}}`
//! are flattened, and an object under `"detailed"` sets the `detailed_*` fields.
//! Unknown keys are ignored.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

use crate::api::{Annotator, GateMode, Tuning};
use crate::vectorize::VectorizeParams;

pub const DEFAULT_PROMPT: &str = "clean technical line drawing, black ink outlines on pure white background, thin uniform line weight, vector line art, CAD drawing, blueprint style, minimal, no shading, high contrast, monochrome";
pub const DEFAULT_NEGATIVE: &str = "color, colorful, shading, shadow, gradient, gray, hatching, cross-hatching, texture, noise, photo, photorealistic, 3d render, painting, sketchy, rough, messy lines, double lines, thick lines, blurry, background, frame, border, text, watermark, signature, lowres, jpeg artifacts";

/// Built-in tuned values: `lab/best-config.json` (tuning lab, 2026-11-26), in the lab's own
/// JSON format (documentation keys dropped). The `_ext*` keys are implemented by the core:
/// ridge NMS, trace pre-blur (cutout only), full-frame texture sigma, mask softness / island rules.
pub const LAB_DEFAULTS: &str = r#"{
 "annotator": "lineart",
 "annLong": 768,
 "traceAnnLong": 1024,
 "fullFrameMode": "direct",
 "mode": "txt2img",
 "gen": {
  "long": 768,
  "prompt": "coloring book page of {subject}, clean black line art, outline only, thin even black lines on a plain white background, simple, flat, no shading",
  "negative": "shading, shadow, hatching, cross-hatching, stippling, texture, gray, gradient, filled black areas, solid black, color, photo, realistic, blurry, noise, dots, background, text, watermark",
  "ctrl": 1.2,
  "steps": 25,
  "cfg": 7,
  "sampler": "dpm++2m",
  "scheduler": "karras",
  "vaeTiling": true,
  "extraSdArgs": [
   "--params-backend",
   "cuda0"
  ]
 },
 "vec": {
  "traceLong": 1536,
  "high": 0.3,
  "low": 0.15,
  "maskDilate": 3,
  "minArea": 12,
  "linkGap": 7,
  "minLen": 20,
  "spurLen": 10,
  "smoothSigma": 2,
  "fitError": 1.6,
  "gate": "annotByGen",
  "gateRadius": 3,
  "gateThresh": 0.4,
  "texSigma": 0,
  "texLen": 40,
  "texDens": 0.12,
  "joinThroughJunctions": false,
  "silhouetteStrokes": true,
  "strokeWidth": 1.2,
  "outlineWidth": 4
 },
 "normal": {
  "traceAnnLong": 1024,
  "high": 0.45,
  "low": 0.25,
  "minLen": 40,
  "spurLen": 16,
  "fitError": 1.6,
  "texSigma": 6,
  "texLen": 40,
  "texDens": 0.1
 },
 "detailed": {
  "detailedLongSide": 768,
  "traceAnnLong": 1536,
  "high": 0.2,
  "low": 0.1,
  "minLen": 12,
  "spurLen": 6,
  "fitError": 1.6,
  "detailedMinStrokePx": 12,
  "detailedSimplifyTolerance": 1.6,
  "texSigma": 0
 },
 "_extRidgeSigma": 1,
 "_extTracePrefilterBlurSigma_cutoutOnly": 1.5,
 "_extFullFrameTextureSigma": 0,
 "_extMaskMaxSoftness": 0.6,
 "_extMaskIslandFrac": 0.05
}"#;

impl Default for Tuning {
    fn default() -> Self {
        let mut t = Self::research_defaults();
        t.apply_json(&serde_json::from_str(LAB_DEFAULTS).expect("LAB_DEFAULTS is valid JSON")).expect("object");
        t
    }
}

impl Tuning {
    /// Starting points from docs/research.md section 5 (before lab tuning).
    pub fn research_defaults() -> Self {
        Tuning {
            prompt: DEFAULT_PROMPT.into(),
            negative_prompt: DEFAULT_NEGATIVE.into(),
            steps: 25,
            cfg_scale: 7.0,
            control_strength: 1.0,
            sampler: "dpm++2m".into(),
            scheduler: "karras".into(),
            gen_long_side: 768,
            threshold: 0,
            min_stroke_px: 20.0,
            simplify_tolerance: 1.6,
            annotator: Annotator::Lineart,
            annotator_long_side: 768,
            detailed_long_side: 768,
            detailed_min_stroke_px: 12.0,
            detailed_simplify_tolerance: 1.2,
            img2img_strength: 0.0,
            vae_tiling: true,
            // Keep all weights (UNet 1.6 GB + ControlNet 0.7 + CLIP 0.25 + VAE 0.16 = 2.7 GB) in
            // VRAM. sd.cpp's auto-fit otherwise parks the UNet in pinned host RAM and fails with
            // "RAM graph/weight capacity exceeded" whenever free RAM is short. If VRAM is too
            // small, the pipeline retries once with auto-fit (this flag removed).
            extra_sd_args: vec!["--params-backend".into(), "cuda0".into()],
            trace_long_side: 1536,
            ink_high: 0.5,
            ink_low: 0.3,
            min_area_px: 12,
            spur_px: 10.0,
            link_gap_px: 7.0,
            smooth_sigma: 2.0,
            clip_margin_px: 3.0,
            gate_radius_px: -1.0,
            gate_threshold: 0.1,
            gate_mode: GateMode::GenByAnnotator,
            trace_annotator_long_side: 0,
            full_frame_direct: false,
            texture_sigma_px: 0.0,
            texture_len_px: 40.0,
            texture_density: 0.12,
            ridge_sigma_px: 0.0,
            trace_prefilter_blur_sigma: 0.0,
            full_frame_texture_sigma_px: -1.0,
            mask_max_softness: 0.6,
            mask_island_frac: 0.05,
            // Gap closing (coordinator task 6): 1.5 % of the trace diagonal, 30 deg. Scored on the
            // 12 examples: F1@0.5% 0.8657 -> 0.8674, F1@0.25% 0.7732 -> 0.7747, noiseFar unchanged.
            gap_close_frac: 0.015,
            gap_close_angle_deg: 30.0,
            normal_overrides: None,
            detailed_overrides: None,
            join_through_junctions: false,
            silhouette_strokes: true,
            stroke_width: 1.2,
            outline_width: 4.0,
        }
    }
}

fn norm(k: &str) -> String {
    k.chars().filter(|c| *c != '_' && *c != '-' && *c != ' ').flat_map(char::to_lowercase).collect()
}

fn as_f32(v: &Value) -> Option<f32> {
    v.as_f64().map(|f| f as f32).or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}
fn as_u32(v: &Value) -> Option<u32> {
    as_f32(v).filter(|f| *f >= 0.0).map(|f| f.round() as u32)
}
fn as_bool(v: &Value) -> Option<bool> {
    v.as_bool().or_else(|| v.as_f64().map(|f| f != 0.0))
}
fn as_string(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => Some(a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(", ")),
        _ => None,
    }
}

/// Canonical (normalised) key for the aliases accepted by `apply_key`, so that a later
/// override of the same setting under another name replaces the earlier one.
fn canon(key: &str) -> String {
    let c = match key {
        "positive" | "positiveprompt" => "prompt",
        "negative" => "negativeprompt",
        "cfg" => "cfgscale",
        "ctrl" => "controlstrength",
        "samplingmethod" => "sampler",
        "long" | "longside" => "genlongside",
        "annlong" => "annotatorlongside",
        "minstroke" | "minlen" => "minstrokepx",
        "fiterror" => "simplifytolerance",
        "extraargs" | "runtimeflags" => "extrasdargs",
        "strength" => "img2imgstrength",
        "tracelong" => "tracelongside",
        "high" => "inkhigh",
        "low" => "inklow",
        "minarea" => "minareapx",
        "spur" | "spurlen" => "spurpx",
        "linkgap" => "linkgappx",
        "clipmargin" | "maskdilate" => "clipmarginpx",
        "gateradius" => "gateradiuspx",
        "gatethresh" => "gatethreshold",
        "traceannlong" => "traceannotatorlongside",
        "texsigma" => "texturesigmapx",
        "texlen" => "texturelenpx",
        "texdens" => "texturedensity",
        other => other,
    };
    c.to_string()
}

/// Merge a (possibly nested) override object into `slot`, flattened with canonical keys.
fn merge(slot: &mut Option<Value>, add: &Map<String, Value>) {
    fn flatten(dst: &mut Map<String, Value>, src: &Map<String, Value>) {
        for (k, v) in src {
            match v {
                Value::Object(inner) => flatten(dst, inner),
                _ => {
                    dst.insert(canon(&norm(k)), v.clone());
                }
            }
        }
    }
    let mut base = match slot.take() {
        Some(Value::Object(m)) => m,
        _ => Map::new(),
    };
    flatten(&mut base, add);
    *slot = Some(Value::Object(base));
}

impl Tuning {
    /// Load overrides from a JSON file on top of `Tuning::default()`.
    pub fn from_json(path: &Path) -> Result<Tuning> {
        let text = std::fs::read_to_string(path).with_context(|| format!("Couldn't read {}", path.display()))?;
        Self::from_json_str(&text).with_context(|| format!("Invalid tuning file {}", path.display()))
    }

    pub fn from_json_str(text: &str) -> Result<Tuning> {
        let mut t = Tuning::default();
        t.apply_json(&serde_json::from_str(text)?)?;
        Ok(t)
    }

    /// Apply a (partial) JSON object of overrides.
    pub fn apply_json(&mut self, v: &Value) -> Result<()> {
        let Value::Object(map) = v else { bail!("expected a JSON object") };
        self.apply_map(map, false);
        Ok(())
    }

    /// Plain keys first (a plain key also cancels the same setting in previously loaded
    /// mode sections, so a user file's top-level value wins over the built-in defaults),
    /// then the `normal` / `detailed` sections, which are applied by `resolved()`.
    fn apply_map(&mut self, map: &Map<String, Value>, _detailed: bool) {
        let mut sections = Vec::new();
        self.apply_plain(map, &mut sections);
        for (key, inner) in sections {
            match key.as_str() {
                "detailed" => merge(&mut self.detailed_overrides, inner),
                _ => merge(&mut self.normal_overrides, inner),
            }
        }
    }

    fn apply_plain<'a>(&mut self, map: &'a Map<String, Value>, sections: &mut Vec<(String, &'a Map<String, Value>)>) {
        for (k, v) in map {
            let key = norm(k);
            if let Value::Object(inner) = v {
                if key == "detailed" || key == "normal" {
                    sections.push((key, inner));
                } else {
                    self.apply_plain(inner, sections);
                }
                continue;
            }
            let c = canon(&key);
            for ov in [&mut self.normal_overrides, &mut self.detailed_overrides] {
                if let Some(Value::Object(m)) = ov {
                    m.remove(&c);
                }
            }
            self.apply_key(&key, v);
        }
    }

    fn apply_key(&mut self, key: &str, v: &Value) {
        macro_rules! set {
            ($field:expr, $conv:ident) => {
                if let Some(x) = $conv(v) {
                    $field = x;
                }
            };
        }
        match key {
            "prompt" | "positive" | "positiveprompt" => set!(self.prompt, as_string),
            "negativeprompt" | "negative" => set!(self.negative_prompt, as_string),
            "mode" => {
                if v.as_str() == Some("txt2img") {
                    self.img2img_strength = 0.0
                }
            }
            "steps" => set!(self.steps, as_u32),
            "cfgscale" | "cfg" => set!(self.cfg_scale, as_f32),
            "controlstrength" | "ctrl" => set!(self.control_strength, as_f32),
            "sampler" | "samplingmethod" => set!(self.sampler, as_string),
            "scheduler" => set!(self.scheduler, as_string),
            "genlongside" | "longside" | "long" => set!(self.gen_long_side, as_u32),
            "annotatorlongside" | "annlong" => set!(self.annotator_long_side, as_u32),
            "threshold" => {
                if let Some(x) = as_u32(v) {
                    self.threshold = x.min(255) as u8
                } else if v.as_str() == Some("otsu") || v.as_str() == Some("auto") {
                    self.threshold = 0
                }
            }
            "minstrokepx" | "minstroke" | "minlen" => set!(self.min_stroke_px, as_f32),
            "simplifytolerance" | "fiterror" => set!(self.simplify_tolerance, as_f32),
            "annotator" => {
                if let Some(s) = v.as_str() {
                    let s = s.to_ascii_lowercase();
                    if s.contains("contour") {
                        self.annotator = Annotator::Contour
                    } else if s.contains("lineart") {
                        self.annotator = Annotator::Lineart
                    }
                }
            }
            "detailedlongside" => set!(self.detailed_long_side, as_u32),
            "detailedminstrokepx" => set!(self.detailed_min_stroke_px, as_f32),
            "detailedsimplifytolerance" => set!(self.detailed_simplify_tolerance, as_f32),
            "img2imgstrength" | "strength" => set!(self.img2img_strength, as_f32),
            "vaetiling" => set!(self.vae_tiling, as_bool),
            "backend" => {
                if let Some(b) = v.as_str() {
                    self.extra_sd_args.retain(|a| a != "--backend");
                    self.extra_sd_args.extend(["--backend".to_string(), b.to_string()]);
                }
            }
            "extrasdargs" | "extraargs" | "runtimeflags" => {
                if let Some(a) = v.as_array() {
                    self.extra_sd_args = a.iter().filter_map(|x| x.as_str().map(String::from)).collect()
                }
            }
            "tracelongside" | "tracelong" => set!(self.trace_long_side, as_u32),
            "inkhigh" | "high" => set!(self.ink_high, as_f32),
            "inklow" | "low" => set!(self.ink_low, as_f32),
            "minareapx" | "minarea" => set!(self.min_area_px, as_u32),
            "spurpx" | "spur" | "spurlen" => set!(self.spur_px, as_f32),
            "linkgappx" | "linkgap" => set!(self.link_gap_px, as_f32),
            "smoothsigma" => set!(self.smooth_sigma, as_f32),
            "clipmarginpx" | "clipmargin" | "maskdilate" => set!(self.clip_margin_px, as_f32),
            "gateradiuspx" | "gateradius" => set!(self.gate_radius_px, as_f32),
            "gatethreshold" | "gatethresh" => set!(self.gate_threshold, as_f32),
            "gate" | "gatemode" => match v.as_str().map(norm).as_deref() {
                Some("annotbygen") | Some("annotatorbygen") => self.gate_mode = GateMode::AnnotatorByGen,
                Some("genbyannot") | Some("genbyannotator") => self.gate_mode = GateMode::GenByAnnotator,
                _ => {
                    if v == &Value::Bool(false) {
                        self.gate_radius_px = -1.0
                    }
                }
            },
            "traceannotatorlongside" | "traceannlong" => set!(self.trace_annotator_long_side, as_u32),
            "fullframedirect" => set!(self.full_frame_direct, as_bool),
            "fullframemode" => self.full_frame_direct = v.as_str() == Some("direct"),
            "texturesigmapx" | "texsigma" => set!(self.texture_sigma_px, as_f32),
            "texturelenpx" | "texlen" => set!(self.texture_len_px, as_f32),
            "texturedensity" | "texdens" => set!(self.texture_density, as_f32),
            "ridgesigmapx" | "extridgesigma" => set!(self.ridge_sigma_px, as_f32),
            "traceprefilterblursigma" | "exttraceprefilterblursigmacutoutonly" => set!(self.trace_prefilter_blur_sigma, as_f32),
            "fullframetexturesigmapx" | "extfullframetexturesigma" => set!(self.full_frame_texture_sigma_px, as_f32),
            "maskmaxsoftness" | "extmaskmaxsoftness" => set!(self.mask_max_softness, as_f32),
            "maskislandfrac" | "extmaskislandfrac" => set!(self.mask_island_frac, as_f32),
            "gapclosefrac" => set!(self.gap_close_frac, as_f32),
            "gapcloseangledeg" | "gapcloseangle" => set!(self.gap_close_angle_deg, as_f32),
            "jointhroughjunctions" => set!(self.join_through_junctions, as_bool),
            "silhouettestrokes" => set!(self.silhouette_strokes, as_bool),
            "strokewidth" => set!(self.stroke_width, as_f32),
            "outlinewidth" => set!(self.outline_width, as_f32),
            _ => {}
        }
    }

    /// Generation long side and vectoriser parameters for normal / detailed mode.
    pub fn effective(&self, detailed: bool) -> (u32, VectorizeParams) {
        self.resolved(detailed).params()
    }

    /// This tuning with the mode-specific overrides (`normal` / `detailed` sections) applied.
    pub fn resolved(&self, detailed: bool) -> Tuning {
        let mut t = self.clone();
        if detailed {
            t.gen_long_side = t.detailed_long_side;
            t.min_stroke_px = t.detailed_min_stroke_px;
            t.simplify_tolerance = t.detailed_simplify_tolerance;
        }
        let ov = if detailed { &self.detailed_overrides } else { &self.normal_overrides };
        if let Some(Value::Object(m)) = ov {
            t.apply_map(m, false);
        }
        t.normal_overrides = None;
        t.detailed_overrides = None;
        // make re-resolving a no-op
        t.detailed_long_side = t.gen_long_side;
        t.detailed_min_stroke_px = t.min_stroke_px;
        t.detailed_simplify_tolerance = t.simplify_tolerance;
        t
    }

    /// Default quality: the lab's best configuration, resolved for normal / detailed mode.
    /// Pass it in `ConvertOptions::tuning` together with the same `detailed` flag.
    pub fn standard(detailed: bool) -> Tuning {
        Tuning::default().resolved(detailed)
    }

    /// Fast "draft" quality (lab `_extFastPreset`): 512 px generation, 15 steps, no VAE tiling.
    /// About 2x faster end to end for ~0.5 % lower F1. Pass it in `ConvertOptions::tuning`
    /// together with the same `detailed` flag.
    pub fn draft(detailed: bool) -> Tuning {
        let mut t = Tuning::standard(detailed);
        t.gen_long_side = 512;
        t.detailed_long_side = 512;
        t.steps = 15;
        t.vae_tiling = false;
        t
    }

    /// Generation long side and vectoriser parameters of this (already resolved) tuning.
    pub fn params(&self) -> (u32, VectorizeParams) {
        let long = self.gen_long_side;
        let p = VectorizeParams {
            trace_long: self.trace_long_side,
            threshold: self.threshold,
            ink_high: self.ink_high,
            ink_low: self.ink_low,
            min_area: self.min_area_px as usize,
            min_len: self.min_stroke_px,
            spur_len: self.spur_px,
            link_gap: self.link_gap_px,
            fit_error: self.simplify_tolerance,
            smooth_sigma: self.smooth_sigma,
            clip_margin: self.clip_margin_px,
            gate_radius: self.gate_radius_px,
            gate_threshold: self.gate_threshold,
            join_through_junctions: self.join_through_junctions,
            texture_sigma: self.texture_sigma_px,
            texture_len: self.texture_len_px,
            texture_density: self.texture_density,
            ridge_sigma: self.ridge_sigma_px,
            gap_close_frac: self.gap_close_frac,
            gap_close_angle_deg: self.gap_close_angle_deg,
            ..VectorizeParams::default()
        };
        (long, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_overrides_are_merged() {
        let t = Tuning::from_json_str(
            r#"{"generation": {"cfgScale": 6.5, "steps": 20, "sampling_method": "euler", "annotator": "contour.onnx"},
                "vectorize": {"threshold": 150, "min-stroke-px": 14, "join_through_junctions": true},
                "detailed": {"gen_long_side": 1024, "min_stroke_px": 5},
                "unknown": 1}"#,
        )
        .unwrap();
        assert_eq!(t.cfg_scale, 6.5);
        assert_eq!(t.steps, 20);
        assert_eq!(t.sampler, "euler");
        assert_eq!(t.annotator, Annotator::Contour);
        assert_eq!(t.threshold, 150);
        assert_eq!(t.min_stroke_px, 14.0);
        assert!(t.join_through_junctions);
        let d = t.resolved(true);
        assert_eq!(d.gen_long_side, 1024);
        assert_eq!(d.min_stroke_px, 5.0);
        assert_eq!(t.effective(true).1.min_len, 5.0);
        // a top-level key in a user file wins over the built-in mode sections
        assert_eq!(t.effective(false).1.min_len, 14.0);
        assert_eq!(t.effective(false).1.ink_high, 0.45);
        assert_eq!(t.gen_long_side, 768);
        assert_eq!(t.prompt, Tuning::default().prompt);
        assert!(Tuning::from_json_str("[1]").is_err());
    }

    #[test]
    fn defaults_carry_lab_values() {
        let t = Tuning::default();
        assert_eq!(t.gate_mode, GateMode::AnnotatorByGen);
        assert_eq!(t.control_strength, 1.2);
        assert_eq!(t.ridge_sigma_px, 1.0);
        assert_eq!(t.trace_prefilter_blur_sigma, 1.5);
        assert_eq!(t.full_frame_texture_sigma_px, 0.0);
        assert_eq!(t.extra_sd_args, vec!["--params-backend".to_string(), "cuda0".to_string()]);
        let dr = Tuning::draft(true);
        assert_eq!((dr.gen_long_side, dr.steps, dr.vae_tiling), (512, 15, false));
        assert_eq!(dr.resolved(true).gen_long_side, 512);
        assert_eq!(dr.resolved(true).trace_annotator_long_side, 1536);
        assert_eq!(Tuning::standard(false).ink_high, 0.45);
        assert!(t.full_frame_direct);
        let d = t.resolved(true);
        assert_eq!(d.trace_annotator_long_side, 1536);
        assert_eq!(d.ink_high, 0.2);
        assert_eq!(d.texture_sigma_px, 0.0);
        assert_eq!(d.min_stroke_px, 12.0);
        let n = t.resolved(false);
        assert_eq!(n.trace_annotator_long_side, 1024);
        assert_eq!(n.texture_sigma_px, 6.0);
        assert_eq!(n.texture_density, 0.1);
        assert_eq!(n.min_stroke_px, 40.0);
        assert_eq!(n.spur_px, 16.0);
        assert!(Tuning::from_json_str("[1]").is_err());
    }
}
