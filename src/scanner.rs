use anyhow::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Serialize, Clone)]
pub struct ScanReport {
    pub target_dirs_count: usize,
    pub target_dirs_size: u64,
    pub pip_cache_size: u64,
    pub pip_cache_count: usize,
    pub npm_cache_size: u64,
    pub npm_cache_count: usize,
    pub old_toolchains_count: usize,
    pub old_toolchains_size: u64,
    pub stale_sessions_count: usize,
    pub stale_sessions_size: u64,
    pub huggingface_count: usize,
    pub huggingface_size: u64,
    pub large_files_count: usize,
    pub large_files_size: u64,
}

impl ScanReport {
    /// Large files are reported only; no command deletes them.
    pub fn total_cleanable(&self) -> u64 {
        self.target_dirs_size
            + self.pip_cache_size
            + self.npm_cache_size
            + self.old_toolchains_size
            + self.stale_sessions_size
            + self.huggingface_size
    }
}

pub fn full_scan() -> Result<ScanReport> {
    let (td_count, td_size) = scan_target_dirs()?;
    let (pip_count, pip_size) = scan_pip_cache()?;
    let (npm_count, npm_size) = scan_npm_cache()?;
    let (tc_count, tc_size) = scan_old_toolchains()?;
    let (ss_count, ss_size) = scan_stale_sessions(30)?;
    let (hf_count, hf_size) = scan_huggingface()?;
    let (lf_count, lf_size) = scan_large_files()?;

    Ok(ScanReport {
        target_dirs_count: td_count,
        target_dirs_size: td_size,
        pip_cache_size: pip_size,
        pip_cache_count: pip_count,
        npm_cache_size: npm_size,
        npm_cache_count: npm_count,
        old_toolchains_count: tc_count,
        old_toolchains_size: tc_size,
        stale_sessions_count: ss_count,
        stale_sessions_size: ss_size,
        huggingface_count: hf_count,
        huggingface_size: hf_size,
        large_files_count: lf_count,
        large_files_size: lf_size,
    })
}

fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/root"))
}

/// Recursively calculate directory size and file count
pub fn dir_size(path: &Path) -> (u64, usize) {
    let mut total_size: u64 = 0;
    let mut count: usize = 0;
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(md) = std::fs::symlink_metadata(&p) {
                if md.is_file() {
                    total_size += md.len();
                    count += 1;
                } else if md.is_dir() && !md.is_symlink() {
                    let (s, c) = dir_size(&p);
                    total_size += s;
                    count += c;
                }
            }
        }
    }
    (total_size, count)
}

/// Size and file count of the paths that would be removed. If the choice
/// cannot be made safely, say why and count nothing.
fn measure(paths: impl FnOnce(&Path) -> Result<Vec<PathBuf>>) -> Result<(usize, u64)> {
    let paths = match crate::cleaner::home_dir().and_then(|h| paths(&h)) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("warning: {e:#}");
            return Ok((0, 0));
        }
    };
    let (mut count, mut size) = (0, 0);
    for p in paths {
        match std::fs::symlink_metadata(&p) {
            Ok(m) if m.is_dir() => {
                let (s, c) = dir_size(&p);
                size += s;
                count += c;
            }
            Ok(m) => {
                size += m.len();
                count += 1;
            }
            Err(_) => {}
        }
    }
    Ok((count, size))
}

pub fn scan_target_dirs() -> Result<(usize, u64)> {
    measure(crate::cleaner::target_paths)
}

pub fn target_dirs_size() -> Result<u64> {
    let (_, size) = scan_target_dirs()?;
    Ok(size)
}

fn get_pip_cache_dir() -> PathBuf {
    // Try `pip cache dir` first, fall back to ~/.cache/pip
    if let Ok(output) = std::process::Command::new("pip")
        .args(["cache", "dir"])
        .output()
    {
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let p = PathBuf::from(&s);
            if p.is_dir() {
                return p;
            }
        }
    }
    home_dir().join(".cache/pip")
}

pub fn scan_pip_cache() -> Result<(usize, u64)> {
    let pip_dir = get_pip_cache_dir();
    if pip_dir.is_dir() {
        let (size, count) = dir_size(&pip_dir);
        Ok((count, size))
    } else {
        Ok((0, 0))
    }
}

pub fn pip_cache_size() -> Result<u64> {
    let (_, size) = scan_pip_cache()?;
    Ok(size)
}

pub fn scan_npm_cache() -> Result<(usize, u64)> {
    let npm_dir = home_dir().join(".npm/_cacache");
    if npm_dir.is_dir() {
        let (size, count) = dir_size(&npm_dir);
        Ok((count, size))
    } else {
        Ok((0, 0))
    }
}

pub fn npm_cache_size() -> Result<u64> {
    let (_, size) = scan_npm_cache()?;
    Ok(size)
}

pub fn scan_old_toolchains() -> Result<(usize, u64)> {
    measure(crate::cleaner::toolchain_paths)
}

pub fn old_toolchains_size() -> Result<u64> {
    let (_, size) = scan_old_toolchains()?;
    Ok(size)
}

pub fn scan_stale_sessions(days: u64) -> Result<(usize, u64)> {
    measure(|h| crate::cleaner::session_paths(h, days))
}

pub fn stale_sessions_size(days: u64) -> Result<u64> {
    let (_, size) = scan_stale_sessions(days)?;
    Ok(size)
}

pub fn scan_huggingface() -> Result<(usize, u64)> {
    measure(crate::cleaner::huggingface_paths)
}

pub fn huggingface_size() -> Result<u64> {
    let (_, size) = scan_huggingface()?;
    Ok(size)
}

/// Find large files (>100MB) in ~/repos
pub fn scan_large_files() -> Result<(usize, u64)> {
    let repos = home_dir().join("repos");
    if !repos.is_dir() {
        return Ok((0, 0));
    }

    const THRESHOLD: u64 = 100 * 1024 * 1024; // 100 MB
    let mut count: usize = 0;
    let mut total_size: u64 = 0;

    scan_large_files_recursive(&repos, THRESHOLD, &mut count, &mut total_size);

    Ok((count, total_size))
}

fn scan_large_files_recursive(dir: &Path, threshold: u64, count: &mut usize, total_size: &mut u64) {
    // Skip known cache/build dirs
    let skip = |name: &str| -> bool {
        matches!(
            name,
            "target" | "node_modules" | ".git" | "__pycache__" | ".venv" | "venv"
        )
    };

    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            if skip(&name) {
                continue;
            }
            if let Ok(md) = std::fs::symlink_metadata(&p) {
                if md.is_file() && md.len() > threshold {
                    *count += 1;
                    *total_size += md.len();
                } else if md.is_dir() && !md.is_symlink() {
                    scan_large_files_recursive(&p, threshold, count, total_size);
                }
            }
        }
    }
}
