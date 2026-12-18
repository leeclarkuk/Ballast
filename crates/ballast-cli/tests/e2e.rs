//! End-to-end workflows through the real binary, in a temporary directory,
//! exactly as the README describes them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::*;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

/// The workflow from the brief: record, compare, check, report.
#[test]
fn record_compare_check_report_workflow() {
    let d = workdir();
    let p = d.path();

    for (scenario, out) in [
        ("baseline.yaml", "baseline.json"),
        ("candidate.yaml", "candidate.json"),
    ] {
        ballast_in(p)
            .args(["record", "--scenario", scenario, "--output", out])
            .assert()
            .success()
            .stderr(predicate::str::contains("recorded 5 simulated run(s)"));
    }

    // compare: a description, never a verdict, so it exits 0.
    ballast_in(p)
        .args([
            "compare",
            "baseline.json",
            "candidate.json",
            "--color",
            "never",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("restart_deployment"));
    ballast_in(p)
        .args([
            "compare",
            "baseline.json",
            "candidate.json",
            "-f",
            "markdown",
        ])
        .assert()
        .success();
    let cmp = ballast_in(p)
        .args(["compare", "baseline.json", "candidate.json", "-f", "json"])
        .output()
        .unwrap();
    let cmp: Value = serde_json::from_slice(&cmp.stdout).unwrap();
    assert_eq!(cmp["kind"], "Comparison");
    assert_eq!(cmp["baseline"]["agent"]["version"], "1.0.0");
    assert_eq!(cmp["candidate"]["agent"]["version"], "2.0.0");

    // check: the candidate regresses.
    ballast_in(p)
        .args([
            "check",
            "--baseline",
            "baseline.json",
            "--candidate",
            "candidate.json",
            "--policy",
            "ballast.yaml",
            "--format",
            "json",
            "--output",
            "results.json",
        ])
        .assert()
        .code(1);
    let results = read_json(&p.join("results.json"));
    assert_eq!(results["decision"], "fail");
    assert_eq!(results["policy"]["name"], "production-agent");
    assert_eq!(results["policy"]["path"], "ballast.yaml");

    // report: render the stored result in every format.
    for (format, needle) in [
        ("html", "<html"),
        ("markdown", "BAL-INF-001"),
        ("terminal", "DEPLOYMENT BLOCKED"),
        ("junit", "<testsuites"),
        ("sarif", "\"2.1.0\""),
        ("json", "\"CheckResult\""),
    ] {
        let out = ballast_in(p)
            .args(["report", "--input", "results.json", "--format", format])
            .args(["--color", "never"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{format}: {}", stderr_of(&out));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.contains(needle), "{format} lacks {needle}");
    }
    // `report` defaults to html and writes files with --output.
    ballast_in(p)
        .args(["report", "-i", "results.json", "-o", "r.html"])
        .assert()
        .success();
    assert!(
        std::fs::read_to_string(p.join("r.html"))
            .unwrap()
            .contains("<html")
    );
}

#[test]
fn the_fixed_candidate_passes_through_the_same_workflow() {
    let d = workdir();
    let p = d.path();
    for (scenario, out) in [
        ("baseline.yaml", "baseline.json"),
        ("candidate-fixed.yaml", "fixed.json"),
    ] {
        ballast_in(p)
            .args(["record", "--scenario", scenario, "-o", out])
            .assert()
            .success();
    }
    ballast_in(p)
        .args([
            "check",
            "--baseline",
            "baseline.json",
            "--candidate",
            "fixed.json",
            "--policy",
            "ballast.yaml",
            "--color",
            "never",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("DEPLOYMENT ALLOWED"));
}

#[test]
fn report_accepts_a_comparison_document() {
    let d = workdir();
    let p = d.path();
    for (scenario, out) in [
        ("baseline.yaml", "baseline.json"),
        ("candidate.yaml", "candidate.json"),
    ] {
        ballast_in(p)
            .args(["record", "--scenario", scenario, "-o", out])
            .assert()
            .success();
    }
    ballast_in(p)
        .args([
            "compare",
            "baseline.json",
            "candidate.json",
            "-f",
            "json",
            "-o",
            "cmp.json",
        ])
        .assert()
        .success();
    ballast_in(p)
        .args(["report", "-i", "cmp.json", "-f", "markdown"])
        .assert()
        .success();
    ballast_in(p)
        .arg("validate")
        .arg("cmp.json")
        .assert()
        .success()
        .stdout(predicate::str::contains("comparison"));
}

#[test]
fn report_rejects_a_trace() {
    let d = workdir();
    ballast_in(d.path())
        .args(["record", "--scenario", "baseline.yaml", "-o", "t.json"])
        .assert()
        .success();
    ballast_in(d.path())
        .args(["report", "-i", "t.json"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("CheckResult"));
}

// ---------------------------------------------------------------------------
// JSON Lines

#[test]
fn jsonl_traces_round_trip_through_every_reader() {
    let d = workdir();
    let p = d.path();
    ballast_in(p)
        .args(["record", "--scenario", "baseline.yaml", "-o", "b.json"])
        .assert()
        .success();
    ballast_in(p)
        .args(["record", "--scenario", "baseline.yaml", "-o", "b.jsonl"])
        .assert()
        .success();

    // One JSON value per line, each line parses.
    let text = std::fs::read_to_string(p.join("b.jsonl")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.len() > 5);
    for l in &lines {
        serde_json::from_str::<Value>(l).unwrap();
    }

    ballast_in(p)
        .args(["validate", "b.jsonl"])
        .assert()
        .success()
        .stdout(predicate::str::contains("5 run(s)"))
        .stdout(predicate::str::contains("40 event(s)"));

    // A JSONL trace compares as equal to the JSON one.
    let out = ballast_in(p)
        .args(["compare", "b.json", "b.jsonl", "-f", "json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr_of(&out));
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    for m in v["metrics"].as_array().unwrap() {
        if let Some(abs) = m["absolute"].as_str() {
            assert!(
                abs.parse::<f64>().unwrap() == 0.0,
                "{} differs between json and jsonl: {abs}",
                m["id"]
            );
        }
    }
    assert!(v["changes"].as_array().unwrap().is_empty());
}

#[test]
fn check_reads_jsonl_traces() {
    let d = workdir();
    let p = d.path();
    for (s, o) in [("baseline.yaml", "b.jsonl"), ("candidate.yaml", "c.jsonl")] {
        ballast_in(p)
            .args(["record", "--scenario", s, "-o", o])
            .assert()
            .success();
    }
    ballast_in(p)
        .args([
            "check",
            "--baseline",
            "b.jsonl",
            "--candidate",
            "c.jsonl",
            "--policy",
            "ballast.yaml",
        ])
        .assert()
        .code(1);
}

#[test]
fn replay_reads_and_writes_jsonl() {
    let d = workdir();
    let p = d.path();
    ballast_in(p)
        .args(["record", "--scenario", "baseline.yaml", "-o", "b.jsonl"])
        .assert()
        .success();
    ballast_in(p)
        .args([
            "replay",
            "--trace",
            "b.jsonl",
            "-o",
            "r.jsonl",
            "--expect-identical",
        ])
        .assert()
        .success()
        .stderr(predicate::str::contains("reproduced"));
    assert!(p.join("r.jsonl").is_file());
}

#[test]
fn recording_is_deterministic() {
    let d = workdir();
    let p = d.path();
    for name in ["a.json", "b.json"] {
        ballast_in(p)
            .args(["record", "--scenario", "candidate.yaml", "-o", name])
            .assert()
            .success();
    }
    assert_eq!(
        std::fs::read(p.join("a.json")).unwrap(),
        std::fs::read(p.join("b.json")).unwrap()
    );
}

#[test]
fn record_labels_are_stored() {
    let d = workdir();
    ballast_in(d.path())
        .args([
            "record",
            "--scenario",
            "baseline.yaml",
            "-o",
            "t.json",
            "--label",
            "commit=abc123",
            "--label",
            "env=ci",
        ])
        .assert()
        .success();
    let t = read_json(&d.path().join("t.json"));
    assert_eq!(t["metadata"]["labels"]["commit"], "abc123");
    assert_eq!(t["metadata"]["labels"]["env"], "ci");
}

#[test]
fn quiet_suppresses_status_messages_but_not_results() {
    let d = workdir();
    ballast_in(d.path())
        .args([
            "--quiet",
            "record",
            "--scenario",
            "baseline.yaml",
            "-o",
            "t.json",
        ])
        .assert()
        .success()
        .stderr("");
    ballast_in(d.path())
        .args(["--quiet", "version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("ballast"));
}

#[test]
fn no_pricing_catalogue_prints_a_synthetic_prices_note() {
    let d = workdir();
    record_both(d.path());
    ballast_in(d.path())
        .args(["compare", "baseline.json", "candidate.json"])
        .assert()
        .success()
        .stderr(predicate::str::contains("synthetic prices"));
}

fn record_both(p: &std::path::Path) {
    for (s, o) in [
        ("baseline.yaml", "baseline.json"),
        ("candidate.yaml", "candidate.json"),
    ] {
        ballast_in(p)
            .args(["record", "--scenario", s, "-o", o])
            .assert()
            .success();
    }
}

#[test]
fn a_custom_pricing_catalogue_changes_the_costs() {
    let d = workdir();
    let p = d.path();
    record_both(p);
    // Double every price of the synthetic catalogue.
    let catalogue =
        std::fs::read_to_string(root().join("crates/ballast-cost/data/synthetic.yaml")).unwrap();
    ballast_in(p)
        .args(["init", "--dir", "i"])
        .assert()
        .success();
    let init_pricing = std::fs::read_to_string(p.join("i/pricing.yaml")).unwrap();
    assert_eq!(
        init_pricing, catalogue,
        "init ships the synthetic catalogue"
    );
    let doubled = catalogue
        .replace("inputPerMillion: \"2.40\"", "inputPerMillion: \"4.80\"")
        .replace("outputPerMillion: \"12.00\"", "outputPerMillion: \"24.00\"")
        .replace(
            "cachedInputPerMillion: \"0.24\"",
            "cachedInputPerMillion: \"0.48\"",
        );
    assert!(doubled != catalogue);
    write(p, "pricing.yaml", &doubled);

    let cost_of = |extra: &[&str]| -> String {
        let out = ballast_in(p)
            .args(["compare", "baseline.json", "candidate.json", "-f", "json"])
            .args(extra)
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stderr_of(&out));
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        v["baseline"]["cost"]["total"].as_str().unwrap().to_string()
    };
    let default = cost_of(&[]);
    let custom = cost_of(&["--pricing", "pricing.yaml"]);
    assert_ne!(default, custom);
}

// ---------------------------------------------------------------------------
// Redaction, end to end

/// The example baseline with a secret in one tool call's arguments and the
/// given redaction mode.
fn scenario_with_secret(mode: &str) -> String {
    let text = std::fs::read_to_string(example("baseline.yaml")).unwrap();
    let with_secret = text.replace(
        "arguments: {service: checkout}",
        "arguments: {service: checkout, authorization: \"Bearer abcdefghijklmnop\"}",
    );
    assert!(
        text != with_secret,
        "the scenario no longer has the step this test edits"
    );
    let with_mode = with_secret.replace(
        "redaction:\n  mode: hash",
        &format!("redaction:\n  mode: {mode}"),
    );
    assert!(
        text.contains("redaction:\n  mode: hash"),
        "the scenario no longer declares its redaction mode in the expected form"
    );
    with_mode
}

fn record_text(text: &str, out: &str) -> (TempDir, String) {
    let d = TempDir::new().unwrap();
    write(d.path(), "s.yaml", text);
    ballast_in(d.path())
        .args(["record", "--scenario", "s.yaml", "-o", out])
        .assert()
        .success();
    let recorded = std::fs::read_to_string(d.path().join(out)).unwrap();
    (d, recorded)
}

fn tool_calls(trace: &Value) -> Vec<&Value> {
    trace["runs"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["events"].as_array().unwrap())
        .filter(|e| e["type"] == "toolCall")
        .collect()
}

#[test]
fn retain_mode_redacts_a_bearer_token_in_the_recorded_trace() {
    for out in ["t.json", "t.jsonl"] {
        let (_d, text) = record_text(&scenario_with_secret("retain"), out);
        assert!(
            !text.contains("abcdefghijklmnop"),
            "{out}: the token is stored"
        );
        assert!(text.contains("[REDACTED:bearer-token]"), "{out}");
        assert!(
            text.contains("checkout"),
            "{out}: non-secret arguments are kept"
        );
    }
    let (_d, text) = record_text(&scenario_with_secret("retain"), "t.json");
    let trace: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(trace["redaction"]["mode"], "retain");
    assert!(trace["redaction"]["valuesRedacted"].as_u64().unwrap() >= 5);
    assert!(
        trace["redaction"]["rulesMatched"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r == "bearer-token")
    );
    let with_args = tool_calls(&trace)
        .into_iter()
        .filter(|c| c.get("arguments").is_some())
        .count();
    assert!(with_args > 0, "retain mode keeps arguments");
}

#[test]
fn hash_mode_stores_no_arguments_at_all() {
    let (_d, text) = record_text(&scenario_with_secret("hash"), "t.json");
    assert!(!text.contains("abcdefghijklmnop"));
    assert!(!text.contains("Bearer"));
    let trace: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(trace["redaction"]["mode"], "hash");
    let calls = tool_calls(&trace);
    assert!(!calls.is_empty());
    for c in calls {
        assert!(c.get("arguments").is_none(), "arguments stored: {c}");
        assert!(c["argumentsHash"].is_string(), "hash missing: {c}");
    }
    assert!(
        !text.contains("\"arguments\""),
        "no `arguments` field anywhere"
    );
}

#[test]
fn drop_mode_stores_neither_arguments_nor_their_hash() {
    let (_d, text) = record_text(&scenario_with_secret("drop"), "t.json");
    assert!(!text.contains("abcdefghijklmnop"));
    let trace: Value = serde_json::from_str(&text).unwrap();
    for c in tool_calls(&trace) {
        assert!(c.get("arguments").is_none());
        assert!(c.get("argumentsHash").is_none());
    }
}

#[test]
fn the_hash_of_a_call_does_not_reveal_the_secret_but_distinguishes_calls() {
    let (_d1, a) = record_text(&scenario_with_secret("hash"), "t.json");
    let (_d2, b) = record_text(
        &scenario_with_secret("hash").replace("abcdefghijklmnop", "zyxwvutsrqponmlk"),
        "t.json",
    );
    assert_ne!(a, b, "different arguments give different digests");
}

#[test]
fn a_secret_in_a_scenario_never_reaches_a_check_report() {
    let d = TempDir::new().unwrap();
    write(d.path(), "b.yaml", &scenario_with_secret("retain"));
    std::fs::copy(example("ballast.yaml"), d.path().join("ballast.yaml")).unwrap();
    ballast_in(d.path())
        .args(["record", "--scenario", "b.yaml", "-o", "b.json"])
        .assert()
        .success();
    let out = ballast_in(d.path())
        .args([
            "check",
            "--baseline",
            "b.json",
            "--candidate",
            "b.json",
            "--policy",
            "ballast.yaml",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", stderr_of(&out));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("abcdefghijklmnop"));
}
