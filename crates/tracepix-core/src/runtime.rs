//! Locating and checking the bundled runtime (sd-cli sidecar + model files).

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

use crate::api::Runtime;

pub const SD_CLI: &str = "sd/sd-cli.exe";
pub const SD_MODEL: &str = "models/v1-5-pruned-emaonly-fp16.safetensors";
pub const CONTROLNET: &str = "models/control_v11p_sd15_lineart_fp16.safetensors";
pub const LINEART: &str = "models/lineart.onnx";
pub const CONTOUR: &str = "models/contour.onnx";
pub const ISNET: &str = "models/isnet-general-use.onnx";

fn looks_like_runtime(p: &Path) -> bool {
    p.join("sd").is_dir() || p.join("models").is_dir()
}

impl Runtime {
    /// Resolution order: `TRACEPIX_RUNTIME`, then `<exe_dir>/runtime`, then walk up from the
    /// exe dir looking for `runtime/` (dev builds in `target/<profile>/`).
    pub fn locate() -> Result<Runtime> {
        if let Some(env) = std::env::var_os("TRACEPIX_RUNTIME") {
            let p = PathBuf::from(env);
            if p.is_dir() {
                return Ok(Runtime { root: p });
            }
            bail!("TRACEPIX_RUNTIME points to {}, which is not a folder", p.display());
        }
        let exe = std::env::current_exe()?;
        let exe_dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        let direct = exe_dir.join("runtime");
        if looks_like_runtime(&direct) {
            return Ok(Runtime { root: direct });
        }
        let mut dir = exe_dir.parent();
        while let Some(d) = dir {
            let c = d.join("runtime");
            if looks_like_runtime(&c) {
                return Ok(Runtime { root: c });
            }
            dir = d.parent();
        }
        bail!("Couldn't find the TracePix runtime folder (looked next to {} and in its parent folders; set TRACEPIX_RUNTIME to override)", exe.display())
    }

    /// Lists missing files (empty = ready).
    pub fn check(&self) -> Vec<String> {
        let mut missing = Vec::new();
        for rel in [SD_CLI, SD_MODEL, CONTROLNET, ISNET] {
            if !self.root.join(rel).is_file() {
                missing.push(self.root.join(rel).display().to_string());
            }
        }
        if !self.lineart_model().is_file() && !self.contour_model().is_file() {
            missing.push(format!("{} (or {})", self.lineart_model().display(), self.contour_model().display()));
        }
        missing
    }

    pub fn sd_cli(&self) -> PathBuf {
        self.root.join(SD_CLI)
    }
    pub fn sd_model(&self) -> PathBuf {
        self.root.join(SD_MODEL)
    }
    pub fn controlnet_model(&self) -> PathBuf {
        self.root.join(CONTROLNET)
    }
    pub fn lineart_model(&self) -> PathBuf {
        self.root.join(LINEART)
    }
    pub fn contour_model(&self) -> PathBuf {
        self.root.join(CONTOUR)
    }
    pub fn isnet_model(&self) -> PathBuf {
        self.root.join(ISNET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_lists_missing_files() {
        let rt = Runtime { root: std::env::temp_dir().join("tracepix-no-such-runtime") };
        let m = rt.check();
        assert_eq!(m.len(), 5);
        assert!(m[0].contains("sd-cli.exe"));
    }
}
