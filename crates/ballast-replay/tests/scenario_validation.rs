#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::io::Limits;
use ballast_replay::{Scenario, scenario_schema};
use common::{BASIC, doc, rejection, scenario};

const TOOLS: &str = "tools:\n  - {name: t1}\n  - {name: t2, failureRate: '0.5'}";
const FINAL: &str = "  - final: {taskCompleted: true}";

#[test]
fn the_example_scenario_is_valid() {
    let s = scenario(BASIC);
    assert_eq!(s.metadata.name, "incident-investigation");
    assert_eq!(s.execution.runs, 5);
    assert_eq!(s.tools.len(), 4);
}

#[test]
fn defaults_apply() {
    let s = scenario(&doc("", FINAL));
    assert_eq!(s.execution.runs, 1);
    assert_eq!(s.execution.seed, 0);
    assert_eq!(s.execution.timeouts.tool_ms, 30_000);
    assert_eq!(s.execution.timeouts.run_ms, 3_600_000);
    assert_eq!(s.execution.retry.max_attempts, 1);
    assert!(!s.execution.retry.retry_succeeded);
}

#[test]
fn digest_is_stable_and_content_sensitive() {
    let a = scenario(BASIC);
    assert_eq!(a.digest(), scenario(BASIC).digest());
    assert!(a.digest().starts_with("sha256:"));
    let b = scenario(&BASIC.replace("seed: 42", "seed: 43"));
    assert_ne!(a.digest(), b.digest());
}

#[test]
fn unknown_fields_are_rejected_with_a_hint() {
    let yaml = doc("surprise: 1", FINAL);
    let msg = rejection(&yaml);
    assert!(msg.contains("unknown field"), "{msg}");
    assert!(msg.contains("remove or correct"), "{msg}");
}

#[test]
fn unknown_fields_in_nested_structs_are_rejected() {
    let msg = rejection(&doc("execution: {runs: 1, bogus: 2}", FINAL));
    assert!(msg.contains("unknown field"), "{msg}");
}

#[test]
fn wrong_api_version_and_kind() {
    let y = doc("", FINAL).replace("ballast.dev/v1alpha1", "ballast.dev/v9");
    assert!(rejection(&y).contains("apiVersion"));
    let y = doc("", FINAL).replace("kind: Scenario", "kind: Other");
    assert!(rejection(&y).contains("kind"));
}

#[test]
fn missing_final_step() {
    let msg = rejection(&doc(TOOLS, "  - tool: t1"));
    assert!(msg.contains("no `final` step"), "{msg}");
    assert!(msg.contains("taskCompleted"), "{msg}");
}

#[test]
fn final_must_be_last_and_unique() {
    let msg = rejection(&doc(TOOLS, &format!("{FINAL}\n  - tool: t1")));
    assert!(msg.contains("must be the last step"), "{msg}");
    let msg = rejection(&doc(TOOLS, &format!("{FINAL}\n{FINAL}")));
    assert!(msg.contains("last"), "{msg}");
}

#[test]
fn unknown_tool_lists_the_known_ones() {
    let msg = rejection(&doc(TOOLS, &format!("  - tool: nope\n{FINAL}")));
    assert!(msg.contains("\"nope\" is not defined"), "{msg}");
    assert!(msg.contains("t1, t2"), "{msg}");
}

#[test]
fn bad_failure_rate() {
    let msg = rejection(&doc("tools:\n  - {name: x, failureRate: '1.5'}", FINAL));
    assert!(msg.contains("failureRate is 1.5"), "{msg}");
    let msg = rejection(&doc("tools:\n  - {name: x, failureRate: '-0.1'}", FINAL));
    assert!(msg.contains("failureRate"), "{msg}");
}

#[test]
fn duplicate_tool_names() {
    let msg = rejection(&doc("tools:\n  - {name: x}\n  - {name: x}", FINAL));
    assert!(msg.contains("used more than once"), "{msg}");
}

#[test]
fn runs_bounds() {
    assert!(rejection(&doc("execution: {runs: 0}", FINAL)).contains("execution.runs"));
    assert!(rejection(&doc("execution: {runs: 10001}", FINAL)).contains("execution.runs"));
    scenario(&doc("execution: {runs: 10000}", FINAL));
}

#[test]
fn jitter_and_attempt_bounds() {
    assert!(rejection(&doc("execution: {latencyJitterPercent: 101}", FINAL)).contains("0 to 100"));
    assert!(rejection(&doc("execution: {retry: {maxAttempts: 0}}", FINAL)).contains("maxAttempts"));
}

#[test]
fn steps_must_set_exactly_one_kind() {
    let msg = rejection(&doc(
        TOOLS,
        &format!("  - {{tool: t1, final: {{taskCompleted: true}}}}\n{FINAL}"),
    ));
    assert!(msg.contains("exactly one"), "{msg}");
    let msg = rejection(&doc(TOOLS, &format!("  - {{}}\n{FINAL}")));
    assert!(msg.contains("exactly one"), "{msg}");
}

#[test]
fn tool_only_fields_on_other_steps() {
    let msg = rejection(&doc(
        "",
        &format!("  - {{model: {{inputTokens: 1, outputTokens: 1}}, repeat: 2}}\n{FINAL}"),
    ));
    assert!(msg.contains("only valid on a tool step"), "{msg}");
}

#[test]
fn repeat_must_be_positive() {
    let msg = rejection(&doc(
        TOOLS,
        &format!("  - {{tool: t1, repeat: 0}}\n{FINAL}"),
    ));
    assert!(msg.contains("repeat"), "{msg}");
}

#[test]
fn model_step_needs_a_model() {
    let y = doc(
        "",
        &format!("  - model: {{inputTokens: 1, outputTokens: 1}}\n{FINAL}"),
    )
    .replace("model: {provider: p, id: m}\n", "");
    assert!(rejection(&y).contains("top-level `model`"));
}

#[test]
fn faults_are_checked() {
    let steps = format!("  - tool: t1\n{FINAL}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: error, tool: ghost}}"),
        &steps,
    ));
    assert!(msg.contains("ghost"), "{msg}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: error}}"),
        &steps,
    ));
    assert!(msg.contains("needs a tool"), "{msg}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: terminate}}"),
        &steps,
    ));
    assert!(msg.contains("afterStep"), "{msg}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: terminate, afterStep: 1}}"),
        &steps,
    ));
    assert!(msg.contains("final step"), "{msg}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: error, tool: t1, run: 3}}"),
        &steps,
    ));
    assert!(msg.contains("run 3 does not exist"), "{msg}");
    let msg = rejection(&doc(
        &format!("{TOOLS}\nfaults:\n  - {{kind: error, tool: t1, occurrence: 0}}"),
        &steps,
    ));
    assert!(msg.contains("occurrence"), "{msg}");
}

#[test]
fn mcp_server_references_must_exist() {
    let msg = rejection(&doc("tools:\n  - {name: x, server: ghost}", FINAL));
    assert!(msg.contains("ghost"), "{msg}");
    assert!(msg.contains("mcpServers"), "{msg}");
    scenario(&doc(
        "mcpServers:\n  - {id: ghost}\ntools:\n  - {name: x, server: ghost}",
        FINAL,
    ));
}

#[test]
fn load_reads_a_file_and_names_it_in_errors() {
    let dir = tempfile_dir();
    let good = dir.join("good.yaml");
    std::fs::write(&good, BASIC).unwrap();
    assert!(Scenario::load(&good, &Limits::default()).is_ok());
    let bad = dir.join("bad.yaml");
    std::fs::write(&bad, doc("surprise: 1", FINAL)).unwrap();
    let err = Scenario::load(&bad, &Limits::default())
        .unwrap_err()
        .to_string();
    assert!(err.contains("bad.yaml"), "{err}");
    assert!(Scenario::load(&dir.join("missing.yaml"), &Limits::default()).is_err());
}

fn tempfile_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("ballast-replay-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn schema_describes_the_document() {
    let schema = scenario_schema();
    let text = schema.to_string();
    assert!(text.contains("apiVersion"));
    assert!(text.contains("latencyJitterPercent"));
}
