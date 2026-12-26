//! Runs the real binary against a throw-away HOME.
#![cfg(unix)]
use std::fs;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

fn put(p: &Path) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, "x").unwrap();
}

fn script(bin: &Path, name: &str, body: &str) {
    let p = bin.join(name);
    put(&p);
    fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
}

/// PATH holds only the fake tools, so no real pip, npm or rustup can run.
fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fleet-warden"))
        .args(args)
        .env("HOME", home)
        .env("PATH", home.join("fakebin"))
        .output()
        .unwrap()
}

#[test]
fn unknown_active_toolchain_deletes_nothing() {
    let h = tempfile::tempdir().unwrap();
    let keep = h.path().join(".rustup/toolchains/stable-x/bin/rustc");
    put(&keep);
    script(&h.path().join("fakebin"), "rustup", "exit 1");
    let out = run(h.path(), &["clean", "--old-toolchains"]);
    assert!(keep.exists());
    assert!(!out.status.success());
}

#[test]
fn active_and_default_toolchains_survive() {
    let h = tempfile::tempdir().unwrap();
    let tc = h.path().join(".rustup/toolchains");
    for n in ["stable-x", "nightly-x", "1.70-x", "1.80-x"] {
        put(&tc.join(n).join("f"));
    }
    script(
        &h.path().join("fakebin"),
        "rustup",
        "case \"$1 $2\" in\n'show active-toolchain') echo 'nightly-x (override)';;\n'default ') echo 'stable-x (default)';;\n'override list') echo '/some/dir  1.80-x';;\nesac",
    );
    assert!(run(h.path(), &["clean", "--old-toolchains"])
        .status
        .success());
    assert!(tc.join("stable-x/f").exists());
    assert!(tc.join("nightly-x/f").exists());
    assert!(tc.join("1.80-x/f").exists());
    assert!(!tc.join("1.70-x").exists());
}

#[test]
fn only_cargo_targets_inside_repos_are_removed() {
    let h = tempfile::tempdir().unwrap();
    let repos = h.path().join("repos");
    put(&repos.join("app/Cargo.toml"));
    put(&repos.join("app/target/a"));
    put(&repos.join("photos/target/holiday.jpg"));
    // A project reached through a link that leads out of ~/repos.
    put(&h.path().join("elsewhere/Cargo.toml"));
    put(&h.path().join("elsewhere/target/keep"));
    symlink(h.path().join("elsewhere"), repos.join("linked")).unwrap();
    assert!(run(h.path(), &["clean", "--target-dirs"]).status.success());
    assert!(!repos.join("app/target").exists());
    assert!(repos.join("photos/target/holiday.jpg").exists());
    assert!(h.path().join("elsewhere/target/keep").exists());
}

#[test]
fn huggingface_login_token_is_kept() {
    let h = tempfile::tempdir().unwrap();
    let hf = h.path().join(".cache/huggingface");
    put(&hf.join("token"));
    put(&hf.join("hub/model/weights"));
    assert!(run(h.path(), &["clean", "--huggingface"]).status.success());
    assert!(hf.join("token").exists());
    assert!(!hf.join("hub").exists());
}

#[test]
fn a_cache_that_is_a_link_is_not_followed() {
    let h = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    put(&other.path().join("hub/w"));
    fs::create_dir_all(h.path().join(".cache")).unwrap();
    symlink(other.path(), h.path().join(".cache/huggingface")).unwrap();
    let out = run(h.path(), &["clean", "--huggingface"]);
    assert!(other.path().join("hub/w").exists());
    assert!(!out.status.success());
}

#[test]
fn huge_session_age_does_not_panic() {
    let h = tempfile::tempdir().unwrap();
    let s = h.path().join(".openclaw/agents/main/sessions/s1");
    put(&s);
    let out = run(
        h.path(),
        &["clean", "--stale-sessions", &u64::MAX.to_string()],
    );
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(s.exists());
}
