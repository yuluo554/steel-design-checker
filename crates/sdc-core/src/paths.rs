//! Data directory resolution (口径 K11), identical priority order to legacy Python.

use crate::util::{Res, SdcError};
use std::path::{Path, PathBuf};

pub const ENV_VAR: &str = "SDC_DATA_DIR";

fn looks_like_data_dir(path: &Path) -> bool {
    path.join("clauses").is_dir()
}

pub fn find_data_dir(explicit: Option<&str>) -> Res<PathBuf> {
    if let Some(e) = explicit.filter(|s| !s.is_empty()) {
        return Ok(std::path::absolute(e).unwrap_or_else(|_| PathBuf::from(e)));
    }
    if let Ok(env) = std::env::var(ENV_VAR) {
        if !env.is_empty() {
            return Ok(std::path::absolute(&env).unwrap_or_else(|_| PathBuf::from(env)));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [dir.join("_internal").join("data"), dir.join("data")] {
                if looks_like_data_dir(&candidate) {
                    return Ok(std::path::absolute(&candidate).unwrap_or(candidate));
                }
            }
        }
    }
    let mut current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        let candidate = current.join("data");
        if looks_like_data_dir(&candidate) {
            return Ok(std::path::absolute(&candidate).unwrap_or(candidate));
        }
        if !current.pop() {
            break;
        }
    }
    Err(SdcError::input(format!(
        "未找到 data 目录（含 clauses/ 子目录）。用 --data-dir 或环境变量 {} 指定。",
        ENV_VAR
    )))
}

/// Python `os.path.abspath` for display paths (no unicode normalization).
pub fn abspath(path: &str) -> String {
    std::path::absolute(path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| path.to_string())
}

pub fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn stem(path: &str) -> String {
    Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn join(a: &str, b: &str) -> String {
    Path::new(a).join(b).to_string_lossy().into_owned()
}
