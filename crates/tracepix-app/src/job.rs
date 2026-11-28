//! Background conversion job: runs the blocking `convert` on its own thread and
//! exposes progress/outcome through a mutex that the UI polls on a timer.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::tpx::{self, CancelFlag, ConvertOptions, ConvertOutput, Progress, Runtime, Stage};

#[derive(Default)]
struct Shared {
    progress: Option<Progress>,
    outcome: Option<anyhow::Result<ConvertOutput>>,
}

pub struct Job {
    pub started: Instant,
    pub cancel: CancelFlag,
    pub cutout: bool,
    pub steps: u32,
    shared: Arc<Mutex<Shared>>,
    /// Last progress seen by the UI, plus when its stage began (for ETA).
    pub last: Option<Progress>,
    pub stage_started: Instant,
    pub stages_seen: Vec<Stage>,
}

impl Job {
    pub fn start(runtime: Runtime, input: PathBuf, opts: ConvertOptions, steps: u32) -> Job {
        let cancel: CancelFlag = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(Shared::default()));
        let cutout = opts.cutout;
        {
            let shared = shared.clone();
            let cancel = cancel.clone();
            std::thread::Builder::new()
                .name("tracepix-convert".into())
                .spawn(move || {
                    let progress_sink = shared.clone();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        tpx::convert(&runtime, &input, &opts, cancel, move |p: Progress| {
                            if let Ok(mut s) = progress_sink.lock() {
                                s.progress = Some(p);
                            }
                        })
                    }))
                    .unwrap_or_else(|panic| {
                        let msg = panic
                            .downcast_ref::<String>()
                            .cloned()
                            .or_else(|| panic.downcast_ref::<&str>().map(|s| s.to_string()))
                            .unwrap_or_else(|| "unknown panic".into());
                        Err(anyhow::anyhow!("internal error in the converter: {msg}"))
                    });
                    if let Ok(mut s) = shared.lock() {
                        s.outcome = Some(result);
                    }
                })
                .expect("spawn conversion thread");
        }
        Job {
            started: Instant::now(),
            cancel,
            cutout,
            steps,
            shared,
            last: None,
            stage_started: Instant::now(),
            stages_seen: Vec::new(),
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelling(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Pulls the latest progress. Returns the outcome once the worker finished.
    pub fn poll(&mut self) -> Option<anyhow::Result<ConvertOutput>> {
        let (progress, outcome) = match self.shared.lock() {
            Ok(mut s) => (s.progress.take(), s.outcome.take()),
            Err(_) => (None, Some(Err(anyhow::anyhow!("conversion worker crashed")))),
        };
        if let Some(p) = progress {
            if self.last.as_ref().map(|l| l.stage) != Some(p.stage) {
                self.stage_started = Instant::now();
                if !self.stages_seen.contains(&p.stage) {
                    self.stages_seen.push(p.stage);
                }
            }
            self.last = Some(p);
        }
        outcome
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn stage(&self) -> Stage {
        self.last.as_ref().map(|p| p.stage).unwrap_or(Stage::Loading)
    }

    /// Stages shown in the checklist, in pipeline order.
    pub fn plan(&self) -> Vec<Stage> {
        let mut v = vec![Stage::Loading];
        if self.cutout {
            v.push(Stage::Cutout);
        }
        v.extend([Stage::Sketching, Stage::LoadingModel, Stage::Drawing, Stage::Vectorizing]);
        v
    }

    /// Overall progress 0..1, weighting the stages by their typical duration.
    pub fn overall(&self) -> f32 {
        let weights: &[(Stage, f32)] = &[
            (Stage::Loading, 0.03),
            (Stage::Cutout, 0.05),
            (Stage::Sketching, 0.07),
            (Stage::LoadingModel, 0.15),
            (Stage::Drawing, 0.62),
            (Stage::Vectorizing, 0.08),
        ];
        let plan = self.plan();
        let total: f32 = weights.iter().filter(|(s, _)| plan.contains(s)).map(|(_, w)| w).sum();
        let cur = self.stage();
        if cur == Stage::Done {
            return 1.0;
        }
        let mut acc = 0.0;
        for (s, w) in weights.iter().filter(|(s, _)| plan.contains(s)) {
            if *s == cur {
                let f = self.last.as_ref().and_then(|p| p.fraction).unwrap_or(0.0).clamp(0.0, 1.0);
                acc += w * f;
                break;
            }
            acc += w;
        }
        (acc / total).clamp(0.0, 1.0)
    }

    /// "Step 7 / 25" for the drawing stage (from core's "step 7/25 · ETA 9s" detail,
    /// falling back to the fraction).
    pub fn step_text(&self) -> Option<String> {
        let p = self.last.as_ref()?;
        if p.stage != Stage::Drawing {
            return None;
        }
        if let Some((cur, total)) = p.detail.as_deref().and_then(parse_step) {
            return Some(format!("Step {cur} / {total}"));
        }
        let f = p.fraction?;
        if f >= 1.0 {
            return None;
        }
        let step = (f * self.steps as f32).round() as u32;
        Some(format!("Step {} / {}", step.min(self.steps), self.steps))
    }

    /// Remaining time: core's sampler ETA while drawing, else from the stage's own pace.
    pub fn eta(&self) -> Option<Duration> {
        let p = self.last.as_ref()?;
        if let Some(secs) = p.detail.as_deref().and_then(parse_eta) {
            return Some(Duration::from_secs(secs));
        }
        let f = p.fraction?;
        if !(0.04..1.0).contains(&f) {
            return None;
        }
        let t = self.stage_started.elapsed().as_secs_f32();
        Some(Duration::from_secs_f32(t * (1.0 - f) / f))
    }
}

fn parse_step(d: &str) -> Option<(u32, u32)> {
    let rest = d.strip_prefix("step ")?;
    let tok = rest.split_whitespace().next()?;
    let (a, b) = tok.split_once('/')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn parse_eta(d: &str) -> Option<u64> {
    let i = d.find("ETA ")?;
    let num: String = d[i + 4..].chars().take_while(|c| c.is_ascii_digit()).collect();
    num.parse().ok()
}

pub fn fmt_duration(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 60 { format!("{}:{:02}", s / 60, s % 60) } else { format!("0:{:02}", s) }
}
