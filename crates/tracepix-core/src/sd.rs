//! stable-diffusion.cpp sidecar (`sd-cli.exe`): command building, process control
//! (hidden window, cancellation by killing the child), progress parsing and error capture.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use anyhow::{Result, anyhow, bail};

use crate::api::CancelFlag;

/// One sd-cli invocation (txt2img + ControlNet, optionally img2img).
#[derive(Clone, Debug)]
pub struct SdJob {
    pub exe: PathBuf,
    pub model: PathBuf,
    pub control_net: PathBuf,
    pub control_image: PathBuf,
    /// img2img init image and strength.
    pub init_image: Option<(PathBuf, f32)>,
    pub prompt: String,
    pub negative_prompt: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg_scale: f32,
    pub control_strength: f32,
    pub sampler: String,
    pub scheduler: String,
    pub seed: u64,
    pub vae_tiling: bool,
    pub extra_args: Vec<String>,
    pub output: PathBuf,
}

impl SdJob {
    pub fn args(&self) -> Vec<OsString> {
        let mut a: Vec<OsString> = Vec::new();
        let mut push = |k: &str, v: OsString| {
            a.push(k.into());
            a.push(v);
        };
        push("-M", "img_gen".into());
        push("-m", self.model.clone().into());
        push("--control-net", self.control_net.clone().into());
        push("--control-image", self.control_image.clone().into());
        push("--control-strength", fmt(self.control_strength).into());
        if let Some((init, strength)) = &self.init_image {
            push("-i", init.clone().into());
            push("--strength", fmt(*strength).into());
        }
        push("-p", self.prompt.clone().into());
        if !self.negative_prompt.is_empty() {
            push("-n", self.negative_prompt.clone().into());
        }
        push("-W", self.width.to_string().into());
        push("-H", self.height.to_string().into());
        push("--steps", self.steps.to_string().into());
        push("--cfg-scale", fmt(self.cfg_scale).into());
        if !self.sampler.is_empty() {
            push("--sampling-method", self.sampler.clone().into());
        }
        if !self.scheduler.is_empty() {
            push("--scheduler", self.scheduler.clone().into());
        }
        // sd-cli takes a signed 64-bit seed; -1 would mean random.
        push("-s", (self.seed & 0x7FFF_FFFF_FFFF_FFFF).to_string().into());
        push("-o", self.output.clone().into());
        if self.vae_tiling {
            a.push("--vae-tiling".into());
        }
        a.push("--disable-image-metadata".into());
        a.extend(self.extra_args.iter().map(OsString::from));
        a
    }

    /// Human-readable command line (for logs / debugging).
    pub fn command_line(&self) -> String {
        let mut s = quote(&self.exe.to_string_lossy());
        for a in self.args() {
            s.push(' ');
            s.push_str(&quote(&a.to_string_lossy()));
        }
        s
    }
}

fn fmt(v: f32) -> String {
    let s = format!("{v:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn quote(s: &str) -> String {
    if s.is_empty() || s.contains(|c: char| c.is_whitespace() || c == '"') { format!("\"{}\"", s.replace('"', "\\\"")) } else { s.to_string() }
}

// ------------------------------------------------------------------ progress parsing

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarKind {
    /// Weight loading (speed in MB/s or GB/s).
    Loading,
    /// Sampling / decoding steps (it/s or s/it).
    Steps,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProgressLine {
    pub kind: BarKind,
    pub current: u32,
    pub total: u32,
    /// Speed text as printed, e.g. "1.85it/s".
    pub speed: String,
    /// ETA in seconds when printed.
    pub eta_secs: Option<u32>,
}

/// Remove ANSI escape sequences (CSI ... letter).
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') {
                it.next();
                for d in it.by_ref() {
                    if d.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(c);
    }
    out
}

/// Parse one `\r`-separated sd-cli progress segment, e.g.
/// `|==========>         | 7/25 - 1.85it/s - ETA 00:09` or
/// `|##########          | 512/1130 - 820.25MB/s`.
pub fn parse_progress_line(raw: &str) -> Option<ProgressLine> {
    let line = strip_ansi(raw);
    let bar_end = line.rfind('|')?;
    let rest = line[bar_end + 1..].trim();
    let (frac, tail) = rest.split_once(" - ").unwrap_or((rest, ""));
    let (cur, tot) = frac.trim().split_once('/')?;
    let current: u32 = cur.trim().parse().ok()?;
    let total: u32 = tot.trim().parse().ok()?;
    if total == 0 {
        return None;
    }
    let mut parts = tail.split(" - ").map(str::trim);
    let speed = parts.next().unwrap_or("").to_string();
    let kind = if speed.ends_with("MB/s") || speed.ends_with("GB/s") || speed.ends_with("KB/s") || speed.ends_with("B/s") && !speed.ends_with("it/s") {
        BarKind::Loading
    } else if speed.ends_with("it/s") || speed.ends_with("s/it") {
        BarKind::Steps
    } else if line.contains('#') {
        BarKind::Loading
    } else {
        BarKind::Steps
    };
    let mut eta_secs = None;
    for p in parts {
        if let Some(t) = p.strip_prefix("ETA") {
            let nums: Vec<u32> = t.trim().split(':').filter_map(|v| v.trim().parse().ok()).collect();
            eta_secs = nums.iter().copied().reduce(|a, b| a * 60 + b);
        }
    }
    Some(ProgressLine { kind, current, total, speed, eta_secs })
}

/// Split a byte stream into segments on `\r` and `\n` (keeps a partial tail).
#[derive(Default)]
pub struct LineSplitter {
    buf: Vec<u8>,
}

impl LineSplitter {
    pub fn push(&mut self, data: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        for &b in data {
            if b == b'\r' || b == b'\n' {
                if !self.buf.is_empty() {
                    out.push(String::from_utf8_lossy(&self.buf).into_owned());
                    self.buf.clear();
                }
            } else {
                self.buf.push(b);
            }
        }
        out
    }
    pub fn finish(&mut self) -> Option<String> {
        if self.buf.is_empty() {
            None
        } else {
            let s = String::from_utf8_lossy(&self.buf).into_owned();
            self.buf.clear();
            Some(s)
        }
    }
}

// ------------------------------------------------------------------ running

#[derive(Clone, Debug, PartialEq)]
pub enum SdEvent {
    /// Loading weights: fraction 0..1.
    Loading(f32),
    /// Diffusion step `current`/`total`.
    Step { current: u32, total: u32, eta_secs: Option<u32>, speed: String },
    /// After sampling (VAE decode etc.).
    Finishing,
    /// Any other log line (stdout/stderr).
    Log(String),
}

/// Error returned when the run was cancelled through the cancel flag.
#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}
impl std::error::Error for Cancelled {}

/// Interprets progress lines from one sd-cli run into events.
pub struct ProgressTracker {
    /// Expected number of sampling steps (img2img runs `steps * strength`).
    steps: u32,
    sampling_done: bool,
    seen_steps: bool,
}

impl ProgressTracker {
    pub fn new(steps: u32) -> Self {
        Self { steps, sampling_done: false, seen_steps: false }
    }

    pub fn feed(&mut self, segment: &str) -> SdEvent {
        match parse_progress_line(segment) {
            // weights loaded lazily after sampling (e.g. the VAE) belong to "finishing"
            Some(p) if p.kind == BarKind::Loading && self.seen_steps => SdEvent::Finishing,
            Some(p) if p.kind == BarKind::Loading => SdEvent::Loading(p.current as f32 / p.total as f32),
            Some(p) => {
                let is_sampling = !self.sampling_done && p.total.abs_diff(self.steps) <= 1;
                if is_sampling {
                    self.seen_steps = true;
                    if p.current >= p.total {
                        self.sampling_done = true;
                    }
                    SdEvent::Step { current: p.current, total: p.total, eta_secs: p.eta_secs, speed: p.speed }
                } else if self.seen_steps {
                    SdEvent::Finishing
                } else {
                    SdEvent::Loading(p.current as f32 / p.total as f32)
                }
            }
            None => SdEvent::Log(strip_ansi(segment).trim().to_string()),
        }
    }
}

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn hide_window(_: &mut Command) {}

/// Run sd-cli to completion. Kills the child when `cancel` is set (returns [`Cancelled`]).
/// On failure the error carries the last log lines.
pub fn run(job: &SdJob, cancel: &CancelFlag, on_event: &dyn Fn(SdEvent)) -> Result<()> {
    if !job.exe.exists() {
        bail!("sd-cli not found at {}", job.exe.display());
    }
    let mut cmd = Command::new(&job.exe);
    cmd.args(job.args())
        .current_dir(job.exe.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| anyhow!("Couldn't start sd-cli ({}): {e}", job.exe.display()))?;

    let (tx, rx) = mpsc::channel::<String>();
    let mut readers = Vec::new();
    let pipes: Vec<Box<dyn Read + Send>> = vec![
        Box::new(child.stdout.take().expect("stdout")),
        Box::new(child.stderr.take().expect("stderr")),
    ];
    for mut pipe in pipes {
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut sp = LineSplitter::default();
            let mut buf = [0u8; 4096];
            loop {
                match pipe.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for l in sp.push(&buf[..n]) {
                            let _ = tx.send(l);
                        }
                    }
                }
            }
            if let Some(l) = sp.finish() {
                let _ = tx.send(l);
            }
        }));
    }
    drop(tx);

    let expected_steps = match &job.init_image {
        Some((_, strength)) => ((job.steps as f32 * strength.clamp(0.0, 1.0)) as u32).max(1),
        None => job.steps,
    };
    let mut tracker = ProgressTracker::new(expected_steps);
    let mut tail: VecDeque<String> = VecDeque::new();
    let mut handle = |seg: String, tail: &mut VecDeque<String>| {
        let ev = tracker.feed(&seg);
        if let SdEvent::Log(l) = &ev {
            if l.is_empty() {
                return;
            }
            tail.push_back(l.clone());
            if tail.len() > 40 {
                tail.pop_front();
            }
        }
        on_event(ev);
    };
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            for r in readers {
                let _ = r.join();
            }
            return Err(Cancelled.into());
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(seg) => handle(seg, &mut tail),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // both pipes closed: wait for exit (still honouring cancel)
                loop {
                    if child.try_wait()?.is_some() {
                        break;
                    }
                    if cancel.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(Cancelled.into());
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                break child.wait()?;
            }
        }
    };
    for r in readers {
        let _ = r.join();
    }
    while let Ok(seg) = rx.try_recv() {
        handle(seg, &mut tail);
    }
    let failed = !status.success() || !job.output.exists();
    if failed {
        let interesting: Vec<&String> = tail.iter().filter(|l| !l.trim().is_empty()).collect();
        let last: Vec<&str> = interesting.iter().rev().take(12).rev().map(|s| s.as_str()).collect();
        let hint = if last.iter().any(|l| l.contains("out of memory") || l.contains("OOM") || l.contains("cudaMalloc")) {
            "\nThe GPU ran out of memory. Try a smaller drawing size, or close other GPU apps."
        } else {
            ""
        };
        bail!(
            "The drawing engine failed (exit code {}).{hint}\n--- last log lines ---\n{}",
            status.code().map(|c| c.to_string()).unwrap_or_else(|| "?".into()),
            last.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_step_bar() {
        let p = parse_progress_line("|==========>                    | 7/25 - 1.85it/s - ETA 00:09\x1b[K").unwrap();
        assert_eq!(p, ProgressLine { kind: BarKind::Steps, current: 7, total: 25, speed: "1.85it/s".into(), eta_secs: Some(9) });
        let p = parse_progress_line("|==================================================| 25/25 - 2.10s/it").unwrap();
        assert_eq!((p.kind, p.current, p.total, p.eta_secs), (BarKind::Steps, 25, 25, None));
        let p = parse_progress_line("  |=====>       | 3/20 - 4.12it/s - ETA 01:05      ").unwrap();
        assert_eq!(p.eta_secs, Some(65));
    }

    #[test]
    fn parses_loading_bar() {
        let p = parse_progress_line("|##################################################| 1130/1130 - 812.34MB/s\x1b[K").unwrap();
        assert_eq!((p.kind, p.current, p.total), (BarKind::Loading, 1130, 1130));
        let p = parse_progress_line("|#####                                             | 113/1130 - 1.21GB/s").unwrap();
        assert_eq!(p.kind, BarKind::Loading);
    }

    #[test]
    fn ignores_log_lines() {
        assert!(parse_progress_line("[INFO ] stable-diffusion.cpp:600  - total params memory size = 2730.33MB").is_none());
        assert!(parse_progress_line("[DEBUG] ggml_extend.hpp:1234 - clip params backend buffer size =  235.06 MB(VRAM) (196 tensors)").is_none());
        assert!(parse_progress_line("").is_none());
    }

    #[test]
    fn splits_carriage_returns() {
        let mut sp = LineSplitter::default();
        let mut segs = sp.push(b"[INFO ] loading model\n\r|=>   | 1/25 - 1.20it/s\x1b[K\r|==> | 2/2");
        segs.extend(sp.push(b"5 - 1.30it/s\x1b[K\n"));
        assert_eq!(segs.len(), 3);
        assert_eq!(parse_progress_line(&segs[2]).unwrap().current, 2);
        assert_eq!(parse_progress_line(&segs[2]).unwrap().total, 25);
    }

    #[test]
    fn tracker_sequences_loading_steps_and_decode() {
        let mut t = ProgressTracker::new(25);
        assert_eq!(t.feed("|#####     | 50/100 - 900.00MB/s"), SdEvent::Loading(0.5));
        assert!(matches!(t.feed("|=>        | 1/25 - 1.85it/s - ETA 00:13"), SdEvent::Step { current: 1, total: 25, .. }));
        assert!(matches!(t.feed("|==========| 25/25 - 1.90it/s"), SdEvent::Step { current: 25, .. }));
        // VAE weights loaded and tiled VAE decode bar afterwards
        assert_eq!(t.feed("|##########| 140/140 - 900.00MB/s"), SdEvent::Finishing);
        assert_eq!(t.feed("|=====     | 4/9 - 3.00it/s"), SdEvent::Finishing);
        assert!(matches!(t.feed("[INFO ] decode done"), SdEvent::Log(_)));
    }

    #[test]
    fn command_has_template_flags() {
        let job = SdJob {
            exe: "sd/sd-cli.exe".into(),
            model: "m.safetensors".into(),
            control_net: "c.safetensors".into(),
            control_image: "work/control.png".into(),
            init_image: None,
            prompt: "clean line drawing".into(),
            negative_prompt: "color".into(),
            width: 768,
            height: 576,
            steps: 25,
            cfg_scale: 7.0,
            control_strength: 1.0,
            sampler: "dpm++2m".into(),
            scheduler: "karras".into(),
            seed: 42,
            vae_tiling: true,
            extra_args: vec![],
            output: "work/gen.png".into(),
        };
        let a: Vec<String> = job.args().into_iter().map(|s| s.to_string_lossy().into_owned()).collect();
        let s = a.join(" ");
        for f in [
            "-M img_gen",
            "--control-strength 1",
            "-W 768",
            "-H 576",
            "--steps 25",
            "--cfg-scale 7",
            "--sampling-method dpm++2m",
            "--scheduler karras",
            "-s 42",
            "--vae-tiling",
        ] {
            assert!(s.contains(f), "missing {f} in {s}");
        }
        assert!(a.contains(&"clean line drawing".to_string()));
        assert!(job.command_line().contains("\"clean line drawing\""));
    }
}
