//! Shared helpers for the CLI tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

/// The workspace root.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// A path inside `examples/incident-investigation/`.
pub fn example(name: &str) -> PathBuf {
    root().join("examples/incident-investigation").join(name)
}

/// A path inside `fixtures/integrations/`.
pub fn fixture(name: &str) -> PathBuf {
    root().join("fixtures/integrations").join(name)
}

/// The `ballast` binary, with colour-related environment cleared so the
/// developer's terminal cannot change results.
pub fn ballast() -> Command {
    let mut c = assert_cmd::cargo::cargo_bin_cmd!("ballast");
    c.env_remove("NO_COLOR").env_remove("CLICOLOR_FORCE");
    c
}

/// A `ballast` command whose working directory is `dir`.
pub fn ballast_in(dir: &Path) -> Command {
    let mut c = ballast();
    c.current_dir(dir);
    c
}

/// Copies the example scenarios and policy into a fresh temp dir.
pub fn workdir() -> TempDir {
    let d = TempDir::new().unwrap();
    for f in [
        "baseline.yaml",
        "candidate.yaml",
        "candidate-fixed.yaml",
        "ballast.yaml",
    ] {
        std::fs::copy(example(f), d.path().join(f)).unwrap();
    }
    d
}

/// A fresh directory holding the artefacts of `ballast demo --output-dir`.
pub fn demo_dir() -> TempDir {
    let d = TempDir::new().unwrap();
    ballast()
        .args(["demo", "--color", "never", "--quiet", "--output-dir"])
        .arg(d.path())
        .assert()
        .success();
    d
}

pub fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

pub fn write(dir: &Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

/// Lower-case stderr of a finished command.
pub fn stderr_of(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

pub const ESC: u8 = 0x1b;
