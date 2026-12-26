//! What gets deleted. The `*_paths` functions choose, and the scanner uses the
//! same choice, so `check` reports what `clean` would remove. Nothing outside
//! the managed folder is ever removed, and when in doubt nothing is.

use anyhow::{anyhow, bail, Context, Result};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub fn home_dir() -> Result<PathBuf> {
    let home = dirs::home_dir().context("home directory is unknown; nothing deleted")?;
    if !home.is_absolute() || home.parent().is_none() {
        bail!("unsafe home directory {}; nothing deleted", home.display());
    }
    Ok(home)
}

/// True for a directory itself, false for a link to one.
fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

/// A folder at a fixed place under home. It is refused if a link on the way
/// leads somewhere else.
fn managed(home: &Path, rel: &str) -> Result<Option<PathBuf>> {
    let path = home.join(rel);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        other => other.with_context(|| path.display().to_string())?,
    };
    let real = fs::canonicalize(&path)?;
    if real != fs::canonicalize(home)?.join(rel) {
        bail!(
            "{} is a link to somewhere else; not touched",
            path.display()
        );
    }
    Ok(Some(real))
}

fn children(dir: &Path) -> Result<Vec<PathBuf>> {
    fs::read_dir(dir)
        .with_context(|| dir.display().to_string())?
        .map(|e| Ok(e?.path()))
        .collect()
}

/// Remove each path, keep going on failure, and report every failure.
/// A link is removed as a link; what it points to stays.
fn remove_all(paths: &[PathBuf]) -> Result<()> {
    let mut failed = Vec::new();
    for p in paths {
        let done = fs::symlink_metadata(p).and_then(|m| {
            if m.is_dir() {
                fs::remove_dir_all(p)
            } else {
                fs::remove_file(p)
            }
        });
        match done {
            Err(e) if e.kind() != ErrorKind::NotFound => {
                failed.push(format!("{}: {e}", p.display()))
            }
            _ => {}
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(anyhow!("could not remove {}", failed.join("; ")))
    }
}

/// `target/` folders next to a `Cargo.toml`, one or two levels under ~/repos.
pub fn target_paths(home: &Path) -> Result<Vec<PathBuf>> {
    let repos = home.join("repos");
    if !repos.is_dir() {
        return Ok(vec![]);
    }
    // ~/repos itself may be a link; links below it are not followed.
    let repos = fs::canonicalize(repos)?;
    let mut projects = Vec::new();
    for p in children(&repos)?.into_iter().filter(|p| is_real_dir(p)) {
        if let Ok(subs) = children(&p) {
            projects.extend(subs.into_iter().filter(|s| is_real_dir(s)));
        }
        projects.push(p);
    }
    let mut targets: Vec<PathBuf> = projects
        .into_iter()
        .filter(|p| p.join("Cargo.toml").is_file())
        .map(|p| p.join("target"))
        .filter(|t| is_real_dir(t))
        .collect();
    targets.sort();
    Ok(targets)
}

pub fn clean_target_dirs() -> Result<()> {
    remove_all(&target_paths(&home_dir()?)?)
}

fn clean_cache(tool: &str, args: &[&str], rel: &str) -> Result<()> {
    let ran = std::process::Command::new(tool).args(args).output();
    if ran.is_ok_and(|o| o.status.success()) {
        return Ok(());
    }
    match managed(&home_dir()?, rel)? {
        Some(dir) => remove_all(&[dir]),
        None => Ok(()),
    }
}

pub fn clean_pip_cache() -> Result<()> {
    clean_cache("pip", &["cache", "purge"], ".cache/pip")
}

pub fn clean_npm_cache() -> Result<()> {
    clean_cache("npm", &["cache", "clean", "--force"], ".npm/_cacache")
}

/// Latest change anywhere inside `p`. `None` if any part cannot be read.
fn newest_change(p: &Path) -> Option<SystemTime> {
    let meta = fs::symlink_metadata(p).ok()?;
    let mut newest = meta.modified().ok()?;
    if meta.is_dir() {
        for child in children(p).ok()? {
            newest = newest.max(newest_change(&child)?);
        }
    }
    Some(newest)
}

/// Sessions in which nothing has changed for `days` days.
pub fn session_paths(home: &Path, days: u64) -> Result<Vec<PathBuf>> {
    let Some(dir) = managed(home, ".openclaw/agents/main/sessions")? else {
        return Ok(vec![]);
    };
    let age = days.checked_mul(24 * 60 * 60).map(Duration::from_secs);
    let Some(cutoff) = age.and_then(|a| SystemTime::now().checked_sub(a)) else {
        return Ok(vec![]); // older than any file can be
    };
    Ok(children(&dir)?
        .into_iter()
        .filter(|p| newest_change(p).is_some_and(|t| t < cutoff))
        .collect())
}

pub fn clean_stale_sessions(days: u64) -> Result<()> {
    remove_all(&session_paths(&home_dir()?, days)?)
}

fn rustup(args: &[&str]) -> Result<String> {
    let out = std::process::Command::new("rustup")
        .args(args)
        .output()
        .with_context(|| format!("cannot run rustup {}; nothing deleted", args.join(" ")))?;
    if !out.status.success() {
        bail!("rustup {} failed; nothing deleted", args.join(" "));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Toolchains that are not active here, not the default and not set by a
/// directory override. `rust-toolchain` files are not looked for.
pub fn toolchain_paths(home: &Path) -> Result<Vec<PathBuf>> {
    let Some(dir) = managed(home, ".rustup/toolchains")? else {
        return Ok(vec![]);
    };
    let installed: Vec<PathBuf> = children(&dir)?
        .into_iter()
        .filter(|p| is_real_dir(p))
        .collect();
    if installed.is_empty() {
        return Ok(vec![]);
    }
    let mut keep = Vec::new();
    for args in [&["show", "active-toolchain"][..], &["default"][..]] {
        let out = rustup(args)?;
        let name = out.split_whitespace().next().unwrap_or("").to_string();
        if !dir.join(&name).exists() || name.is_empty() {
            bail!("rustup names no installed toolchain ({name:?}); nothing deleted");
        }
        keep.push(name);
    }
    for line in rustup(&["override", "list"])?.lines() {
        keep.extend(line.split_whitespace().last().map(str::to_string));
    }
    Ok(installed
        .into_iter()
        .filter(|p| {
            !keep
                .iter()
                .any(|k| p.file_name().is_some_and(|n| n == k.as_str()))
        })
        .collect())
}

pub fn clean_old_toolchains() -> Result<()> {
    remove_all(&toolchain_paths(&home_dir()?)?)
}

/// Downloaded data only. Login tokens and settings stay.
pub fn huggingface_paths(home: &Path) -> Result<Vec<PathBuf>> {
    let Some(dir) = managed(home, ".cache/huggingface")? else {
        return Ok(vec![]);
    };
    Ok(["hub", "datasets", "xet", "modules", "assets"]
        .iter()
        .map(|n| dir.join(n))
        .filter(|p| is_real_dir(p))
        .collect())
}

pub fn clean_huggingface() -> Result<()> {
    remove_all(&huggingface_paths(&home_dir()?)?)
}
