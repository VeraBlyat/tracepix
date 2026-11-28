//! ONNX Runtime (via `ort`, statically linked, CPU EP) with a per-model session cache,
//! so the app pays the model-load cost once per process.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use anyhow::{Context, Result, anyhow};
use ort::environment::Environment;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;

static ENV: OnceLock<Environment> = OnceLock::new();
type Cache = Mutex<HashMap<PathBuf, Arc<Mutex<Session>>>>;
static SESSIONS: OnceLock<Cache> = OnceLock::new();

fn env() -> Result<&'static Environment> {
    if let Some(e) = ENV.get() {
        return Ok(e);
    }
    let e = ort::init().with_name("tracepix").build().map_err(|e| anyhow!("ONNX Runtime init failed: {e}"))?;
    Ok(ENV.get_or_init(|| e))
}

fn load(path: &Path) -> Result<Session> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(16);
    let s = Session::builder(env()?)
        .map_err(|e| anyhow!("{e}"))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .map_err(|e| anyhow!("{e}"))?
        .with_intra_threads(threads)
        .map_err(|e| anyhow!("{e}"))?
        .commit_from_file(path)
        .map_err(|e| anyhow!("{e}"))
        .with_context(|| format!("Couldn't load model {}", path.display()))?;
    Ok(s)
}

/// Run `f` with the (cached) session for the model at `path`.
pub fn with_session<R>(path: &Path, f: impl FnOnce(&mut Session) -> Result<R>) -> Result<R> {
    let cache = SESSIONS.get_or_init(Default::default);
    let sess = {
        let mut map = cache.lock().map_err(|_| anyhow!("session cache poisoned"))?;
        match map.get(path) {
            Some(s) => s.clone(),
            None => {
                let s = Arc::new(Mutex::new(load(path)?));
                map.insert(path.to_path_buf(), s.clone());
                s
            }
        }
    };
    let mut guard = sess.lock().map_err(|_| anyhow!("session poisoned"))?;
    f(&mut guard)
}

/// Drop all cached sessions (frees memory; next use reloads).
pub fn clear_cache() {
    if let Some(c) = SESSIONS.get() {
        if let Ok(mut m) = c.lock() {
            m.clear();
        }
    }
}
