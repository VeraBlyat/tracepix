//! The TracePix main window.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::progress::Progress as ProgressBar;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::job::{Job, fmt_duration};
use crate::photo::{self, Photo};
use crate::theme::{self, Pal};
use crate::tpx::{self, ConvertOptions, ConvertOutput, Runtime, Tuning};

const HEADER_H: f32 = 60.;
const SIDE_W: f32 = 320.;
const GAP: f32 = 20.;
const QUALITY_HELP: &str = "Standard gives the cleanest lines. Draft draws at a lower resolution with fewer steps: about twice as fast, slightly less refined.";
const LOGO_SVG: &[u8] = include_bytes!("../../../branding/tracepix-mark.svg");

struct ResultView {
    out: ConvertOutput,
    photo: Arc<Image>,
    drawing: Arc<Image>,
    took: Duration,
    split: f32,
    drawing_only: bool,
    warnings_dismissed: bool,
}

struct Failure {
    title: String,
    message: String,
    details: String,
}

struct Notice {
    text: SharedString,
    reveal: Option<PathBuf>,
    at: Instant,
}

pub struct TracePix {
    logo: Arc<Image>,
    runtime: Option<Runtime>,
    setup_missing: Vec<String>,

    input: Option<Photo>,
    loading_input: bool,
    detailed: bool,
    cutout: bool,
    /// Quality preset: false = Standard (lab-tuned default), true = Draft (faster).
    draft: bool,

    advanced_open: bool,
    fixed_seed: bool,
    seed_input: Entity<InputState>,
    seed_error: Option<SharedString>,
    strength: Entity<SliderState>,
    steps: Entity<SliderState>,
    tuning_file: Option<(String, Tuning)>,

    job: Option<Job>,
    result: Option<ResultView>,
    failure: Option<Failure>,
    details_open: bool,
    notice: Option<Notice>,
    last_dir: Option<PathBuf>,
    compare_bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl TracePix {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let defaults = Tuning::standard(false);
        let strength = cx.new(|_| {
            SliderState::new()
                .min(0.2)
                .max(2.0)
                .step(0.05)
                .default_value(defaults.control_strength)
        });
        let steps = cx.new(|_| {
            SliderState::new().min(8.).max(50.).step(1.).default_value(defaults.steps as f32)
        });
        cx.subscribe(&strength, |_, _, _: &SliderEvent, cx| cx.notify()).detach();
        cx.subscribe(&steps, |_, _, _: &SliderEvent, cx| cx.notify()).detach();
        let seed_input = cx.new(|cx| InputState::new(window, cx).placeholder("e.g. 1234"));

        let mut this = Self {
            logo: Arc::new(Image::from_bytes(ImageFormat::Svg, LOGO_SVG.to_vec())),
            runtime: None,
            setup_missing: Vec::new(),
            input: None,
            loading_input: false,
            detailed: false,
            cutout: false,
            draft: false,
            advanced_open: false,
            fixed_seed: false,
            seed_input,
            seed_error: None,
            strength,
            steps,
            tuning_file: None,
            job: None,
            result: None,
            failure: None,
            details_open: false,
            notice: None,
            last_dir: None,
            compare_bounds: Rc::new(Cell::new(Bounds::default())),
        };
        this.check_runtime();
        if let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) {
            if path.is_file() {
                this.set_input(path, cx);
            }
        }
        this
    }

    fn check_runtime(&mut self) {
        match Runtime::locate() {
            Ok(rt) => {
                self.setup_missing = rt.check();
                self.runtime = Some(rt);
            }
            Err(err) => {
                self.runtime = None;
                self.setup_missing = vec![format!("{err:#}")];
            }
        }
    }

    // ---------------------------------------------------------------- input

    fn open_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title("Choose a photo")
            .add_filter("Photos (PNG, JPG, WebP)", photo::EXTENSIONS)
            .set_parent(&*window);
        if let Some(dir) = self.last_dir.clone() {
            dialog = dialog.set_directory(dir);
        }
        let pick = dialog.pick_file();
        cx.spawn(async move |this, cx| {
            if let Some(file) = pick.await {
                let path = file.path().to_path_buf();
                this.update(cx, |this, cx| this.set_input(path, cx)).ok();
            }
        })
        .detach();
    }

    fn set_input(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        if !photo::is_supported(&path) {
            self.show_notice("TracePix reads PNG, JPG and WebP photos.", None, cx);
            return;
        }
        self.last_dir = path.parent().map(Path::to_path_buf);
        self.loading_input = true;
        self.failure = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { photo::load(&path) })
                .await;
            this.update(cx, |this, cx| {
                this.loading_input = false;
                match loaded {
                    Ok(p) => {
                        this.input = Some(p);
                        this.result = None;
                        this.failure = None;
                    }
                    Err(err) => {
                        this.failure = Some(Failure {
                            title: "We couldn't open that photo".into(),
                            message: "The file may be damaged, or in a format TracePix can't read. Try a PNG, JPG or WebP image.".into(),
                            details: format!("{err:#}"),
                        });
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn new_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.result = None;
        self.failure = None;
        self.input = None;
        cx.notify();
        self.open_dialog(window, cx);
    }

    // --------------------------------------------------------- advanced opts

    fn strength_value(&self, cx: &App) -> f32 {
        self.strength.read(cx).value().start()
    }

    fn steps_value(&self, cx: &App) -> u32 {
        self.steps.read(cx).value().start().round() as u32
    }

    /// The tuning the sliders are compared against: a loaded file, or the quality preset.
    fn preset(&self) -> Tuning {
        match &self.tuning_file {
            Some((_, t)) => t.resolved(self.detailed),
            None if self.draft => Tuning::draft(self.detailed),
            None => Tuning::standard(self.detailed),
        }
    }

    /// `ConvertOptions::tuning`: None for plain Standard, otherwise the preset with the
    /// Advanced slider overrides applied on top.
    fn tuning_overrides(&self, cx: &App) -> Option<Tuning> {
        let preset = self.preset();
        let strength = self.strength_value(cx);
        let steps = self.steps_value(cx);
        let changed = (strength - preset.control_strength).abs() > 0.001 || steps != preset.steps;
        if !self.draft && self.tuning_file.is_none() && !changed {
            return None;
        }
        let mut t = preset;
        t.control_strength = strength;
        t.steps = steps;
        Some(t)
    }

    fn advanced_customised(&self, cx: &App) -> bool {
        let p = self.preset();
        self.tuning_file.is_some()
            || self.fixed_seed
            || (self.strength_value(cx) - p.control_strength).abs() > 0.001
            || self.steps_value(cx) != p.steps
    }

    /// Moves the sliders to the current preset's values.
    fn sync_sliders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.preset();
        self.strength.update(cx, |s, cx| s.set_value(p.control_strength, window, cx));
        self.steps.update(cx, |s, cx| s.set_value(p.steps as f32, window, cx));
    }

    fn set_draft(&mut self, draft: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft != draft {
            self.draft = draft;
            if self.tuning_file.is_none() {
                self.sync_sliders(window, cx);
            }
            cx.notify();
        }
    }

    fn reset_advanced(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tuning_file = None;
        self.fixed_seed = false;
        self.seed_error = None;
        self.sync_sliders(window, cx);
        cx.notify();
    }

    fn load_tuning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pick = rfd::AsyncFileDialog::new()
            .set_title("Load tuning JSON")
            .add_filter("Tuning (JSON)", &["json"])
            .set_parent(&*window)
            .pick_file();
        cx.spawn(async move |this, cx| {
            let Some(file) = pick.await else { return };
            let path = file.path().to_path_buf();
            let parsed = std::fs::read_to_string(&path)
                .map_err(anyhow::Error::from)
                .and_then(|s| tuning_from_json(&s));
            cx.update(|cx| {
                let Some(window) = cx.windows().first().copied() else { return };
                window
                    .update(cx, |_, window, cx| {
                        this.update(cx, |this, cx| match parsed {
                            Ok(t) => {
                                let name = path
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_default();
                                this.show_notice(format!("Loaded tuning from {name}"), None, cx);
                                this.tuning_file = Some((name, t));
                                this.sync_sliders(window, cx);
                                cx.notify();
                            }
                            Err(err) => {
                                this.show_notice(format!("Couldn't read that tuning file: {err:#}"), None, cx)
                            }
                        })
                        .ok();
                    })
                    .ok();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ conversion

    fn start_convert(&mut self, force_new_seed: bool, cx: &mut Context<Self>) {
        if self.job.is_some() {
            return;
        }
        let (Some(input), Some(runtime)) = (self.input.as_ref(), self.runtime.clone()) else {
            return;
        };
        let seed = if self.fixed_seed && !force_new_seed {
            let text = self.seed_input.read(cx).value().trim().to_string();
            match text.parse::<u64>() {
                Ok(s) => Some(s),
                Err(_) => {
                    self.seed_error = Some("Enter a whole number, or switch to Random.".into());
                    self.advanced_open = true;
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        self.seed_error = None;
        let tuning = self.tuning_overrides(cx);
        let steps = tuning.as_ref().map(|t| t.steps).unwrap_or_else(|| Tuning::standard(self.detailed).steps);
        let opts = ConvertOptions { detailed: self.detailed, cutout: self.cutout, seed, tuning };
        self.result = None;
        self.failure = None;
        self.details_open = false;
        self.job = Some(Job::start(runtime, input.path.clone(), opts, steps));
        cx.notify();

        // ~10 Hz UI ticker while the job runs (progress, elapsed time, completion).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                let running = this.update(cx, |this, cx| this.poll_job(cx)).unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
    }

    /// Returns true while the job is still running.
    fn poll_job(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(job) = self.job.as_mut() else { return false };
        let outcome = job.poll();
        cx.notify();
        let Some(outcome) = outcome else { return true };
        let job = self.job.take().unwrap();
        let cancelled = job.is_cancelling();
        let is_cancel = |e: &anyhow::Error| cancelled || tpx::is_cancelled(e);
        match outcome {
            Ok(out) => {
                self.result = Some(ResultView {
                    photo: photo::png(&out.photo_png),
                    drawing: photo::png(&out.preview_png),
                    out,
                    took: job.elapsed(),
                    split: 0.5,
                    drawing_only: false,
                    warnings_dismissed: false,
                });
            }
            Err(err) if is_cancel(&err) => {
                self.show_notice("Conversion cancelled.", None, cx);
            }
            Err(err) => self.failure = Some(friendly_error(&err)),
        }
        false
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.request_cancel();
            cx.notify();
        }
    }

    // ------------------------------------------------------------------ save

    fn save(&mut self, ext: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(res) = &self.result else { return };
        let svg = res.out.svg.clone();
        let (label, exts): (&str, &[&str]) = match ext {
            "dxf" => ("DXF drawing (AutoCAD R2000)", &["dxf"]),
            _ => ("SVG drawing", &["svg"]),
        };
        let mut dialog = rfd::AsyncFileDialog::new()
            .set_title(if ext == "dxf" { "Save DXF" } else { "Save SVG" })
            .set_file_name(tpx::default_filename(ext))
            .add_filter(label, exts)
            .set_parent(&*window);
        if let Some(dir) = self.last_dir.clone() {
            dialog = dialog.set_directory(dir);
        }
        let pick = dialog.save_file();
        cx.spawn(async move |this, cx| {
            let Some(file) = pick.await else { return };
            let mut path = file.path().to_path_buf();
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            let target = path.clone();
            let written = cx
                .background_executor()
                .spawn(async move {
                    let bytes = if ext == "dxf" { tpx::svg_to_dxf(&svg)? } else { svg.into_bytes() };
                    std::fs::write(&target, bytes)?;
                    anyhow::Ok(())
                })
                .await;
            this.update(cx, |this, cx| {
                this.last_dir = path.parent().map(Path::to_path_buf);
                match written {
                    Ok(()) => {
                        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        this.show_notice(format!("Saved {name}"), Some(path.clone()), cx);
                    }
                    Err(err) => this.show_notice(format!("Couldn't save: {err:#}"), None, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn show_notice(&mut self, text: impl Into<SharedString>, reveal: Option<PathBuf>, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text: text.into(), reveal, at: Instant::now() });
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(6100)).await;
            this.update(cx, |this, cx| {
                if this.notice.as_ref().is_some_and(|n| n.at.elapsed() >= Duration::from_secs(6)) {
                    this.notice = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }
}

// ======================================================================= render

impl Render for TracePix {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = Pal::get(cx);
        let vp = window.viewport_size();
        let body = if !self.setup_missing.is_empty() {
            self.render_setup(pal, cx).into_any_element()
        } else {
            let stage_w = (f32::from(vp.width) - SIDE_W - GAP * 3.).max(200.);
            let stage_h = (f32::from(vp.height) - HEADER_H - GAP * 2.).max(200.);
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .p(px(GAP))
                .gap(px(GAP))
                .child(self.render_stage(pal, stage_w, stage_h, window, cx))
                .child(self.render_side(pal, window, cx))
                .into_any_element()
        };

        v_flex()
            .id("tracepix-root")
            .size_full()
            .bg(cx.theme().background)
            .text_color(pal.ink)
            .text_sm()
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(p) = paths.paths().first() {
                    this.set_input(p.clone(), cx);
                }
            }))
            .child(self.render_header(pal, cx))
            .child(body)
    }
}

impl TracePix {
    fn render_header(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = pal.dark;
        h_flex()
            .h(px(HEADER_H))
            .flex_none()
            .px(px(GAP))
            .justify_between()
            .bg(pal.surface)
            .border_b_1()
            .border_color(pal.border)
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .size(px(32.))
                            .flex_none()
                            .rounded(px(8.))
                            .when(dark, |el| el.border_1().border_color(pal.border))
                            .child(img(self.logo.clone()).size_full()),
                    )
                    .child(
                        h_flex()
                            .text_size(px(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(div().text_color(pal.ink).child("Trace"))
                            .child(div().text_color(pal.accent).child("Pix")),
                    )
                    .child(div().w(px(1.)).h(px(20.)).bg(pal.border).mx_1())
                    .child(div().text_color(pal.muted).child("Photo to CAD line drawing")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .px_2p5()
                            .py_1()
                            .rounded_full()
                            .bg(pal.surface_2)
                            .border_1()
                            .border_color(pal.border)
                            .text_xs()
                            .text_color(pal.muted)
                            .child(Icon::new(IconName::ShieldCheck).size_3p5().text_color(pal.success))
                            .child("Runs locally · nothing is uploaded"),
                    )
                    .child(
                        Button::new("theme-toggle")
                            .ghost()
                            .small()
                            .icon(Icon::new(if dark { IconName::Sun } else { IconName::Moon }))
                            .tooltip(if dark { "Light theme" } else { "Dark theme" })
                            .on_click(cx.listener(|_, _, _, cx| theme::toggle(cx))),
                    ),
            )
    }

    // ------------------------------------------------------------------ stage

    fn render_stage(
        &mut self,
        pal: Pal,
        stage_w: f32,
        stage_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let inner_w = stage_w - 56.;
        let inner_h = stage_h - 56.;
        let can_drop = self.job.is_none();

        let content: AnyElement = if self.job.is_some() {
            self.render_running_stage(pal, inner_w, inner_h).into_any_element()
        } else if let Some(failure) = &self.failure {
            self.render_failure(pal, failure, cx).into_any_element()
        } else if self.result.is_some() {
            self.render_compare(pal, inner_w, inner_h, cx).into_any_element()
        } else if let Some(input) = &self.input {
            let (w, h) = fit(input.width, input.height, inner_w, inner_h);
            v_flex()
                .id("photo-preview")
                .items_center()
                .gap_3()
                .cursor_pointer()
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_dialog(window, cx)))
                .child(
                    div()
                        .w(px(w))
                        .h(px(h))
                        .rounded_md()
                        .overflow_hidden()
                        .shadow_lg()
                        .child(img(input.image.clone()).size_full()),
                )
                .into_any_element()
        } else {
            self.render_dropzone(pal, cx).into_any_element()
        };

        let warnings = self
            .result
            .as_ref()
            .filter(|r| !r.warnings_dismissed && !r.out.warnings.is_empty() && self.job.is_none())
            .map(|r| r.out.warnings.join(" · "));

        div()
            .id("stage")
            .relative()
            .w(px(stage_w))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(14.))
            .bg(pal.stage)
            .border_1()
            .border_color(pal.border)
            .overflow_hidden()
            .child(dot_grid(pal.stage_dot))
            .when(can_drop, |el| {
                let accent = pal.accent;
                let soft = pal.accent_soft;
                el.drag_over::<ExternalPaths>(move |style, _, _, _| {
                    style.border_color(accent).border_2().bg(soft)
                })
            })
            .child(content)
            .when(self.loading_input, |el| {
                el.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(pal.stage.opacity(0.7))
                        .child(
                            h_flex()
                                .gap_2()
                                .text_color(pal.muted)
                                .child(spinner_icon(pal.accent))
                                .child("Opening photo…"),
                        ),
                )
            })
            .when_some(warnings, |el, text| {
                el.child(
                    div().absolute().top_3().left_3().right_3().child(
                        h_flex()
                            .gap_2()
                            .px_3()
                            .py_2()
                            .rounded_lg()
                            .bg(pal.warn_bg)
                            .border_1()
                            .border_color(pal.warn_border)
                            .text_color(pal.warn_ink)
                            .shadow_sm()
                            .child(Icon::new(IconName::TriangleAlert).size_4().flex_none())
                            .child(div().flex_1().child(text))
                            .child(
                                Button::new("dismiss-warn")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::X))
                                    .tooltip("Dismiss")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(r) = this.result.as_mut() {
                                            r.warnings_dismissed = true;
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
                )
            })
            .when_some(self.notice_element(pal, window, cx), |el, n| el.child(n))
    }

    fn notice_element(&self, pal: Pal, _window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.notice.as_ref()?;
        if n.at.elapsed() > Duration::from_secs(6) {
            return None;
        }
        let reveal = n.reveal.clone();
        Some(
            div()
                .absolute()
                .bottom_4()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    h_flex()
                        .gap_3()
                        .pl_3()
                        .pr_1p5()
                        .py_1p5()
                        .rounded_lg()
                        .bg(if pal.dark { pal.surface } else { pal.ink })
                        .text_color(if pal.dark { pal.ink } else { pal.surface })
                        .shadow_lg()
                        .child(Icon::new(IconName::CircleCheck).size_4().text_color(pal.success))
                        .child(n.text.clone())
                        .when_some(reveal, |el, path| {
                            el.child(
                                div()
                                    .id("reveal")
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_color(pal.accent)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .hover(|s| s.bg(pal.accent_soft))
                                    .child("Show in folder")
                                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| cx.reveal_path(&path))),
                            )
                        })
                        .when(self.notice.as_ref().is_some_and(|n| n.reveal.is_none()), |el| el.pr_3()),
                )
                .into_any_element(),
        )
    }

    fn render_dropzone(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("dropzone")
            .absolute()
            .inset(px(16.))
            .items_center()
            .justify_center()
            .gap_4()
            .rounded(px(10.))
            .border_2()
            .border_dashed()
            .border_color(pal.subtle.opacity(0.55))
            .cursor_pointer()
            .hover(|s| s.border_color(pal.accent).bg(pal.accent_soft))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.open_dialog(window, cx)))
            .child(
                div()
                    .size(px(76.))
                    .rounded(px(20.))
                    .bg(pal.surface)
                    .border_1()
                    .border_color(pal.border)
                    .shadow_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::ImageUp).size(px(34.)).text_color(pal.accent)),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Drop a photo here"),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .text_color(pal.muted)
                            .child("or")
                            .child(
                                div()
                                    .text_color(pal.accent_ink)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("browse your files"),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .mt_2()
                    .children(["PNG", "JPG", "WebP"].map(|f| {
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(pal.surface)
                            .border_1()
                            .border_color(pal.border)
                            .text_xs()
                            .text_color(pal.muted)
                            .child(f)
                    })),
            )
            .child(
                div()
                    .mt_4()
                    .max_w(px(420.))
                    .text_center()
                    .text_xs()
                    .text_color(pal.subtle)
                    .child("Tip: objects, buildings and products with clear edges give the cleanest drawings."),
            )
    }

    fn render_running_stage(&self, pal: Pal, inner_w: f32, inner_h: f32) -> impl IntoElement {
        let Some(input) = &self.input else { return div().into_any_element() };
        let (w, h) = fit(input.width, input.height, inner_w, inner_h);
        let accent = pal.accent;
        let paper = pal.paper;
        let band = 120f32;
        div()
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded_md()
            .overflow_hidden()
            .shadow_lg()
            .child(img(input.image.clone()).size_full().grayscale(true))
            .child(div().absolute().inset_0().bg(paper.opacity(0.42)))
            .child(drafting_grid(accent.opacity(0.10), 28.))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .with_animation(
                        "scan",
                        Animation::new(Duration::from_millis(2800)).repeat().with_easing(ease_in_out).with_max_fps(30.),
                        move |el, t| {
                            // A drafting scan line sweeps down; above it the sheet is "inked"
                            // (lighter veil + bright band), below it the photo waits.
                            let y = -band + t * (h + band * 1.2);
                            el.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px((y + band).max(0.)))
                                    .bottom_0()
                                    .bg(paper.opacity(0.35)),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(y))
                                    .h(px(band))
                                    .bg(linear_gradient(
                                        180.,
                                        linear_color_stop(accent.opacity(0.0), 0.),
                                        linear_color_stop(accent.opacity(0.22), 1.),
                                    )),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .top(px(y + band - 2.))
                                    .h(px(2.))
                                    .bg(accent),
                            )
                        },
                    ),
            )
            .children(corner_marks(accent))
            .into_any_element()
    }

    fn render_compare(&mut self, pal: Pal, inner_w: f32, inner_h: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let res = self.result.as_ref().unwrap();
        let (w, h) = fit(res.out.width.max(1), res.out.height.max(1), inner_w, inner_h);
        if res.drawing_only {
            return div()
                .w(px(w))
                .h(px(h))
                .rounded_md()
                .overflow_hidden()
                .bg(pal.paper)
                .shadow_lg()
                .child(img(res.drawing.clone()).size_full())
                .into_any_element();
        }
        let split = res.split.clamp(0., 1.);
        let sx = split * w;
        let bounds = self.compare_bounds.clone();
        let bounds2 = self.compare_bounds.clone();
        let bounds3 = self.compare_bounds.clone();
        let chip = |text: &'static str| {
            div()
                .px_2()
                .py_0p5()
                .rounded_md()
                .bg(gpui_kit::black().opacity(0.55))
                .text_color(gpui_kit::white())
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(text)
        };
        div()
            .id("compare")
            .relative()
            .w(px(w))
            .h(px(h))
            .rounded_md()
            .overflow_hidden()
            .shadow_lg()
            .cursor(CursorStyle::ResizeLeftRight)
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(img(res.photo.clone()).absolute().size_full())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(sx))
                    .w(px((w - sx).max(0.)))
                    .overflow_hidden()
                    .bg(pal.paper)
                    .child(img(res.drawing.clone()).absolute().top_0().left(px(-sx)).w(px(w)).h(px(h))),
            )
            .child(div().absolute().bottom_3().left_3().child(chip("Photo")))
            .child(div().absolute().bottom_3().right_3().child(chip("Drawing")))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(sx - 1.))
                    .w(px(2.))
                    .bg(gpui_kit::white())
                    .shadow_md(),
            )
            .child(
                div()
                    .absolute()
                    .top(px(h / 2. - 18.))
                    .left(px(sx - 18.))
                    .size(px(36.))
                    .rounded_full()
                    .bg(gpui_kit::white())
                    .border_2()
                    .border_color(pal.accent)
                    .shadow_lg()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::ChevronsLeftRight).size_4().text_color(gpui_kit::rgb(0x171A21))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.set_split(ev.position, bounds2.get(), cx);
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if ev.pressed_button == Some(MouseButton::Left) {
                    this.set_split(ev.position, bounds3.get(), cx);
                }
            }))
            .into_any_element()
    }

    fn set_split(&mut self, pos: Point<Pixels>, bounds: Bounds<Pixels>, cx: &mut Context<Self>) {
        let width = f32::from(bounds.size.width);
        if width <= 1. {
            return;
        }
        if let Some(r) = self.result.as_mut() {
            r.split = (f32::from(pos.x - bounds.origin.x) / width).clamp(0., 1.);
            cx.notify();
        }
    }

    fn render_failure(&self, pal: Pal, failure: &Failure, cx: &mut Context<Self>) -> impl IntoElement {
        let details_open = self.details_open;
        v_flex()
            .w(px(460.))
            .max_w_full()
            .p_6()
            .gap_3()
            .rounded_xl()
            .bg(pal.surface)
            .border_1()
            .border_color(pal.border)
            .shadow_lg()
            .child(
                div()
                    .size(px(44.))
                    .rounded_full()
                    .bg(pal.danger_bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Icon::new(IconName::CircleAlert).size_5().text_color(pal.danger)),
            )
            .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child(failure.title.clone()))
            .child(div().text_color(pal.muted).child(failure.message.clone()))
            .child(
                h_flex()
                    .id("details-toggle")
                    .gap_1()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(pal.muted)
                    .hover(|s| s.text_color(pal.ink))
                    .child(
                        Icon::new(if details_open { IconName::ChevronDown } else { IconName::ChevronRight })
                            .size_3p5(),
                    )
                    .child(if details_open { "Hide technical details" } else { "Show technical details" })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.details_open = !this.details_open;
                        cx.notify();
                    })),
            )
            .when(details_open, |el| {
                el.child(
                    div()
                        .id("details")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .p_3()
                        .rounded_md()
                        .bg(pal.surface_2)
                        .border_1()
                        .border_color(pal.border)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .text_color(pal.muted)
                        .child(failure.details.clone()),
                )
                .child({
                    let details = failure.details.clone();
                    Button::new("copy-details")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(IconName::Copy))
                        .label("Copy details")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(details.clone()));
                            this.show_notice("Details copied to the clipboard", None, cx);
                        }))
                })
            })
            .child(
                h_flex()
                    .gap_2()
                    .mt_2()
                    .when(self.input.is_some(), |el| {
                        el.child(
                            Button::new("retry")
                                .primary()
                                .label("Try again")
                                .disabled(self.job.is_some())
                                .icon(Icon::new(IconName::RotateCcw))
                                .on_click(cx.listener(|this, _, _, cx| this.start_convert(false, cx))),
                        )
                    })
                    .child(
                        Button::new("other-photo")
                            .outline()
                            .label("Choose another photo")
                            .on_click(cx.listener(|this, _, window, cx| this.new_photo(window, cx))),
                    ),
            )
    }

    // ------------------------------------------------------------- side panel

    fn render_side(&mut self, pal: Pal, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content: AnyElement = if self.job.is_some() {
            self.render_progress_panel(pal, cx).into_any_element()
        } else if self.result.is_some() {
            self.render_result_panel(pal, cx).into_any_element()
        } else {
            self.render_options_panel(pal, window, cx).into_any_element()
        };
        v_flex()
            .id("side")
            .w(px(SIDE_W))
            .flex_none()
            .h_full()
            .child(content)
    }

    fn render_options_panel(&mut self, pal: Pal, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let has_input = self.input.is_some() && !self.loading_input;
        v_flex()
            .gap_4()
            .size_full()
            .child(
                v_flex()
                    .id("side-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_4()
                    .pr_0p5()
            .child(
                card(pal)
                    .child(section_title(pal, "Photo"))
                    .child(match &self.input {
                        Some(p) => h_flex()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(44.))
                                    .flex_none()
                                    .rounded_md()
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(pal.border)
                                    .child(img(p.image.clone()).size_full().object_fit(ObjectFit::Cover)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().font_weight(FontWeight::MEDIUM).child(p.name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(pal.muted)
                                            .child(format!("{} × {} px", p.width, p.height)),
                                    ),
                            )
                            .child(
                                Button::new("change-photo")
                                    .ghost()
                                    .small()
                                    .label("Change")
                                    .on_click(cx.listener(|this, _, window, cx| this.open_dialog(window, cx))),
                            )
                            .into_any_element(),
                        None => div()
                            .text_color(pal.muted)
                            .child("No photo yet. Drop one on the canvas or click it to browse.")
                            .into_any_element(),
                    }),
            )
            .child(
                card(pal)
                    .gap_4()
                    .child(section_title(pal, "Drawing"))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(div().font_weight(FontWeight::MEDIUM).child("Quality"))
                                    .child(
                                        div()
                                            .id("quality-help")
                                            .text_color(pal.subtle)
                                            .hover(|s| s.text_color(pal.ink))
                                            .child(Icon::new(IconName::CircleQuestionMark).size_3p5())
                                            .tooltip(|window, cx| {
                                                Tooltip::new(QUALITY_HELP).build(window, cx)
                                            }),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .p_0p5()
                                    .rounded_md()
                                    .bg(pal.surface_2)
                                    .border_1()
                                    .border_color(pal.border)
                                    .child(segment(pal, "q-standard", "Standard", !self.draft, cx.listener(
                                        |this, _: &ClickEvent, window, cx| this.set_draft(false, window, cx),
                                    )))
                                    .child(segment(pal, "q-draft", "Draft (faster)", self.draft, cx.listener(
                                        |this, _: &ClickEvent, window, cx| this.set_draft(true, window, cx),
                                    ))),
                            ),
                    )
                    .child(option_row(
                        pal,
                        "detailed",
                        "Detailed",
                        "More lines and finer detail. Slightly slower, best for intricate subjects.",
                        self.detailed,
                        cx.listener(|this, v: &bool, window, cx| {
                            let untouched = !this.advanced_customised(cx);
                            this.detailed = *v;
                            if untouched {
                                this.sync_sliders(window, cx);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(option_row(
                        pal,
                        "cutout",
                        "Cutout",
                        "Removes the background and draws only the main subject, with an outline layer.",
                        self.cutout,
                        cx.listener(|this, v: &bool, _, cx| {
                            this.cutout = *v;
                            cx.notify();
                        }),
                    )),
            )
            .child(self.render_advanced(pal, window, cx))
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        Button::new("convert")
                            .primary()
                            .large()
                            .w_full()
                            .icon(Icon::new(IconName::WandSparkles))
                            .label("Convert to drawing")
                            .disabled(!has_input || self.job.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.start_convert(false, cx))),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_xs()
                            .text_color(pal.subtle)
                            .child(if has_input {
                                "Runs on this PC's GPU · usually under a minute"
                            } else {
                                "Add a photo to begin"
                            }),
                    ),
            )
    }

    fn render_advanced(&mut self, pal: Pal, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let open = self.advanced_open;
        let strength = self.strength_value(cx);
        let steps = self.steps_value(cx);
        let customised = self.advanced_customised(cx);
        card(pal)
            .gap_0()
            .p_0()
            .child(
                h_flex()
                    .id("adv-header")
                    .px_4()
                    .py_3()
                    .gap_2()
                    .cursor_pointer()
                    .rounded_lg()
                    .hover(|s| s.bg(pal.surface_2))
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.advanced_open = !this.advanced_open;
                        cx.notify();
                    }))
                    .child(Icon::new(IconName::SlidersHorizontal).size_4().text_color(pal.muted))
                    .child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Advanced"))
                    .when(customised, |el| {
                        el.child(
                            div()
                                .px_1p5()
                                .rounded_sm()
                                .bg(pal.accent_soft)
                                .text_color(pal.accent_ink)
                                .text_xs()
                                .child("custom"),
                        )
                    })
                    .child(
                        Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight })
                            .size_4()
                            .text_color(pal.muted),
                    ),
            )
            .when(open, |el| {
                el.child(
                    v_flex()
                        .px_4()
                        .pb_4()
                        .pt_1()
                        .gap_4()
                        .child(
                            v_flex()
                                .gap_2()
                                .child(field_label(pal, "Seed", None))
                                .child(
                                    h_flex()
                                        .gap_1()
                                        .p_0p5()
                                        .rounded_md()
                                        .bg(pal.surface_2)
                                        .border_1()
                                        .border_color(pal.border)
                                        .child(segment(pal, "seed-random", "Random", !self.fixed_seed, cx.listener(
                                            |this, _: &ClickEvent, _, cx| {
                                                this.fixed_seed = false;
                                                this.seed_error = None;
                                                cx.notify();
                                            },
                                        )))
                                        .child(segment(pal, "seed-fixed", "Fixed", self.fixed_seed, cx.listener(
                                            |this, _: &ClickEvent, _, cx| {
                                                this.fixed_seed = true;
                                                cx.notify();
                                            },
                                        ))),
                                )
                                .when(self.fixed_seed, |el| el.child(Input::new(&self.seed_input).small()))
                                .when_some(self.seed_error.clone(), |el, e| {
                                    el.child(div().text_xs().text_color(pal.danger).child(e))
                                }),
                        )
                        .child(
                            v_flex()
                                .gap_2()
                                .child(field_label(pal, "Control strength", Some(format!("{strength:.2}"))))
                                .child(Slider::new(&self.strength))
                                .child(hint(pal, "How closely the drawing follows the photo's shapes.")),
                        )
                        .child(
                            v_flex()
                                .gap_2()
                                .child(field_label(pal, "Steps", Some(format!("{steps}"))))
                                .child(Slider::new(&self.steps))
                                .child(hint(pal, "More steps refine the drawing but take longer.")),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("load-tuning")
                                        .outline()
                                        .small()
                                        .icon(Icon::new(IconName::FileBraces))
                                        .label("Load tuning JSON…")
                                        .on_click(cx.listener(|this, _, window, cx| this.load_tuning(window, cx))),
                                )
                                .child(div().flex_1())
                                .child(
                                    Button::new("reset-adv")
                                        .ghost()
                                        .small()
                                        .label("Reset")
                                        .disabled(!customised)
                                        .on_click(cx.listener(|this, _, window, cx| this.reset_advanced(window, cx))),
                                ),
                        )
                        .when_some(self.tuning_file.as_ref().map(|(n, _)| n.clone()), |el, name| {
                            el.child(
                                h_flex()
                                    .gap_1p5()
                                    .text_xs()
                                    .text_color(pal.muted)
                                    .child(Icon::new(IconName::FileBraces).size_3p5())
                                    .child(div().flex_1().truncate().child(name))
                                    .child(
                                        Button::new("clear-tuning")
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(IconName::X))
                                            .tooltip("Stop using this file")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.tuning_file = None;
                                                this.sync_sliders(window, cx);
                                                cx.notify();
                                            })),
                                    ),
                            )
                        }),
                )
            })
    }

    fn render_progress_panel(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let job = self.job.as_ref().unwrap();
        let stage = job.stage();
        let overall = job.overall();
        let cancelling = job.is_cancelling();
        let plan = job.plan();
        let cur_ix = plan.iter().position(|s| *s == stage).unwrap_or(0);
        let detail_left: SharedString = job
            .step_text()
            .or_else(|| job.last.as_ref().and_then(|p| p.detail.as_deref().map(capitalize)))
            .unwrap_or_else(|| format!("{:.0}%", overall * 100.))
            .into();
        let eta: Option<SharedString> = job.eta().map(|d| format!("about {} left", fmt_eta(d)).into());

        v_flex()
            .gap_4()
            .size_full()
            .child(
                v_flex()
                    .id("side-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_4()
                    .pr_0p5()
            .child(
                card(pal)
                    .gap_4()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(section_title(pal, if cancelling { "Cancelling…" } else { "Converting" }))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(pal.muted)
                                    .child(Icon::new(IconName::Timer).size_3p5())
                                    .child(fmt_duration(job.elapsed())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{}…", stage.label())),
                    )
                    .child(ProgressBar::new("progress").value(overall * 100.))
                    .child(
                        h_flex()
                            .justify_between()
                            .text_xs()
                            .text_color(pal.muted)
                            .child(detail_left)
                            .children(eta),
                    ),
            )
            .child(
                card(pal).gap_2p5().child(section_title(pal, "Steps")).children(
                    plan.iter().enumerate().map(|(i, s)| {
                        let (icon, color, weight) = if i < cur_ix {
                            (Icon::new(IconName::CircleCheck).size_4().text_color(pal.success).into_any_element(), pal.muted, FontWeight::NORMAL)
                        } else if i == cur_ix {
                            (spinner_icon(pal.accent).into_any_element(), pal.ink, FontWeight::SEMIBOLD)
                        } else {
                            (
                                div()
                                    .size(px(16.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(div().size(px(6.)).rounded_full().bg(pal.subtle.opacity(0.6)))
                                    .into_any_element(),
                                pal.subtle,
                                FontWeight::NORMAL,
                            )
                        };
                        h_flex()
                            .gap_2p5()
                            .child(icon)
                            .child(div().text_color(color).font_weight(weight).child(s.label()))
                    }),
                ),
            )
            )
            .child(
                Button::new("cancel")
                    .outline()
                    .large()
                    .w_full()
                    .icon(Icon::new(IconName::X))
                    .label(if cancelling { "Cancelling…" } else { "Cancel" })
                    .disabled(cancelling)
                    .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
            )
    }

    fn render_result_panel(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let res = self.result.as_ref().unwrap();
        let seed = res.out.seed;
        v_flex()
            .gap_4()
            .size_full()
            .child(
                v_flex()
                    .id("side-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_4()
                    .pr_0p5()
            .child(
                card(pal)
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Icon::new(IconName::CircleCheck).size_5().text_color(pal.success))
                            .child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).child("Drawing ready")),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(pal.muted)
                            .child(meta_row(pal, "Size", format!("{} × {} px", res.out.width, res.out.height)))
                            .child(meta_row(pal, "Seed", seed.to_string()))
                            .child(meta_row(pal, "Time", fmt_duration(res.took))),
                    )
                    .child(
                        div()
                            .id("keep-seed")
                            .text_xs()
                            .text_color(pal.accent_ink)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child("Reuse this seed")
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.fixed_seed = true;
                                this.advanced_open = true;
                                this.seed_input.update(cx, |s, cx| s.set_value(seed.to_string(), window, cx));
                                this.show_notice(format!("Seed {seed} will be used next time"), None, cx);
                            })),
                    ),
            )
            .child(
                card(pal)
                    .gap_2()
                    .child(section_title(pal, "Export"))
                    .child(
                        Button::new("save-svg")
                            .primary()
                            .w_full()
                            .icon(Icon::new(IconName::Download))
                            .label("Save SVG")
                            .on_click(cx.listener(|this, _, window, cx| this.save("svg", window, cx))),
                    )
                    .child(
                        Button::new("save-dxf")
                            .outline()
                            .w_full()
                            .icon(Icon::new(IconName::Download))
                            .label("Save DXF")
                            .on_click(cx.listener(|this, _, window, cx| this.save("dxf", window, cx))),
                    )
                    .child(hint(pal, "SVG for illustration tools, DXF (R2000) for CAD.")),
            )
            .child(
                card(pal).child(
                    h_flex()
                        .justify_between()
                        .child(
                            v_flex()
                                .child(div().font_weight(FontWeight::MEDIUM).child("Drawing only"))
                                .child(hint(pal, "Hide the photo comparison")),
                        )
                        .child(
                            Switch::new("drawing-only")
                                .checked(res.drawing_only)
                                .on_change(cx.listener(|this, v: &bool, _, cx| {
                                    if let Some(r) = this.result.as_mut() {
                                        r.drawing_only = *v;
                                    }
                                    cx.notify();
                                })),
                        ),
                ),
            )
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        Button::new("again")
                            .outline()
                            .w_full()
                            .icon(Icon::new(IconName::Dices))
                            .label("Convert again (new seed)")
                            .disabled(self.job.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.start_convert(true, cx))),
                    )
                    .child(
                        Button::new("new-photo")
                            .ghost()
                            .w_full()
                            .icon(Icon::new(IconName::ImagePlus))
                            .label("New photo")
                            .on_click(cx.listener(|this, _, window, cx| this.new_photo(window, cx))),
                    ),
            )
    }

    // ------------------------------------------------------------------ setup

    fn render_setup(&self, pal: Pal, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .runtime
            .as_ref()
            .map(|r| r.root.display().to_string())
            .unwrap_or_else(|| "<TracePix folder>\\runtime".into());
        div().flex_1().flex().items_center().justify_center().p_8().child(
            v_flex()
                .w(px(600.))
                .max_w_full()
                .p_8()
                .gap_4()
                .rounded_xl()
                .bg(pal.surface)
                .border_1()
                .border_color(pal.border)
                .shadow_lg()
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            div()
                                .size(px(44.))
                                .rounded_full()
                                .bg(pal.warn_bg)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(Icon::new(IconName::TriangleAlert).size_5().text_color(pal.warn_ink)),
                        )
                        .child(
                            v_flex()
                                .child(div().text_lg().font_weight(FontWeight::SEMIBOLD).child("Finish setting up TracePix"))
                                .child(
                                    div()
                                        .text_color(pal.muted)
                                        .child("Some of the AI model files TracePix needs are missing."),
                                ),
                        ),
                )
                .child(
                    v_flex()
                        .id("missing")
                        .max_h(px(220.))
                        .overflow_y_scroll()
                        .p_3()
                        .gap_1()
                        .rounded_md()
                        .bg(pal.surface_2)
                        .border_1()
                        .border_color(pal.border)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .children(self.setup_missing.iter().map(|m| {
                            // Show paths relative to the runtime folder; the folder is named below.
                            let shown = m.replace(&format!("{root}\\"), "").replace(&format!("{root}/"), "");
                            h_flex()
                                .gap_2()
                                .items_start()
                                .child(Icon::new(IconName::X).size_3p5().flex_none().mt_0p5().text_color(pal.danger))
                                .child(div().flex_1().min_w_0().child(shown))
                        })),
                )
                .child(
                    div().text_color(pal.muted).child(format!(
                        "TracePix looks for its runtime folder in: {root}. Reinstall TracePix, or copy the complete \
                         \"runtime\" folder from the download next to TracePix.exe, then check again."
                    )),
                )
                .child(
                    h_flex().gap_2().child(
                        Button::new("recheck")
                            .primary()
                            .icon(Icon::new(IconName::RotateCcw))
                            .label("Check again")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.check_runtime();
                                cx.notify();
                            })),
                    ),
                ),
        )
    }
}

// ================================================================ small helpers

fn fit(iw: u32, ih: u32, max_w: f32, max_h: f32) -> (f32, f32) {
    let (iw, ih) = (iw.max(1) as f32, ih.max(1) as f32);
    let s = (max_w / iw).min(max_h / ih);
    ((iw * s).floor().max(1.), (ih * s).floor().max(1.))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

fn fmt_eta(d: Duration) -> String {
    let s = d.as_secs().max(1);
    if s >= 60 { format!("{} min {} s", s / 60, s % 60) } else { format!("{s} s") }
}

fn card(pal: Pal) -> Div {
    v_flex()
        .p_4()
        .gap_3()
        .rounded_lg()
        .bg(pal.surface)
        .border_1()
        .border_color(pal.border)
        .shadow_xs()
}

fn section_title(pal: Pal, text: &'static str) -> impl IntoElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(pal.subtle)
        .child(text.to_uppercase())
}

fn hint(pal: Pal, text: &'static str) -> impl IntoElement {
    div().text_xs().text_color(pal.subtle).child(text)
}

fn field_label(pal: Pal, text: &'static str, value: Option<String>) -> impl IntoElement {
    h_flex()
        .justify_between()
        .child(div().font_weight(FontWeight::MEDIUM).child(text))
        .when_some(value, |el, v| {
            el.child(
                div()
                    .px_1p5()
                    .rounded_sm()
                    .bg(pal.surface_2)
                    .border_1()
                    .border_color(pal.border)
                    .text_xs()
                    .text_color(pal.muted)
                    .child(v),
            )
        })
}

fn meta_row(pal: Pal, k: &'static str, v: String) -> impl IntoElement {
    h_flex()
        .justify_between()
        .child(div().text_color(pal.subtle).child(k))
        .child(div().text_color(pal.ink).child(v))
}

fn option_row(
    pal: Pal,
    id: &'static str,
    label: &'static str,
    help: &'static str,
    checked: bool,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(div().font_weight(FontWeight::MEDIUM).child(label))
        .child(
            div()
                .id(SharedString::from(format!("{id}-help")))
                .text_color(pal.subtle)
                .hover(|s| s.text_color(pal.ink))
                .child(Icon::new(IconName::CircleQuestionMark).size_3p5())
                .tooltip(move |window, cx| Tooltip::new(help).build(window, cx)),
        )
        .child(div().flex_1())
        .child(Switch::new(id).checked(checked).accessibility_label(label).on_change(on_change))
}

fn segment(
    pal: Pal,
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .py_1()
        .rounded(px(5.))
        .text_center()
        .text_xs()
        .cursor_pointer()
        .when(active, |el| {
            el.bg(pal.surface).text_color(pal.ink).font_weight(FontWeight::SEMIBOLD).shadow_xs()
        })
        .when(!active, |el| el.text_color(pal.muted).hover(|s| s.text_color(pal.ink)))
        .child(label)
        .on_click(on_click)
}

fn spinner_icon(color: Hsla) -> impl IntoElement {
    Icon::new(IconName::LoaderCircle).size_4().text_color(color).with_animation(
        "spin",
        Animation::new(Duration::from_millis(900)).repeat().with_max_fps(30.),
        |icon, t| icon.transform(Transformation::rotate(percentage(t))),
    )
}

/// Subtle dotted "drawing board" background.
fn dot_grid(color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let step = 22.;
            let o = bounds.origin;
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut y = 11.;
            while y < h {
                let mut x = 11.;
                while x < w {
                    window.paint_quad(fill(
                        Bounds::new(point(o.x + px(x), o.y + px(y)), size(px(1.5), px(1.5))),
                        color,
                    ));
                    x += step;
                }
                y += step;
            }
        },
    )
    .absolute()
    .size_full()
}

/// Fine drafting grid drawn over the photo while it is being traced.
fn drafting_grid(color: Hsla, step: f32) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let o = bounds.origin;
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let mut x = step;
            while x < w {
                window.paint_quad(fill(Bounds::new(point(o.x + px(x), o.y), size(px(1.), px(h))), color));
                x += step;
            }
            let mut y = step;
            while y < h {
                window.paint_quad(fill(Bounds::new(point(o.x, o.y + px(y)), size(px(w), px(1.))), color));
                y += step;
            }
        },
    )
    .absolute()
    .size_full()
}

/// Crop-mark brackets in the four corners of the sheet.
fn corner_marks(color: Hsla) -> Vec<Div> {
    let l = px(18.);
    let base = || div().absolute().w(l).h(l).border_color(color);
    vec![
        base().top_2().left_2().border_t_2().border_l_2(),
        base().top_2().right_2().border_t_2().border_r_2(),
        base().bottom_2().left_2().border_b_2().border_l_2(),
        base().bottom_2().right_2().border_b_2().border_r_2(),
    ]
}

// ================================================================ error mapping

fn friendly_error(err: &anyhow::Error) -> Failure {
    let details = format!("{err:#}");
    let lower = details.to_lowercase();
    let mem = ["out of memory", "capacity exceeded", "failed to allocate", "vram", "cudaerrormemory"];
    let (title, message) = if mem.iter().any(|m| lower.contains(m)) {
        (
            "Not enough memory to draw",
            "Close other GPU- or memory-heavy apps (games, video editors, other AI tools) and try again. Turning off Detailed also helps.",
        )
    } else if lower.contains("decode") || lower.contains("unsupported") || lower.contains("format") {
        ("We couldn't read that photo", "Try saving it as a PNG or JPG and converting again.")
    } else if lower.contains("not found") || lower.contains("no such file") || lower.contains("missing") {
        (
            "A TracePix file is missing",
            "Part of the TracePix runtime could not be found. Reinstalling TracePix usually fixes this.",
        )
    } else if lower.contains("sd-cli") || lower.contains("drawing engine") || lower.contains("exit code") {
        (
            "The drawing engine stopped unexpectedly",
            "This is usually temporary. Try again; if it keeps happening, restart TracePix.",
        )
    } else {
        ("Something went wrong while drawing", "Please try again. If it keeps failing, try a different photo.")
    };
    Failure { title: title.into(), message: message.into(), details }
}

// ================================================================ tuning JSON

/// Any subset of the `Tuning` fields (see tracepix-core `Tuning::from_json_str`).
fn tuning_from_json(text: &str) -> anyhow::Result<Tuning> {
    Tuning::from_json_str(text)
}
