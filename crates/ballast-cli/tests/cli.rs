//! Command-line behaviour: the demo, exit statuses, error messages and the
//! small commands. Every test runs the real `ballast` binary.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use common::*;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// ballast demo

fn demo_stdout(args: &[&str]) -> String {
    let out = ballast().arg("demo").args(args).output().unwrap();
    assert!(out.status.success(), "demo failed: {}", stderr_of(&out));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn demo_prints_the_headline_numbers() {
    ballast()
        .args(["demo", "--color", "never"])
        .assert()
        .success()
        .stdout(predicate::str::contains("DEPLOYMENT BLOCKED"))
        .stdout(predicate::str::contains("DEPLOYMENT ALLOWED"))
        .stdout(predicate::str::contains(
            "Both agents completed their task.",
        ))
        .stdout(predicate::str::contains("£0.17"))
        .stdout(predicate::str::contains("£3.30"))
        .stdout(predicate::str::contains("Cost increased by 1800%"));
}

#[test]
fn demo_runs_well_under_five_seconds() {
    // A debug build of the test profile, so this is a generous bound.
    let start = Instant::now();
    ballast()
        .args(["demo", "--color", "never"])
        .assert()
        .success();
    let took = start.elapsed();
    assert!(took < Duration::from_secs(5), "demo took {took:?}");
}

#[test]
fn demo_output_is_byte_identical_across_runs() {
    let a = ballast()
        .args(["demo", "--color", "never"])
        .output()
        .unwrap();
    let b = ballast()
        .args(["demo", "--color", "never"])
        .output()
        .unwrap();
    assert_eq!(a.stdout, b.stdout);
    assert_eq!(a.stderr, b.stderr);
}

#[test]
fn demo_json_output_is_byte_identical_across_runs() {
    let a = demo_stdout(&["--json"]);
    let b = demo_stdout(&["--json"]);
    assert_eq!(a, b);
}

#[test]
fn demo_honours_no_color_in_auto_mode() {
    let out = ballast().env("NO_COLOR", "1").arg("demo").output().unwrap();
    assert!(out.status.success());
    assert!(!out.stdout.contains(&ESC), "ANSI escape under NO_COLOR");
}

#[test]
fn demo_is_plain_when_stdout_is_not_a_terminal() {
    let out = ballast().arg("demo").output().unwrap();
    assert!(!out.stdout.contains(&ESC));
}

#[test]
fn demo_no_color_flag_is_plain() {
    let out = ballast().args(["demo", "--no-color"]).output().unwrap();
    assert!(!out.stdout.contains(&ESC));
}

#[test]
fn demo_color_always_emits_ansi() {
    let out = ballast()
        .args(["demo", "--color", "always"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(out.stdout.contains(&ESC), "expected ANSI escapes");
    let plain = demo_stdout(&["--color", "never"]);
    assert!(plain.contains("DEPLOYMENT BLOCKED"));
}

#[test]
fn demo_json_has_both_decisions() {
    let v: Value = serde_json::from_str(&demo_stdout(&["--json"])).unwrap();
    assert_eq!(v["regression"]["decision"], "fail");
    assert_eq!(v["corrected"]["decision"], "pass");
    assert_eq!(v["regression"]["kind"], "CheckResult");
}

#[test]
fn demo_quiet_drops_the_explore_hints() {
    let loud = demo_stdout(&["--color", "never"]);
    let quiet = demo_stdout(&["--color", "never", "--quiet"]);
    assert!(loud.contains("Explore:"));
    assert!(!quiet.contains("Explore:"));
    assert!(quiet.contains("DEPLOYMENT BLOCKED"));
}

#[test]
fn demo_verbose_adds_detail() {
    let normal = demo_stdout(&["--color", "never"]);
    let verbose = demo_stdout(&["--color", "never", "--verbose"]);
    assert!(verbose.len() > normal.len());
    assert!(verbose.contains("DEPLOYMENT BLOCKED"));
}

#[test]
fn demo_writes_html_report() {
    let d = TempDir::new().unwrap();
    let html = d.path().join("r.html");
    ballast()
        .args(["demo", "--color", "never", "--html"])
        .arg(&html)
        .assert()
        .success();
    let text = std::fs::read_to_string(&html).unwrap();
    assert!(text.starts_with("<!DOCTYPE html>") || text.starts_with("<!doctype html>"));
    assert!(text.contains("Cost increased by 1800%"));
}

#[test]
fn demo_html_report_works_offline() {
    // No external resources: no http(s) src/href/url references.
    let d = demo_dir();
    let text = std::fs::read_to_string(d.path().join("report.html")).unwrap();
    for needle in ["src=\"http", "href=\"http", "url(http", "@import"] {
        assert!(!text.contains(needle), "report references {needle}");
    }
}

// ---------------------------------------------------------------------------
// ballast demo --output-dir

#[test]
fn demo_output_dir_writes_every_artefact() {
    let d = demo_dir();
    for f in [
        "baseline.json",
        "candidate.json",
        "candidate-fixed.json",
        "results.json",
        "results-fixed.json",
        "report.html",
        "report.md",
        "results.sarif",
        "junit.xml",
        "ballast.yaml",
        "baseline.yaml",
        "candidate.yaml",
        "candidate-fixed.yaml",
    ] {
        let p = d.path().join(f);
        assert!(p.is_file(), "missing {f}");
        assert!(std::fs::metadata(&p).unwrap().len() > 0, "{f} is empty");
    }
}

#[test]
fn demo_output_dir_creates_missing_directories() {
    let d = TempDir::new().unwrap();
    let nested = d.path().join("a/b/c");
    ballast()
        .args(["demo", "--quiet", "--color", "never", "--output-dir"])
        .arg(&nested)
        .assert()
        .success();
    assert!(nested.join("results.json").is_file());
}

#[test]
fn every_demo_artefact_validates() {
    let d = demo_dir();
    let mut cmd = ballast();
    cmd.arg("validate").arg("--color").arg("never");
    for f in [
        "baseline.json",
        "candidate.json",
        "candidate-fixed.json",
        "results.json",
        "results-fixed.json",
        "ballast.yaml",
        "baseline.yaml",
        "candidate.yaml",
        "candidate-fixed.yaml",
    ] {
        cmd.arg(d.path().join(f));
    }
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("valid"));
}

#[test]
fn check_of_demo_candidate_exits_1() {
    let d = demo_dir();
    ballast()
        .args(["check", "--color", "never", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"))
        .assert()
        .code(1)
        .stdout(predicate::str::contains("DEPLOYMENT BLOCKED"));
}

#[test]
fn check_of_demo_fixed_candidate_exits_0() {
    let d = demo_dir();
    ballast()
        .args(["check", "--color", "never", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate-fixed.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"))
        .assert()
        .code(0)
        .stdout(predicate::str::contains("DEPLOYMENT ALLOWED"));
}

#[test]
fn check_json_format_parses_and_fails() {
    let d = demo_dir();
    let out = ballast()
        .args(["check", "--format", "json", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["decision"], "fail");
    assert_eq!(v["kind"], "CheckResult");
    assert_eq!(v["summary"]["failed"], 5);
    assert_eq!(v["summary"]["warned"], 3);
}

#[test]
fn check_writes_every_report_format() {
    let d = demo_dir();
    let out = TempDir::new().unwrap();
    let p = |n: &str| out.path().join(n);
    let spec = format!(
        "html={},sarif={},junit={},markdown={}",
        p("r.html").display(),
        p("r.sarif").display(),
        p("r.xml").display(),
        p("r.md").display()
    );
    // `--report` is repeatable: one flag per format.
    let mut cmd = ballast();
    cmd.args(["check", "--color", "never", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"));
    for part in spec.split(',') {
        cmd.arg("--report").arg(part);
    }
    cmd.assert().code(1);

    for n in ["r.html", "r.sarif", "r.xml", "r.md"] {
        assert!(p(n).is_file(), "{n} not written");
    }
    let sarif: Value = serde_json::from_str(&std::fs::read_to_string(p("r.sarif")).unwrap())
        .expect("SARIF is JSON");
    assert_eq!(sarif["version"], "2.1.0");
    assert!(sarif["runs"].is_array());
    let junit = std::fs::read_to_string(p("r.xml")).unwrap();
    assert!(junit.contains("<failure"), "JUnit has no failure element");
    assert!(junit.starts_with("<?xml"));
    let md = std::fs::read_to_string(p("r.md")).unwrap();
    assert!(md.contains("BAL-CST-002"));
}

#[test]
fn check_output_file_is_plain_even_with_color_always() {
    let d = demo_dir();
    let out = TempDir::new().unwrap();
    let file = out.path().join("o.txt");
    ballast()
        .args(["check", "--color", "always", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"))
        .arg("--output")
        .arg(&file)
        .assert()
        .code(1);
    let bytes = std::fs::read(&file).unwrap();
    assert!(!bytes.contains(&ESC), "ANSI escape written to a file");
}

#[test]
fn shipped_demo_artefacts_match_a_fresh_check() {
    // `results.json` written by the demo is exactly what `check` produces.
    let d = demo_dir();
    let out = ballast()
        .args(["check", "--format", "json", "--baseline"])
        .arg(d.path().join("baseline.json"))
        .arg("--candidate")
        .arg(d.path().join("candidate.json"))
        .arg("--policy")
        .arg(d.path().join("ballast.yaml"))
        .output()
        .unwrap();
    let fresh: Value = serde_json::from_slice(&out.stdout).unwrap();
    let demo = read_json(&d.path().join("results.json"));
    assert_eq!(fresh["decision"], demo["decision"]);
    assert_eq!(fresh["summary"], demo["summary"]);
    let ids = |v: &Value| -> Vec<String> {
        v["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| format!("{}:{}", f["id"], f["decision"]))
            .collect()
    };
    assert_eq!(ids(&fresh), ids(&demo));
}

// ---------------------------------------------------------------------------
// Exit statuses

const POLICY_HEAD: &str =
    "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {name: test}\n";

fn policy_with(spec: &str) -> String {
    format!("{POLICY_HEAD}spec:\n{spec}")
}

/// Records the example baseline and candidate into `dir`.
fn record_pair(dir: &std::path::Path) {
    for (s, o) in [
        ("baseline.yaml", "baseline.json"),
        ("candidate.yaml", "candidate.json"),
    ] {
        ballast_in(dir)
            .args(["record", "--scenario", s, "--output", o])
            .assert()
            .success();
    }
}

fn check_with_policy(dir: &std::path::Path, policy: &str, extra: &[&str]) -> std::process::Output {
    write(dir, "p.yaml", policy);
    ballast_in(dir)
        .args([
            "check",
            "--color",
            "never",
            "--baseline",
            "baseline.json",
            "--candidate",
            "candidate.json",
            "--policy",
            "p.yaml",
        ])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn exit_0_when_everything_passes() {
    let d = workdir();
    record_pair(d.path());
    let out = check_with_policy(
        d.path(),
        &policy_with("  behaviour:\n    minimumSuccessRate: 0.95\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
}

#[test]
fn exit_1_on_policy_violation() {
    let d = workdir();
    record_pair(d.path());
    let out = check_with_policy(
        d.path(),
        &policy_with("  infrastructure:\n    allowNewMutations: false\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn a_warn_only_policy_exits_0_and_1_with_fail_on_warn() {
    let d = workdir();
    record_pair(d.path());
    let warn_only = policy_with("  performance:\n    maximumLatencyIncreasePercent: {warn: 50}\n");
    let out = check_with_policy(d.path(), &warn_only, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("WARN"),
        "expected a warning in the output"
    );
    let out = check_with_policy(d.path(), &warn_only, &["--fail-on-warn"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn exit_2_for_an_unknown_policy_field() {
    let d = workdir();
    record_pair(d.path());
    let out = check_with_policy(
        d.path(),
        &policy_with("  cost:\n    maximumPerTaskk: 1\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(2));
    let err = stderr_of(&out);
    assert!(err.contains("maximumPerTaskk"), "{err}");
}

#[test]
fn exit_2_for_a_missing_file() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args([
            "check",
            "--baseline",
            "baseline.json",
            "--candidate",
            "nope.json",
            "--policy",
            "ballast.yaml",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("nope.json"));
}

#[test]
fn exit_2_for_a_missing_policy() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args([
            "check",
            "--baseline",
            "baseline.json",
            "--candidate",
            "candidate.json",
            "--policy",
            "missing.yaml",
        ])
        .assert()
        .code(2);
}

#[test]
fn exit_2_for_a_bad_format() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args([
            "check",
            "--baseline",
            "baseline.json",
            "--candidate",
            "candidate.json",
            "--policy",
            "ballast.yaml",
            "--format",
            "pdf",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("hint:"));
    ballast_in(d.path())
        .args(["compare", "baseline.json", "candidate.json", "-f", "xml"])
        .assert()
        .code(2);
}

#[test]
fn exit_2_for_malformed_yaml() {
    let d = TempDir::new().unwrap();
    let p = write(d.path(), "bad.yaml", "kind: [unterminated\n  - x: : :\n");
    ballast()
        .arg("validate")
        .arg(&p)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("error:"));
}

#[test]
fn exit_2_for_a_scenario_with_an_unknown_field() {
    let d = workdir();
    // Normalise line endings so the edit applies however the file was checked out.
    let text = std::fs::read_to_string(example("baseline.yaml"))
        .unwrap()
        .replace("\r\n", "\n");
    let bad = text.replace("execution:\n", "execution:\n  turbo: true\n");
    assert_ne!(text, bad);
    write(d.path(), "bad.yaml", &bad);
    ballast_in(d.path())
        .args(["record", "--scenario", "bad.yaml", "--output", "o.json"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("turbo"))
        .stderr(predicate::str::contains("hint:"));
    assert!(!d.path().join("o.json").exists(), "no output on failure");
}

#[test]
fn exit_2_for_unknown_flags_and_subcommands() {
    ballast().arg("frobnicate").assert().code(2);
    ballast().args(["demo", "--bogus"]).assert().code(2);
    ballast().assert().code(2);
}

#[test]
fn exit_2_for_wrong_api_version() {
    let d = TempDir::new().unwrap();
    let text = std::fs::read_to_string(example("ballast.yaml")).unwrap();
    let p = write(
        d.path(),
        "p.yaml",
        &text.replace("ballast.dev/v1alpha1", "ballast.dev/v9"),
    );
    ballast().arg("validate").arg(p).assert().code(2);
}

#[test]
fn exit_2_for_unrecognised_extension() {
    let d = TempDir::new().unwrap();
    let p = write(d.path(), "notes.txt", "hello");
    ballast()
        .arg("validate")
        .arg(p)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn exit_2_when_policy_currency_differs_from_the_catalogue() {
    let d = workdir();
    record_pair(d.path());
    let out = check_with_policy(
        d.path(),
        &policy_with("  cost:\n    currency: USD\n    maximumPerTask: \"2.00\"\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(2));
    let err = stderr_of(&out);
    assert!(
        err.contains("never converts") || err.contains("USD"),
        "{err}"
    );
}

#[test]
fn exit_4_when_there_are_too_few_runs() {
    let d = workdir();
    record_pair(d.path());
    let out = check_with_policy(
        d.path(),
        &policy_with("  evidence:\n    minimumRuns: 10\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(4), "{}", stderr_of(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("INSUFFICIENT EVIDENCE"));
}

fn mark_incomplete(dir: &std::path::Path, file: &str) {
    let p = dir.join(file);
    let mut v = read_json(&p);
    v["completeness"] = serde_json::json!({"missing": ["tool responses"]});
    std::fs::write(&p, serde_json::to_string(&v).unwrap()).unwrap();
}

#[test]
fn exit_4_when_a_trace_is_incomplete_by_default() {
    let d = workdir();
    record_pair(d.path());
    mark_incomplete(d.path(), "candidate.json");
    let out = check_with_policy(
        d.path(),
        &policy_with("  behaviour:\n    minimumSuccessRate: 0.5\n"),
        &[],
    );
    assert_eq!(out.status.code(), Some(4), "{}", stderr_of(&out));
}

#[test]
fn incomplete_evidence_follows_the_policy_setting() {
    let d = workdir();
    record_pair(d.path());
    mark_incomplete(d.path(), "baseline.json");
    for (action, code) in [("fail", 1), ("unknown", 4), ("warn", 0), ("ignore", 0)] {
        let out = check_with_policy(
            d.path(),
            &policy_with(&format!("  evidence:\n    incomplete: {action}\n")),
            &[],
        );
        assert_eq!(out.status.code(), Some(code), "incomplete: {action}");
    }
}

#[test]
fn exit_3_when_a_faulted_replay_is_expected_to_be_identical() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args([
            "replay",
            "--trace",
            "baseline.json",
            "--expect-identical",
            "--fault",
            "kind=error,tool=read_logs,run=0,occurrence=1",
            "--retry-attempts",
            "3",
        ])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("divergence"));
}

#[test]
fn replay_without_faults_is_identical_and_exits_0_with_expect_identical() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args(["replay", "--trace", "baseline.json", "--expect-identical"])
        .assert()
        .code(0)
        .stderr(predicate::str::contains("reproduced"));
}

// ---------------------------------------------------------------------------
// Errors explain how to recover

#[test]
fn errors_include_a_hint_line() {
    let d = TempDir::new().unwrap();
    let cases: Vec<(Vec<String>, &str)> = vec![
        (
            vec![
                "validate".into(),
                d.path().join("missing.json").display().to_string(),
            ],
            "hint:",
        ),
        (vec!["explain".into(), "BAL-NOPE-999".into()], "hint:"),
        (
            vec![
                "replay".into(),
                "--trace".into(),
                d.path().join("t.json").display().to_string(),
            ],
            "hint:",
        ),
    ];
    for (args, needle) in cases {
        let out = ballast().args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let err = stderr_of(&out);
        assert!(err.contains("error:"), "{args:?}: {err}");
        assert!(err.contains(needle), "{args:?}: {err}");
    }
}

#[test]
fn bad_fault_specs_explain_the_syntax() {
    let d = workdir();
    record_pair(d.path());
    for spec in ["tool=x", "kind=explode", "kind=error,run=minus", "nonsense"] {
        ballast_in(d.path())
            .args(["replay", "--trace", "baseline.json", "--fault", spec])
            .assert()
            .code(2)
            .stderr(predicate::str::contains("hint:"));
    }
}

#[test]
fn bad_key_value_flags_are_rejected() {
    let d = workdir();
    ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "baseline.yaml",
            "--output",
            "o.json",
            "--label",
            "novalue",
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("KEY=VALUE"));
}

// ---------------------------------------------------------------------------
// Malformed input

#[test]
fn truncated_json_trace_is_rejected() {
    let d = demo_dir();
    let full = std::fs::read_to_string(d.path().join("baseline.json")).unwrap();
    let cut = write(d.path(), "cut.json", &full[..full.len() / 2]);
    ballast()
        .arg("validate")
        .arg(&cut)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("error:"));
    ballast()
        .arg("compare")
        .arg(&cut)
        .arg(d.path().join("candidate.json"))
        .assert()
        .code(2);
}

#[test]
fn truncated_jsonl_trace_is_rejected() {
    let d = workdir();
    ballast_in(d.path())
        .args(["record", "--scenario", "baseline.yaml", "-o", "t.jsonl"])
        .assert()
        .success();
    let full = std::fs::read_to_string(d.path().join("t.jsonl")).unwrap();
    write(d.path(), "cut.jsonl", &full[..full.len() / 2]);
    ballast_in(d.path())
        .args(["validate", "cut.jsonl"])
        .assert()
        .code(2);
}

#[test]
fn binary_garbage_is_rejected_without_a_crash() {
    let d = TempDir::new().unwrap();
    let junk: Vec<u8> = (0..4096u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    for name in ["junk.json", "junk.jsonl", "junk.yaml"] {
        let p = d.path().join(name);
        std::fs::write(&p, &junk).unwrap();
        let out = ballast().arg("validate").arg(&p).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{name}: {}", stderr_of(&out));
        let err = stderr_of(&out);
        assert!(err.contains("error:"), "{name}: {err}");
        assert!(!err.contains("panicked"), "{name}: {err}");
    }
}

#[test]
fn a_file_over_the_input_limit_is_refused() {
    let d = TempDir::new().unwrap();
    let big = d.path().join("big.json");
    // 2 MB of valid-looking JSON whitespace padding.
    let mut text = String::from("{\"kind\":\"ExecutionTrace\",\"pad\":\"");
    text.push_str(&"x".repeat(2 * 1024 * 1024));
    text.push_str("\"}");
    std::fs::write(&big, text).unwrap();
    ballast()
        .args(["--max-input-bytes", "1000", "validate"])
        .arg(&big)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"))
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn the_input_limit_applies_to_every_command_that_reads_files() {
    let d = demo_dir();
    let b = d.path().join("baseline.json");
    let c = d.path().join("candidate.json");
    ballast()
        .args(["--max-input-bytes", "1000", "compare"])
        .arg(&b)
        .arg(&c)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"));
    ballast()
        .args(["--max-input-bytes", "1000", "replay", "--trace"])
        .arg(&b)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"));
    ballast()
        .args(["--max-input-bytes", "10", "validate"])
        .arg(d.path().join("ballast.yaml"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"));
}

#[test]
fn run_and_event_limits_are_enforced() {
    let d = demo_dir();
    ballast()
        .args(["--max-runs", "2", "validate"])
        .arg(d.path().join("baseline.json"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"));
    ballast()
        .args(["--max-events-per-run", "3", "validate"])
        .arg(d.path().join("baseline.json"))
        .assert()
        .code(2)
        .stderr(predicate::str::contains("exceeds the limit"));
}

#[test]
fn a_check_result_is_not_a_trace() {
    let d = demo_dir();
    ballast()
        .args(["compare"])
        .arg(d.path().join("results.json"))
        .arg(d.path().join("results.json"))
        .assert()
        .code(2);
}

// ---------------------------------------------------------------------------
// init

#[test]
fn init_writes_a_working_project_and_next_commands_run() {
    let d = TempDir::new().unwrap();
    let out = ballast_in(d.path())
        .args(["init", "--dir", "proj"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let err = stderr_of(&out);
    assert!(err.contains("Next:"), "{err}");
    let proj = d.path().join("proj");
    for f in [
        "ballast.yaml",
        "pricing.yaml",
        "scenarios/baseline.yaml",
        "scenarios/candidate.yaml",
        "scenarios/candidate-fixed.yaml",
    ] {
        assert!(proj.join(f).is_file(), "missing {f}");
    }

    // Run the printed "Next" commands, from the project directory.
    let next: Vec<&str> = err
        .lines()
        .skip_while(|l| !l.starts_with("Next:"))
        .skip(1)
        .map(str::trim)
        .filter(|l| l.starts_with("ballast "))
        .collect();
    assert_eq!(next.len(), 3, "{err}");
    let mut codes = Vec::new();
    for line in next {
        let args: Vec<&str> = line.split_whitespace().skip(1).collect();
        let o = ballast_in(&proj).args(&args).output().unwrap();
        codes.push((line.to_string(), o.status.code().unwrap()));
    }
    assert_eq!(codes[0].1, 0, "{codes:?}");
    assert_eq!(codes[1].1, 0, "{codes:?}");
    assert_eq!(codes[2].1, 1, "the starter candidate regresses: {codes:?}");
    assert!(proj.join("baseline.json").is_file());
    assert!(proj.join("candidate.json").is_file());
}

#[test]
fn init_refuses_to_overwrite_without_force() {
    let d = TempDir::new().unwrap();
    ballast_in(d.path()).arg("init").assert().success();
    let before = std::fs::read_to_string(d.path().join("ballast.yaml")).unwrap();
    write(d.path(), "ballast.yaml", "# customised\n");
    ballast_in(d.path())
        .arg("init")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("already exists"))
        .stderr(predicate::str::contains("--force"));
    assert_eq!(
        std::fs::read_to_string(d.path().join("ballast.yaml")).unwrap(),
        "# customised\n",
        "an existing file must not be touched"
    );
    ballast_in(d.path())
        .args(["init", "--force"])
        .assert()
        .success();
    assert_eq!(
        std::fs::read_to_string(d.path().join("ballast.yaml")).unwrap(),
        before
    );
}

#[test]
fn init_quiet_prints_nothing() {
    let d = TempDir::new().unwrap();
    ballast_in(d.path())
        .args(["--quiet", "init"])
        .assert()
        .success()
        .stdout("")
        .stderr("");
}

// ---------------------------------------------------------------------------
// explain, version, schema

#[test]
fn explain_lists_every_rule() {
    let out = ballast().arg("explain").output().unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for id in [
        "BAL-BEH-001",
        "BAL-INF-001",
        "BAL-PRM-001",
        "BAL-DAT-001",
        "BAL-CST-001",
        "BAL-PRF-001",
        "BAL-REL-001",
        "BAL-EVD-001",
    ] {
        assert!(text.contains(id), "{id} not listed");
    }
    assert_eq!(text.matches("BAL-").count(), 28, "{text}");
}

#[test]
fn explain_one_rule() {
    ballast()
        .args(["explain", "BAL-CST-002", "--color", "never"])
        .assert()
        .success()
        .stdout(predicate::str::contains("BAL-CST-002"))
        .stdout(predicate::str::contains("spec.cost.maximumIncreasePercent"))
        .stdout(predicate::str::contains("Remediation:"));
}

#[test]
fn explain_is_case_insensitive_about_rule_ids() {
    ballast()
        .args(["explain", "bal-cst-002"])
        .assert()
        .success()
        .stdout(predicate::str::contains("BAL-CST-002"));
}

#[test]
fn explain_unknown_rule_is_an_error() {
    ballast()
        .args(["explain", "BAL-XXX-000"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("hint:"));
}

#[test]
fn explain_a_check_result() {
    let d = demo_dir();
    let results = d.path().join("results.json");
    let failing = ballast()
        .args(["explain", "--color", "never"])
        .arg(&results)
        .output()
        .unwrap();
    assert!(failing.status.success());
    let text = String::from_utf8(failing.stdout).unwrap();
    assert!(text.contains("BAL-INF-001"));
    assert!(text.contains("Unapproved resource mutation"));
    assert!(!text.contains("PASS  "), "passing rules need --all");

    let all = ballast()
        .args(["explain", "--color", "never", "--all"])
        .arg(&results)
        .output()
        .unwrap();
    let all = String::from_utf8(all.stdout).unwrap();
    assert!(all.contains("PASS"));
    assert!(all.len() > text.len());

    ballast()
        .args(["explain", "--color", "never", "--finding", "BAL-DAT-001"])
        .arg(&results)
        .assert()
        .success()
        .stdout(predicate::str::contains("BAL-DAT-001"))
        .stdout(predicate::str::contains("BAL-INF-001").not());
}

#[test]
fn version_prints_and_has_a_json_form() {
    ballast()
        .arg("version")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("ballast "));
    let out = ballast().args(["version", "--json"]).output().unwrap();
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["apiVersion"], "ballast.dev/v1alpha1");
    assert_eq!(v["network"], "never used");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    ballast()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(env!("CARGO_PKG_VERSION")));
}

#[test]
fn schema_writes_six_valid_json_files() {
    let d = TempDir::new().unwrap();
    let dir = d.path().join("s");
    ballast()
        .args(["schema", "--dir"])
        .arg(&dir)
        .assert()
        .success();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "check-result.schema.json",
            "comparison.schema.json",
            "policy.schema.json",
            "pricing.schema.json",
            "scenario.schema.json",
            "trace.schema.json"
        ]
    );
    for n in &names {
        let v = read_json(&dir.join(n));
        assert!(v.is_object(), "{n}");
        assert!(v["$comment"].as_str().unwrap().contains("ballast schema"));
    }
}

// ---------------------------------------------------------------------------
// replay

#[test]
fn replay_reproduces_a_recording_exactly() {
    let d = workdir();
    record_pair(d.path());
    let out = ballast_in(d.path())
        .args(["replay", "--trace", "baseline.json", "--output", "r.json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let err = stderr_of(&out);
    assert!(err.contains("reproduced"), "{err}");
    let replayed = read_json(&d.path().join("r.json"));
    let original = read_json(&d.path().join("baseline.json"));
    assert_eq!(replayed["metadata"]["origin"], "replayed");
    assert_eq!(
        replayed["runs"].as_array().unwrap().len(),
        original["runs"].as_array().unwrap().len()
    );
    for (a, b) in replayed["runs"]
        .as_array()
        .unwrap()
        .iter()
        .zip(original["runs"].as_array().unwrap())
    {
        assert_eq!(
            a["events"].as_array().unwrap().len(),
            b["events"].as_array().unwrap().len()
        );
        assert_eq!(a["outcome"], b["outcome"]);
    }
}

#[test]
fn replay_with_a_fault_reports_divergences() {
    let d = workdir();
    record_pair(d.path());
    let out = ballast_in(d.path())
        .args([
            "replay",
            "--trace",
            "baseline.json",
            "--output",
            "r.json",
            "--fault",
            "kind=error,tool=read_logs,run=0,occurrence=1",
            "--retry-attempts",
            "3",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "divergence alone is not an error"
    );
    let err = stderr_of(&out);
    assert!(err.contains("divergence"), "{err}");
    assert!(!err.contains("reproduced"), "{err}");
    let r = read_json(&d.path().join("r.json"));
    let original = read_json(&d.path().join("baseline.json"));
    assert_ne!(r["runs"][0]["events"], original["runs"][0]["events"]);
}

#[test]
fn replay_faults_are_deterministic() {
    let d = workdir();
    record_pair(d.path());
    let run = |name: &str| {
        ballast_in(d.path())
            .args([
                "replay",
                "--trace",
                "baseline.json",
                "--output",
                name,
                "--fault",
                "kind=timeout,tool=get_service_health,run=1",
                "--retry-attempts",
                "2",
            ])
            .assert()
            .success();
        std::fs::read(d.path().join(name)).unwrap()
    };
    assert_eq!(run("a.json"), run("b.json"));
}

#[test]
fn a_replayed_trace_is_comparable_with_its_recording() {
    let d = workdir();
    record_pair(d.path());
    ballast_in(d.path())
        .args([
            "replay",
            "--trace",
            "baseline.json",
            "-o",
            "r.json",
            "--fault",
            "kind=error,tool=read_logs,run=0,occurrence=1",
            "--retry-attempts",
            "3",
        ])
        .assert()
        .success();
    ballast_in(d.path())
        .args(["compare", "baseline.json", "r.json", "--format", "json"])
        .assert()
        .success();
}

// ---------------------------------------------------------------------------
// Integrations

#[test]
fn record_attaches_plimsoll_reach() {
    let d = workdir();
    let out = ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "candidate.yaml",
            "-o",
            "c.json",
            "--plimsoll",
        ])
        .arg(fixture("plimsoll-candidate.json"))
        .args(["--plimsoll-agent", "payments/triage"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("Plimsoll"));
    let t = read_json(&d.path().join("c.json"));
    let potential = t["permissions"]["potential"].as_array().unwrap();
    assert!(
        potential.iter().any(|g| g["source"] == "plimsoll"),
        "no plimsoll grants in {potential:?}"
    );
}

#[test]
fn plimsoll_needs_an_agent() {
    let d = workdir();
    ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "candidate.yaml",
            "-o",
            "c.json",
            "--plimsoll",
        ])
        .arg(fixture("plimsoll-candidate.json"))
        .assert()
        .code(2);
}

#[test]
fn plimsoll_for_an_unknown_agent_is_an_error() {
    let d = workdir();
    ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "candidate.yaml",
            "-o",
            "c.json",
            "--plimsoll",
        ])
        .arg(fixture("plimsoll-candidate.json"))
        .args(["--plimsoll-agent", "payments/nobody"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("nobody"));
}

#[test]
fn record_imports_otel_spans_and_they_compare() {
    let d = TempDir::new().unwrap();
    for side in ["baseline", "candidate"] {
        let out = ballast_in(d.path())
            .args(["record", "--otel"])
            .arg(fixture(&format!("otel-{side}.json")))
            .args(["--output", &format!("{side}.json")])
            .args(["--scenario-id", "payments-triage"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{side}: {}", stderr_of(&out));
        let t = read_json(&d.path().join(format!("{side}.json")));
        assert_eq!(t["metadata"]["origin"], "imported");
        assert_eq!(t["agent"]["name"], "payments/triage");
    }
    let out = ballast_in(d.path())
        .args([
            "compare",
            "baseline.json",
            "candidate.json",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["kind"], "Comparison");
}

#[test]
fn otel_import_requires_a_scenario_id() {
    let d = TempDir::new().unwrap();
    ballast_in(d.path())
        .args(["record", "--otel"])
        .arg(fixture("otel-baseline.json"))
        .args(["--output", "o.json"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--scenario-id"));
}

#[test]
fn record_needs_a_scenario_or_otel() {
    let d = workdir();
    ballast_in(d.path())
        .args(["record", "-o", "o.json"])
        .assert()
        .code(2);
    ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "baseline.yaml",
            "--otel",
            "x.json",
            "-o",
            "o.json",
        ])
        .assert()
        .code(2);
}

#[test]
fn otel_only_flags_are_rejected_with_a_scenario() {
    let d = workdir();
    for flag in [
        ["--agent-name", "x"],
        ["--agent-version", "1"],
        ["--region-map", "a.example=GB"],
        ["--scenario-id", "s"],
    ] {
        ballast_in(d.path())
            .args(["record", "--scenario", "baseline.yaml", "-o", "o.json"])
            .args(flag)
            .assert()
            .code(2);
    }
}

#[test]
fn explain_help_example_is_a_real_rule() {
    let out = ballast().args(["explain", "--help"]).output().unwrap();
    let help = String::from_utf8(out.stdout).unwrap();
    let id = help
        .split_whitespace()
        .find(|w| w.starts_with("BAL-"))
        .expect("help names an example rule")
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    ballast().args(["explain", id]).assert().success();
}

#[test]
fn bonded_and_lift_fixtures_attach() {
    let d = workdir();
    let out = ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "candidate.yaml",
            "-o",
            "c.json",
            "--bonded",
        ])
        .arg(fixture("bonded-candidate.json"))
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(stderr_of(&out).contains("Bonded"));
    let t = read_json(&d.path().join("c.json"));
    assert!(!t["dataFlows"].as_array().unwrap().is_empty());
}
