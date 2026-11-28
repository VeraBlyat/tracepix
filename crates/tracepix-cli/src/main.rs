//! tracepix-cli: command-line front end for tracepix-core.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use tracepix_core::{ConvertOptions, DebugOptions, Progress, Runtime, Stage, Tuning};

const USAGE: &str = "\
tracepix-cli - photos to clean CAD line drawings (SVG + DXF)

USAGE:
  tracepix-cli convert <photo> [-o out.svg] [--detailed] [--cutout] [--seed N] [--dxf]
                       [--preview out.png] [--tuning file.json] [--stage-dump dir] [--verbose]
                       [--generated gen.png]   (skip sd-cli; use this image as the generated drawing)
                       [--timings]             (per-stage timings on stderr)
  tracepix-cli trace <drawing.png> [-o out.svg] [--detailed] [--dxf] [--preview out.png]
                       [--tuning file.json] [--stage-dump dir]
        (vectorise an existing line drawing; no generative model)
  tracepix-cli dxf <in.svg> -o out.dxf
  tracepix-cli check
";

struct Args {
    positional: Vec<String>,
    out: Option<PathBuf>,
    detailed: bool,
    cutout: bool,
    seed: Option<u64>,
    dxf: bool,
    preview: Option<PathBuf>,
    tuning: Option<PathBuf>,
    stage_dump: Option<PathBuf>,
    generated: Option<PathBuf>,
    verbose: bool,
    timings: bool,
}

fn parse(args: &[String]) -> Result<Args> {
    let mut a = Args {
        positional: vec![],
        out: None,
        detailed: false,
        cutout: false,
        seed: None,
        dxf: false,
        preview: None,
        tuning: None,
        stage_dump: None,
        generated: None,
        verbose: false,
        timings: false,
    };
    let mut it = args.iter();
    while let Some(s) = it.next() {
        let mut val = |name: &str| -> Result<String> { it.next().cloned().with_context(|| format!("{name} needs a value")) };
        match s.as_str() {
            "-o" | "--out" | "--output" => a.out = Some(val(s)?.into()),
            "--detailed" => a.detailed = true,
            "--cutout" => a.cutout = true,
            "--seed" => a.seed = Some(val(s)?.parse().context("--seed must be a number")?),
            "--dxf" => a.dxf = true,
            "--preview" => a.preview = Some(val(s)?.into()),
            "--tuning" => a.tuning = Some(val(s)?.into()),
            "--stage-dump" => a.stage_dump = Some(val(s)?.into()),
            "--generated" => a.generated = Some(val(s)?.into()),
            "-v" | "--verbose" => a.verbose = true,
            "--timings" => a.timings = true,
            "-h" | "--help" => {
                print!("{USAGE}");
                std::process::exit(0);
            }
            f if f.starts_with('-') && f.len() > 1 => bail!("unknown option {f}\n\n{USAGE}"),
            _ => a.positional.push(s.clone()),
        }
    }
    Ok(a)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match run(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    };
    std::process::exit(code);
}

fn run(argv: &[String]) -> Result<i32> {
    let Some(cmd) = argv.first() else {
        print!("{USAGE}");
        return Ok(2);
    };
    let a = parse(&argv[1..])?;
    match cmd.as_str() {
        "check" => check(),
        "dxf" => {
            let input = a.positional.first().context("dxf: missing <in.svg>")?;
            let out = a.out.clone().unwrap_or_else(|| Path::new(input).with_extension("dxf"));
            let svg = std::fs::read_to_string(input).with_context(|| format!("Couldn't read {input}"))?;
            let dxf = tracepix_core::svg_to_dxf(&svg)?;
            std::fs::write(&out, dxf)?;
            println!("wrote {}", out.display());
            Ok(0)
        }
        "convert" | "trace" => convert(cmd == "trace", &a),
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            Ok(0)
        }
        other => bail!("unknown command {other}\n\n{USAGE}"),
    }
}

fn check() -> Result<i32> {
    let rt = Runtime::locate()?;
    println!("runtime: {}", rt.root.display());
    let missing = rt.check();
    if missing.is_empty() {
        println!("all runtime files present");
        Ok(0)
    } else {
        for m in &missing {
            println!("missing: {m}");
        }
        Ok(1)
    }
}

fn convert(trace_only: bool, a: &Args) -> Result<i32> {
    let input = PathBuf::from(a.positional.first().context("missing <photo>")?);
    let tuning = match &a.tuning {
        Some(p) => Some(Tuning::from_json(p)?),
        None => None,
    };
    let opts = ConvertOptions { detailed: a.detailed, cutout: a.cutout, seed: a.seed, tuning };
    let debug = DebugOptions { stage_dump: a.stage_dump.clone(), keep_work_dir: a.verbose, log_sd_lines: a.verbose, generated_override: a.generated.clone(), timings: a.timings };
    let out_svg = a.out.clone().unwrap_or_else(|| {
        input.parent().unwrap_or(Path::new(".")).join(tracepix_core::default_filename("svg"))
    });
    let t0 = Instant::now();
    let out = if trace_only {
        tracepix_core::trace_drawing(&input, &opts, &debug)?
    } else {
        let rt = Runtime::locate()?;
        let missing = rt.check();
        if !missing.is_empty() {
            bail!("runtime incomplete:\n  {}", missing.join("\n  "));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let last = std::sync::Mutex::new((None::<Stage>, -1i32));
        let on_progress = |p: Progress| {
            let pct = p.fraction.map(|f| (f * 100.0).round() as i32).unwrap_or(-1);
            let mut l = last.lock().unwrap();
            // print stage changes and every 10 % (and every diffusion step)
            let step_change = p.stage == Stage::Drawing && pct != l.1;
            if l.0 != Some(p.stage) || step_change || (pct >= 0 && pct / 10 != l.1 / 10) {
                let t = t0.elapsed().as_secs_f32();
                let frac = if pct >= 0 { format!(" {pct:3}%") } else { String::new() };
                let detail = p.detail.as_deref().map(|d| format!("  ({d})")).unwrap_or_default();
                println!("[{t:6.1}s] {}{frac}{detail}", p.stage.label());
                *l = (Some(p.stage), pct);
            }
        };
        tracepix_core::convert_with(&rt, &input, &opts, &debug, cancel, on_progress, |line| eprintln!("  sd| {line}"))?
    };
    std::fs::write(&out_svg, &out.svg).with_context(|| format!("Couldn't write {}", out_svg.display()))?;
    println!("wrote {} ({}x{}, seed {}, {} paths)", out_svg.display(), out.width, out.height, out.seed, out.svg.matches("<path").count());
    if a.dxf {
        let p = out_svg.with_extension("dxf");
        std::fs::write(&p, tracepix_core::svg_to_dxf(&out.svg)?)?;
        println!("wrote {}", p.display());
    }
    if let Some(p) = &a.preview {
        std::fs::write(p, &out.preview_png)?;
        println!("wrote {}", p.display());
    }
    for w in &out.warnings {
        println!("warning: {w}");
    }
    println!("done in {:.1}s", t0.elapsed().as_secs_f32());
    Ok(0)
}
