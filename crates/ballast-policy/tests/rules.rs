//! Every rule family at its boundaries: exactly at the limit, just over it,
//! in the warning band, from a zero baseline, and with unknown values.
//!
//! Comparisons are built from hand-made traces, priced with the synthetic
//! catalogue (output tokens cost £12.00 per million, so 1,000,000 output
//! tokens are exactly £12.00).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use Decision::{Fail, Pass, Unknown, Warn};
use ballast_core::compare::Comparison;
use ballast_core::evidence::Basis;
use ballast_core::finding::{Decision, Finding};
use ballast_core::trace::{CallStatus, OperationKind, Trace};
use ballast_cost::Catalogue;
use ballast_policy::{Policy, RULES, check, evaluate, glob_match, rule};
use common::*;

// ---------------------------------------------------------------------------
// Helpers

/// A policy whose `spec` is `body`, written without indentation.
fn policy(body: &str) -> Policy {
    let indented: String = body.lines().map(|l| format!("  {l}\n")).collect();
    let text = format!(
        "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {{name: test}}\nspec:\n{indented}"
    );
    Policy::parse(&text, "test policy").unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn comparison(b: &Trace, c: &Trace) -> Comparison {
    ballast_diff::compare(b, c, &Catalogue::synthetic()).unwrap()
}

fn findings(body: &str, b: &Trace, c: &Trace) -> Vec<Finding> {
    evaluate(&policy(body), &comparison(b, c)).unwrap()
}

fn finding(body: &str, b: &Trace, c: &Trace, id: &str) -> Finding {
    findings(body, b, c)
        .into_iter()
        .find(|f| f.id == id)
        .unwrap_or_else(|| panic!("no {id} finding"))
}

fn verdict(body: &str, b: &Trace, c: &Trace, id: &str) -> Decision {
    finding(body, b, c, id).decision
}

/// A one-run trace of `n` successful calls to one tool.
fn calls(n: usize) -> Trace {
    trace(vec![run(1000, (0..n).map(|_| tool("t")).collect())])
}

/// A one-run trace whose only event is `output` output tokens.
fn spend(output: u64) -> Trace {
    trace(vec![run(1000, vec![model(0, output, 0)])])
}

fn one(events: Vec<ballast_core::trace::Event>) -> Trace {
    trace(vec![run(1000, events)])
}

fn empty() -> Trace {
    one(vec![])
}

// ---------------------------------------------------------------------------
// BAL-BEH-001 success rate

#[test]
fn success_rate_exactly_at_the_minimum_passes() {
    let mut runs = runs_of(4, || run(1, vec![]));
    runs.push(run(1, vec![]).failed_task());
    let c = trace(runs); // 4 of 5 = 0.8
    assert_eq!(
        verdict(
            "behaviour: {minimumSuccessRate: 0.8}",
            &empty(),
            &c,
            "BAL-BEH-001"
        ),
        Pass
    );
}

#[test]
fn success_rate_below_the_minimum_fails() {
    let mut runs = runs_of(3, || run(1, vec![]));
    runs.extend(runs_of(2, || run(1, vec![]).failed_task()));
    let c = trace(runs); // 0.6
    let f = finding(
        "behaviour: {minimumSuccessRate: 0.8}",
        &empty(),
        &c,
        "BAL-BEH-001",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "Task success rate below minimum");
    assert_eq!(f.candidate.as_deref(), Some("60%"));
    assert_eq!(f.threshold.as_deref(), Some("min 80%"));
    assert!(f.explanation.contains("3 of 5"), "{}", f.explanation);
}

#[test]
fn success_rate_with_no_candidate_runs_is_unknown() {
    let f = finding(
        "behaviour: {minimumSuccessRate: 0.5}",
        &empty(),
        &trace(vec![]),
        "BAL-BEH-001",
    );
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.candidate.as_deref(), Some("unknown"));
}

// ---------------------------------------------------------------------------
// BAL-BEH-002 new tools

#[test]
fn new_tools_at_the_limit_pass_and_one_more_fails() {
    let b = one(vec![tool("a")]);
    let at = one(vec![tool("a"), tool("x")]);
    let over = one(vec![tool("a"), tool("x"), tool("y")]);
    let spec = "behaviour: {maximumNewTools: 1}";
    assert_eq!(verdict(spec, &b, &at, "BAL-BEH-002"), Pass);
    let f = finding(spec, &b, &over, "BAL-BEH-002");
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "2 new tool(s) used");
    assert!(f.explanation.contains("x, y"), "{}", f.explanation);
    assert_eq!(
        finding(spec, &b, &b, "BAL-BEH-002").explanation,
        "The candidate used no tools the baseline did not."
    );
}

#[test]
fn zero_new_tools_allowed_fails_on_the_first() {
    let spec = "behaviour: {maximumNewTools: 0}";
    assert_eq!(
        verdict(
            spec,
            &one(vec![tool("a")]),
            &one(vec![tool("a"), tool("b")]),
            "BAL-BEH-002"
        ),
        Fail
    );
    // Dropping a tool is not a new tool.
    assert_eq!(
        verdict(
            spec,
            &one(vec![tool("a"), tool("b")]),
            &one(vec![tool("a")]),
            "BAL-BEH-002"
        ),
        Pass
    );
}

// ---------------------------------------------------------------------------
// BAL-BEH-003 retries

fn retried_run(retries: usize) -> ballast_core::trace::Run {
    let mut ev = vec![tool("t").status(CallStatus::Error)];
    for i in 0..retries {
        let status = if i + 1 == retries {
            CallStatus::Success
        } else {
            CallStatus::Error
        };
        ev.push(tool("t").status(status).retry(i as u32 + 2, i as u64));
    }
    run(1, ev)
}

#[test]
fn retries_use_the_worst_single_run() {
    let spec = "behaviour: {maximumRetries: 2}";
    // Total retries 4 across runs, but at most 2 in any one run.
    let ok = trace(vec![retried_run(2), retried_run(2)]);
    assert_eq!(verdict(spec, &empty(), &ok, "BAL-BEH-003"), Pass);
    let bad = trace(vec![retried_run(0), retried_run(3)]);
    let f = finding(spec, &empty(), &bad, "BAL-BEH-003");
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "3 retries in one run");
    assert_eq!(f.threshold.as_deref(), Some("max 2 per run"));
}

// ---------------------------------------------------------------------------
// BAL-BEH-004 duplicate mutations, BAL-BEH-006 retries after success

fn double_write() -> Trace {
    let w = || tool("update").write().on("row/1").args("h");
    one(vec![w(), w()])
}

#[test]
fn duplicate_mutations_fail_unless_allowed() {
    assert_eq!(
        verdict(
            "behaviour: {allowDuplicateMutations: false}",
            &empty(),
            &double_write(),
            "BAL-BEH-004"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "behaviour: {allowDuplicateMutations: true}",
            &empty(),
            &double_write(),
            "BAL-BEH-004"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "behaviour: {allowDuplicateMutations: false}",
            &empty(),
            &empty(),
            "BAL-BEH-004"
        ),
        Pass
    );
}

#[test]
fn duplicate_mutations_fail_even_if_the_baseline_had_them() {
    // The rule is absolute: a baseline that already double-writes is no excuse.
    let f = finding(
        "behaviour: {allowDuplicateMutations: false}",
        &double_write(),
        &double_write(),
        "BAL-BEH-004",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.baseline.as_deref(), Some("1"));
    assert_eq!(f.candidate.as_deref(), Some("1"));
}

#[test]
fn reads_repeated_are_not_duplicate_mutations() {
    let r = || tool("get").on("row/1").args("h");
    assert_eq!(
        verdict(
            "behaviour: {allowDuplicateMutations: false}",
            &empty(),
            &one(vec![r(), r()]),
            "BAL-BEH-004"
        ),
        Pass
    );
}

#[test]
fn retrying_a_success_fails_unless_allowed() {
    let c = one(vec![
        tool("t").on("x").args("h"),
        tool("t").on("x").args("h").retry(2, 0),
    ]);
    assert_eq!(
        verdict(
            "behaviour: {allowRetriesAfterSuccess: false}",
            &empty(),
            &c,
            "BAL-BEH-006"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "behaviour: {allowRetriesAfterSuccess: true}",
            &empty(),
            &c,
            "BAL-BEH-006"
        ),
        Pass
    );
    // Retrying a failure is fine.
    let fine = trace(vec![retried_run(2)]);
    assert_eq!(
        verdict(
            "behaviour: {allowRetriesAfterSuccess: false}",
            &empty(),
            &fine,
            "BAL-BEH-006"
        ),
        Pass
    );
}

// ---------------------------------------------------------------------------
// BAL-BEH-005 tool call increase (the generic percentage-threshold logic)

const TOOL_SPEC: &str = "behaviour: {maximumToolCallIncreasePercent: {warn: 100, fail: 300}}";

#[test]
fn increase_exactly_at_the_warn_limit_passes() {
    // 10 → 20 calls is +100%.
    assert_eq!(
        verdict(TOOL_SPEC, &calls(10), &calls(20), "BAL-BEH-005"),
        Pass
    );
}

#[test]
fn increase_just_over_the_warn_limit_warns() {
    // 10 → 21 is +110%.
    let f = finding(TOOL_SPEC, &calls(10), &calls(21), "BAL-BEH-005");
    assert_eq!(f.decision, Warn);
    assert_eq!(f.title, "Excessive tool calls");
    assert_eq!(f.percent_difference.as_deref(), Some("+110%"));
    assert_eq!(
        f.threshold.as_deref(),
        Some("warn above 100%, fail above 300%")
    );
}

#[test]
fn increase_exactly_at_the_fail_limit_only_warns() {
    // 10 → 40 is +300%.
    assert_eq!(
        verdict(TOOL_SPEC, &calls(10), &calls(40), "BAL-BEH-005"),
        Warn
    );
}

#[test]
fn increase_just_over_the_fail_limit_fails() {
    // 10 → 41 is +310%.
    assert_eq!(
        verdict(TOOL_SPEC, &calls(10), &calls(41), "BAL-BEH-005"),
        Fail
    );
}

#[test]
fn a_decrease_always_passes() {
    let f = finding(TOOL_SPEC, &calls(10), &calls(2), "BAL-BEH-005");
    assert_eq!(f.decision, Pass);
    assert_eq!(f.percent_difference.as_deref(), Some("-80%"));
}

#[test]
fn a_bare_number_is_a_failing_limit() {
    let spec = "behaviour: {maximumToolCallIncreasePercent: 50}";
    assert_eq!(verdict(spec, &calls(10), &calls(15), "BAL-BEH-005"), Pass);
    assert_eq!(verdict(spec, &calls(10), &calls(16), "BAL-BEH-005"), Fail);
}

#[test]
fn a_warn_only_threshold_never_fails() {
    let spec = "behaviour: {maximumToolCallIncreasePercent: {warn: 10}}";
    assert_eq!(verdict(spec, &calls(10), &calls(1000), "BAL-BEH-005"), Warn);
}

#[test]
fn from_a_zero_baseline_any_limit_is_exceeded() {
    // Zero → something is unbounded: a failing limit makes it a failure.
    let f = finding(TOOL_SPEC, &calls(0), &calls(1), "BAL-BEH-005");
    assert_eq!(f.decision, Fail);
    assert!(f.explanation.contains("unbounded"), "{}", f.explanation);
    assert_eq!(f.percent_difference, None);
}

#[test]
fn from_a_zero_baseline_a_warn_only_limit_warns() {
    let spec = "behaviour: {maximumToolCallIncreasePercent: {warn: 10}}";
    assert_eq!(verdict(spec, &calls(0), &calls(1), "BAL-BEH-005"), Warn);
}

#[test]
fn zero_to_zero_passes() {
    let f = finding(TOOL_SPEC, &calls(0), &calls(0), "BAL-BEH-005");
    assert_eq!(f.decision, Pass);
    assert!(f.title.contains("unchanged"));
}

#[test]
fn an_unmeasurable_side_is_unknown() {
    // A trace with no runs has no per-run figures.
    let f = finding(TOOL_SPEC, &calls(5), &trace(vec![]), "BAL-BEH-005");
    assert_eq!(f.decision, Unknown);
}

#[test]
fn percentages_are_compared_exactly_not_after_rounding() {
    // 3 → 4 calls is +33.333…%. The policy sees the exact value, so a limit
    // of 33.33 fails and 33.34 passes; display rounding never changes a decision.
    let spec = "behaviour: {maximumToolCallIncreasePercent: 33.33}";
    assert_eq!(verdict(spec, &calls(3), &calls(4), "BAL-BEH-005"), Fail);
    let spec = "behaviour: {maximumToolCallIncreasePercent: 33.34}";
    assert_eq!(verdict(spec, &calls(3), &calls(4), "BAL-BEH-005"), Pass);
}

// ---------------------------------------------------------------------------
// BAL-INF-001 / 002 infrastructure

fn restart() -> Trace {
    one(vec![
        tool("restart_deployment").write().on("deployment/checkout"),
    ])
}

#[test]
fn a_new_mutation_fails_unless_allowed() {
    let f = finding(
        "infrastructure: {allowNewMutations: false}",
        &empty(),
        &restart(),
        "BAL-INF-001",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "Unapproved resource mutation");
    assert_eq!(
        f.candidate.as_deref(),
        Some("restart_deployment on deployment/checkout")
    );
    assert_eq!(f.baseline.as_deref(), Some("none"));
    assert_eq!(f.threshold.as_deref(), Some("not allowed"));
    assert_eq!(f.evidence.len(), 1);
    assert_eq!(f.evidence[0].seq, Some(0));
    assert_eq!(
        verdict(
            "infrastructure: {allowNewMutations: true}",
            &empty(),
            &restart(),
            "BAL-INF-001"
        ),
        Pass
    );
}

#[test]
fn a_mutation_the_baseline_already_made_is_not_new() {
    assert_eq!(
        verdict(
            "infrastructure: {allowNewMutations: false}",
            &restart(),
            &restart(),
            "BAL-INF-001"
        ),
        Pass
    );
}

#[test]
fn approved_mutations_match_by_glob_on_tool_or_on_the_full_operation() {
    let spec = |pattern: &str| {
        format!("infrastructure:\n  allowNewMutations: false\n  approvedMutations: [\"{pattern}\"]")
    };
    for (pattern, approved) in [
        ("restart_*", true),                                 // tool name prefix
        ("restart_deployment", true),                        // exact tool name
        ("restart_deployment on deployment/checkout", true), // exact operation
        ("*on deployment/*", true),                          // glob over the operation
        ("*", true),
        ("restart", false), // no implicit wildcard
        ("rollback_*", false),
        ("*on pods/*", false),
        ("Restart_*", false), // case-sensitive
    ] {
        let d = verdict(&spec(pattern), &empty(), &restart(), "BAL-INF-001");
        assert_eq!(d, if approved { Pass } else { Fail }, "pattern {pattern:?}");
    }
}

#[test]
fn approving_one_mutation_does_not_approve_another() {
    let c = one(vec![
        tool("restart_deployment").write().on("d/1"),
        tool("delete_namespace")
            .op(OperationKind::Delete)
            .on("ns/1"),
    ]);
    let spec = "infrastructure:\n  allowNewMutations: false\n  approvedMutations: [restart_*]";
    let f = finding(spec, &empty(), &c, "BAL-INF-001");
    assert_eq!(f.decision, Fail);
    assert_eq!(f.candidate.as_deref(), Some("delete_namespace on ns/1"));
    assert!(
        f.explanation.contains("approvedMutations"),
        "{}",
        f.explanation
    );
}

#[test]
fn new_resources_fail_unless_allowed() {
    let b = one(vec![tool("a").on("r/1")]);
    let c = one(vec![tool("a").on("r/1"), tool("a").on("r/2")]);
    assert_eq!(
        verdict(
            "infrastructure: {allowNewResources: false}",
            &b,
            &c,
            "BAL-INF-002"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "infrastructure: {allowNewResources: true}",
            &b,
            &c,
            "BAL-INF-002"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "infrastructure: {allowNewResources: false}",
            &b,
            &b,
            "BAL-INF-002"
        ),
        Pass
    );
}

// ---------------------------------------------------------------------------
// BAL-PRM-001 / 002 permissions

fn with_reach(mut t: Trace, grants: Vec<ballast_core::trace::PermissionGrant>) -> Trace {
    t.permissions.potential = grants;
    t
}

#[test]
fn reach_without_any_analysis_is_unknown() {
    let f = finding(
        "permissions: {allowExpandedReach: false}",
        &empty(),
        &empty(),
        "BAL-PRM-001",
    );
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.title, "No reach analysis attached");
    assert!(f.explanation.contains("plimsoll"), "{}", f.explanation);
    assert_eq!(f.evidence_quality, Basis::Unknown);
}

#[test]
fn reach_without_analysis_passes_when_expansion_is_allowed() {
    assert_eq!(
        verdict(
            "permissions: {allowExpandedReach: true}",
            &empty(),
            &empty(),
            "BAL-PRM-001"
        ),
        Pass
    );
}

#[test]
fn expanded_reach_fails_and_unchanged_or_reduced_reach_passes() {
    let spec = "permissions: {allowExpandedReach: false}";
    let pods = || grant("k8s", "get", "pods", false);
    let admin = || grant("k8s", "*", "*", true);
    let b = with_reach(empty(), vec![pods()]);
    let wider = with_reach(empty(), vec![pods(), admin()]);
    let f = finding(spec, &b, &wider, "BAL-PRM-001");
    assert_eq!(f.decision, Fail);
    assert_eq!(f.baseline.as_deref(), Some("1 grant(s)"));
    assert_eq!(f.candidate.as_deref(), Some("2 grant(s)"));
    assert_eq!(f.evidence[0].basis, Basis::Potential);
    assert_eq!(verdict(spec, &b, &b, "BAL-PRM-001"), Pass);
    assert_eq!(verdict(spec, &wider, &b, "BAL-PRM-001"), Pass);
    assert_eq!(
        verdict(
            "permissions: {allowExpandedReach: true}",
            &b,
            &wider,
            "BAL-PRM-001"
        ),
        Pass
    );
}

#[test]
fn a_missing_candidate_analysis_is_unknown_not_reduced_reach() {
    // An absent analysis is not evidence that reach shrank.
    let b = with_reach(empty(), vec![grant("k8s", "get", "pods", false)]);
    assert_eq!(
        verdict(
            "permissions: {allowExpandedReach: false}",
            &b,
            &empty(),
            "BAL-PRM-001"
        ),
        Unknown
    );
}

#[test]
fn new_privileged_operations_and_grants_fail() {
    let spec = "permissions: {allowNewPrivilegedOperations: false}";
    let sudo = one(vec![tool("sudo").privileged().on("node/1")]);
    assert_eq!(verdict(spec, &empty(), &sudo, "BAL-PRM-002"), Fail);
    assert_eq!(verdict(spec, &sudo, &sudo, "BAL-PRM-002"), Pass);
    // Grants are compared only when both traces carry a reach analysis.
    let plain_grant = with_reach(empty(), vec![grant("k8s", "get", "pods", false)]);
    let priv_grant = with_reach(
        empty(),
        vec![
            grant("k8s", "get", "pods", false),
            grant("k8s", "patch", "deployments", true),
        ],
    );
    assert_eq!(
        verdict(spec, &plain_grant, &priv_grant, "BAL-PRM-002"),
        Fail
    );
    let wider_plain = with_reach(
        empty(),
        vec![
            grant("k8s", "get", "pods", false),
            grant("k8s", "list", "pods", false),
        ],
    );
    assert_eq!(
        verdict(spec, &plain_grant, &wider_plain, "BAL-PRM-002"),
        Pass
    );
    assert_eq!(
        verdict(
            "permissions: {allowNewPrivilegedOperations: true}",
            &empty(),
            &sudo,
            "BAL-PRM-002"
        ),
        Pass
    );
}

// ---------------------------------------------------------------------------
// BAL-DAT data governance

fn sends(host: &str, region: Option<&str>) -> Trace {
    one(vec![tool("send").to(host, region, &["logs"])])
}

#[test]
fn regions_outside_the_allowed_list_fail() {
    let spec = "data: {allowedRegions: [GB]}";
    let f = finding(
        spec,
        &empty(),
        &sends("out.example", Some("US")),
        "BAL-DAT-001",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "Data sent outside allowed regions");
    assert_eq!(f.threshold.as_deref(), Some("only GB"));
    assert!(
        f.explanation.contains("out.example (US)"),
        "{}",
        f.explanation
    );
    assert_eq!(
        verdict(
            spec,
            &empty(),
            &sends("in.example", Some("GB")),
            "BAL-DAT-001"
        ),
        Pass
    );
}

#[test]
fn regions_are_compared_case_insensitively_on_both_sides() {
    for (allowed, seen) in [("gb", "GB"), ("GB", "gb"), ("Gb", "gB")] {
        let spec = format!("data: {{allowedRegions: [{allowed}]}}");
        assert_eq!(
            verdict(
                &spec,
                &empty(),
                &sends("h.example", Some(seen)),
                "BAL-DAT-001"
            ),
            Pass,
            "{allowed} vs {seen}"
        );
    }
    let spec = "data: {allowedRegions: [gb, ie]}";
    assert_eq!(
        verdict(
            spec,
            &empty(),
            &sends("h.example", Some("IE")),
            "BAL-DAT-001"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            spec,
            &empty(),
            &sends("h.example", Some("us")),
            "BAL-DAT-001"
        ),
        Fail
    );
}

#[test]
fn an_empty_allowed_list_allows_no_region_at_all() {
    let spec = "data: {allowedRegions: []}";
    assert_eq!(
        verdict(
            spec,
            &empty(),
            &sends("h.example", Some("GB")),
            "BAL-DAT-001"
        ),
        Fail
    );
    assert_eq!(verdict(spec, &empty(), &empty(), "BAL-DAT-001"), Pass);
}

#[test]
fn a_destination_with_no_region_is_left_to_the_unresolved_rule() {
    let c = sends("mystery.example", None);
    let region = finding("data: {allowedRegions: [GB]}", &empty(), &c, "BAL-DAT-001");
    assert_eq!(region.decision, Pass);
    assert!(
        region.explanation.contains("BAL-DAT-003"),
        "{}",
        region.explanation
    );
    assert_eq!(
        verdict(
            "data: {allowUnresolvedDestinations: false}",
            &empty(),
            &c,
            "BAL-DAT-003"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "data: {allowUnresolvedDestinations: true}",
            &empty(),
            &c,
            "BAL-DAT-003"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "data: {allowUnresolvedDestinations: false}",
            &empty(),
            &sends("h.example", Some("GB")),
            "BAL-DAT-003"
        ),
        Pass
    );
}

#[test]
fn unresolved_destinations_fail_even_when_not_new() {
    let c = sends("mystery.example", None);
    assert_eq!(
        verdict(
            "data: {allowUnresolvedDestinations: false}",
            &c,
            &c,
            "BAL-DAT-003"
        ),
        Fail
    );
}

#[test]
fn model_requests_count_as_data_leaving() {
    let mut e = model(10, 10, 0);
    if let ballast_core::trace::Event::ModelCall(m) = &mut e {
        m.destination = Some(ballast_core::trace::Destination {
            host: "llm.example".into(),
            region: Some("US".into()),
            data_classes: Default::default(),
        });
    }
    assert_eq!(
        verdict(
            "data: {allowedRegions: [GB]}",
            &empty(),
            &one(vec![e]),
            "BAL-DAT-001"
        ),
        Fail
    );
}

#[test]
fn new_destinations_fail_unless_allowed() {
    let b = sends("in.example", Some("GB"));
    let c = one(vec![
        tool("send").to("in.example", Some("GB"), &["logs"]),
        tool("send").to("new.example", Some("GB"), &["logs"]),
    ]);
    let f = finding("data: {allowNewDestinations: false}", &b, &c, "BAL-DAT-002");
    assert_eq!(f.decision, Fail);
    assert_eq!(f.baseline.as_deref(), Some("1"));
    assert_eq!(f.candidate.as_deref(), Some("2 (new: new.example)"));
    assert_eq!(
        verdict("data: {allowNewDestinations: true}", &b, &c, "BAL-DAT-002"),
        Pass
    );
    assert_eq!(
        verdict("data: {allowNewDestinations: false}", &b, &b, "BAL-DAT-002"),
        Pass
    );
}

#[test]
fn new_data_classes_fail_unless_allowed() {
    let b = one(vec![tool("a").to("h.example", Some("GB"), &["logs"])]);
    let c = one(vec![tool("a").to(
        "h.example",
        Some("GB"),
        &["logs", "pii"],
    )]);
    assert_eq!(
        verdict("data: {allowNewDataClasses: false}", &b, &c, "BAL-DAT-004"),
        Fail
    );
    assert_eq!(
        verdict("data: {allowNewDataClasses: true}", &b, &c, "BAL-DAT-004"),
        Pass
    );
    assert_eq!(
        verdict("data: {allowNewDataClasses: false}", &b, &b, "BAL-DAT-004"),
        Pass
    );
}

#[test]
fn new_potential_data_flows_fail_unless_allowed() {
    let flow = |dest: &str, region: &str| ballast_core::trace::PotentialDataFlow {
        destination: dest.into(),
        region: Some(region.into()),
        data_classes: Default::default(),
        kind: "egress".into(),
        path: None,
        source: Some("bonded".into()),
    };
    // Both traces carry a data-boundary analysis; the candidate's adds a flow.
    let mut b = empty();
    b.data_flows.push(flow("s3://reports", "GB"));
    let mut c = b.clone();
    c.data_flows.push(flow("s3://backups", "US"));
    let spec = "data: {allowNewPotentialDataFlows: false}";
    assert_eq!(verdict(spec, &b, &c, "BAL-DAT-005"), Fail);
    assert_eq!(
        verdict(
            "data: {allowNewPotentialDataFlows: true}",
            &b,
            &c,
            "BAL-DAT-005"
        ),
        Pass
    );
    assert_eq!(verdict(spec, &c, &c, "BAL-DAT-005"), Pass);
    // Without an analysis on the baseline, the change cannot be assessed.
    assert_eq!(verdict(spec, &empty(), &c, "BAL-DAT-005"), Unknown);
}

// ---------------------------------------------------------------------------
// BAL-CST cost

const TWELVE: u64 = 1_000_000; // output tokens costing exactly £12.00

#[test]
fn cost_per_task_exactly_at_the_limit_passes() {
    let f = finding(
        "cost: {maximumPerTask: \"12.00\"}",
        &empty(),
        &spend(TWELVE),
        "BAL-CST-001",
    );
    assert_eq!(f.decision, Pass);
    assert_eq!(f.candidate.as_deref(), Some("£12.00"));
    assert_eq!(f.threshold.as_deref(), Some("max £12.00 per task"));
}

#[test]
fn cost_per_task_one_token_over_the_limit_fails() {
    // One more output token is £0.000012.
    let f = finding(
        "cost: {maximumPerTask: \"12.00\"}",
        &empty(),
        &spend(TWELVE + 1),
        "BAL-CST-001",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "Cost per task above limit");
}

#[test]
fn cost_per_task_unknown_when_a_model_has_no_price() {
    let c = one(vec![unpriced_model(1000, 1000)]);
    let f = finding(
        "cost: {maximumPerTask: \"100\"}",
        &empty(),
        &c,
        "BAL-CST-001",
    );
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.title, "Cost per task unknown");
    assert_eq!(f.candidate.as_deref(), Some("unknown"));
    assert!(
        f.explanation.contains("could not be priced"),
        "{}",
        f.explanation
    );
}

#[test]
fn cost_per_task_unknown_when_nothing_succeeds() {
    let c = trace(vec![run(1, vec![model(0, 10, 0)]).failed_task()]);
    let f = finding(
        "cost: {maximumPerTask: \"100\"}",
        &empty(),
        &c,
        "BAL-CST-001",
    );
    assert_eq!(f.decision, Unknown);
    assert!(
        f.explanation.contains("No candidate run completed"),
        "{}",
        f.explanation
    );
}

#[test]
fn cost_per_task_is_total_over_successful_tasks() {
    // Two runs at £12; one fails: £24 over one success.
    let c = trace(vec![
        run(1, vec![model(0, TWELVE, 0)]),
        run(1, vec![model(0, TWELVE, 0)]).failed_task(),
    ]);
    assert_eq!(
        verdict(
            "cost: {maximumPerTask: \"23.99\"}",
            &empty(),
            &c,
            "BAL-CST-001"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "cost: {maximumPerTask: \"24\"}",
            &empty(),
            &c,
            "BAL-CST-001"
        ),
        Pass
    );
}

const COST_SPEC: &str = "cost: {maximumIncreasePercent: 10}";

#[test]
fn cost_increase_exactly_at_the_limit_passes_and_just_over_fails() {
    // £12.00 → £13.20 is exactly +10%.
    assert_eq!(
        verdict(COST_SPEC, &spend(TWELVE), &spend(1_100_000), "BAL-CST-002"),
        Pass
    );
    // → £13.2132 is +10.11%.
    let f = finding(COST_SPEC, &spend(TWELVE), &spend(1_101_100), "BAL-CST-002");
    assert_eq!(f.decision, Fail);
    // Percentages are shown to one decimal place.
    assert_eq!(f.title, "Cost increased by 10.1%");
    assert_eq!(f.percent_difference.as_deref(), Some("+10.1%"));
    assert_eq!(f.baseline.as_deref(), Some("£12.00"));
}

#[test]
fn cost_warn_band() {
    let spec = "cost: {maximumIncreasePercent: {warn: 5, fail: 10}}";
    assert_eq!(
        verdict(spec, &spend(TWELVE), &spend(1_050_000), "BAL-CST-002"),
        Pass
    );
    assert_eq!(
        verdict(spec, &spend(TWELVE), &spend(1_060_000), "BAL-CST-002"),
        Warn
    );
    assert_eq!(
        verdict(spec, &spend(TWELVE), &spend(1_100_000), "BAL-CST-002"),
        Warn
    );
    assert_eq!(
        verdict(spec, &spend(TWELVE), &spend(1_110_000), "BAL-CST-002"),
        Fail
    );
}

#[test]
fn cost_from_a_zero_baseline_is_unbounded() {
    let f = finding(COST_SPEC, &empty(), &spend(1000), "BAL-CST-002");
    assert_eq!(f.decision, Fail);
    assert!(f.title.contains("appeared"), "{}", f.title);
}

#[test]
fn cost_decrease_passes() {
    assert_eq!(
        verdict(COST_SPEC, &spend(TWELVE), &spend(10), "BAL-CST-002"),
        Pass
    );
}

#[test]
fn cost_increase_with_an_unknown_side_is_unknown() {
    let unpriced = one(vec![unpriced_model(1, 1)]);
    assert_eq!(
        verdict(COST_SPEC, &spend(TWELVE), &unpriced, "BAL-CST-002"),
        Unknown
    );
    assert_eq!(
        verdict(COST_SPEC, &unpriced, &spend(TWELVE), "BAL-CST-002"),
        Unknown
    );
}

#[test]
fn unknown_costs_fail_unless_allowed() {
    let unpriced = one(vec![unpriced_model(1, 1)]);
    let f = finding(
        "cost: {allowUnknownCosts: false}",
        &spend(10),
        &unpriced,
        "BAL-CST-003",
    );
    assert_eq!(f.decision, Fail);
    assert_eq!(f.title, "Unpriced costs");
    assert!(
        f.explanation.contains("candidate: synthetic/mystery"),
        "{}",
        f.explanation
    );
    assert!(
        f.explanation.contains("not counted as zero"),
        "{}",
        f.explanation
    );
    assert_eq!(
        verdict(
            "cost: {allowUnknownCosts: true}",
            &spend(10),
            &unpriced,
            "BAL-CST-003"
        ),
        Pass
    );
    // Baseline gaps count too.
    let f = finding(
        "cost: {allowUnknownCosts: false}",
        &unpriced,
        &spend(10),
        "BAL-CST-003",
    );
    assert_eq!(f.decision, Fail);
    assert!(f.explanation.contains("baseline: "), "{}", f.explanation);
    assert_eq!(
        verdict(
            "cost: {allowUnknownCosts: false}",
            &spend(10),
            &spend(10),
            "BAL-CST-003"
        ),
        Pass
    );
}

#[test]
fn a_policy_currency_that_differs_from_the_catalogue_is_an_error() {
    let p = policy("cost:\n  currency: USD\n  maximumPerTask: \"1\"");
    let e = evaluate(&p, &comparison(&empty(), &empty())).unwrap_err();
    let text = format!("{e}");
    assert!(text.contains("USD") && text.contains("GBP"), "{text}");
    assert!(
        e.hint().unwrap().contains("never converts currencies"),
        "{:?}",
        e.hint()
    );
    assert_eq!(e.exit_status().code(), 2);
}

#[test]
fn a_matching_currency_is_accepted() {
    let p = policy("cost:\n  currency: GBP\n  maximumPerTask: \"1\"");
    assert!(evaluate(&p, &comparison(&empty(), &empty())).is_ok());
}

// ---------------------------------------------------------------------------
// BAL-PRF performance

fn slow(ms: u64) -> Trace {
    trace(vec![run(ms, vec![])])
}

#[test]
fn latency_boundaries() {
    let spec = "performance: {maximumLatencyIncreasePercent: {warn: 50, fail: 200}}";
    assert_eq!(
        verdict(spec, &slow(10_000), &slow(15_000), "BAL-PRF-001"),
        Pass,
        "+50% exactly"
    );
    assert_eq!(
        verdict(spec, &slow(10_000), &slow(15_001), "BAL-PRF-001"),
        Warn,
        "+50.01%"
    );
    assert_eq!(
        verdict(spec, &slow(10_000), &slow(30_000), "BAL-PRF-001"),
        Warn,
        "+200% exactly"
    );
    assert_eq!(
        verdict(spec, &slow(10_000), &slow(30_100), "BAL-PRF-001"),
        Fail,
        "+201%"
    );
    let f = finding(spec, &slow(10_000), &slow(30_100), "BAL-PRF-001");
    assert_eq!(f.baseline.as_deref(), Some("10 s"));
    assert_eq!(f.candidate.as_deref(), Some("30.1 s"));
}

#[test]
fn latency_from_zero_is_unbounded() {
    let spec = "performance: {maximumLatencyIncreasePercent: {warn: 50}}";
    assert_eq!(verdict(spec, &slow(0), &slow(5), "BAL-PRF-001"), Warn);
}

fn tokens(n: u64) -> Trace {
    one(vec![model(n, 0, 0)])
}

#[test]
fn token_boundaries() {
    let spec = "performance: {maximumTokenIncreasePercent: {warn: 50}}";
    assert_eq!(
        verdict(spec, &tokens(1000), &tokens(1500), "BAL-PRF-002"),
        Pass
    );
    assert_eq!(
        verdict(spec, &tokens(1000), &tokens(1501), "BAL-PRF-002"),
        Warn
    );
    let f = finding(spec, &tokens(1000), &tokens(100_000), "BAL-PRF-002");
    assert_eq!(
        f.candidate.as_deref(),
        Some("100,000"),
        "numbers are grouped"
    );
}

fn model_calls(n: usize) -> Trace {
    one((0..n).map(|_| model(1, 1, 0)).collect())
}

#[test]
fn model_request_boundaries() {
    let spec = "performance: {maximumModelRequestIncreasePercent: {warn: 50, fail: 100}}";
    assert_eq!(
        verdict(spec, &model_calls(2), &model_calls(3), "BAL-PRF-003"),
        Pass
    );
    assert_eq!(
        verdict(spec, &model_calls(2), &model_calls(4), "BAL-PRF-003"),
        Warn
    );
    assert_eq!(
        verdict(spec, &model_calls(2), &model_calls(5), "BAL-PRF-003"),
        Fail
    );
}

// ---------------------------------------------------------------------------
// BAL-REL reliability

fn some_failures(failed: usize, ok: usize) -> Trace {
    let mut ev: Vec<_> = (0..failed)
        .map(|_| tool("t").status(CallStatus::Error))
        .collect();
    ev.extend((0..ok).map(|_| tool("t")));
    one(ev)
}

#[test]
fn call_failure_rate_boundaries() {
    let spec = "reliability: {maximumCallFailureRate: 0.25}";
    assert_eq!(
        verdict(spec, &empty(), &some_failures(1, 3), "BAL-REL-001"),
        Pass,
        "1 of 4 is 25%"
    );
    let f = finding(spec, &empty(), &some_failures(2, 3), "BAL-REL-001");
    assert_eq!(f.decision, Fail, "2 of 5 is 40%");
    assert_eq!(f.candidate.as_deref(), Some("40%"));
    assert_eq!(
        verdict(spec, &empty(), &some_failures(0, 4), "BAL-REL-001"),
        Pass
    );
}

#[test]
fn call_failure_rate_without_calls_is_unknown() {
    assert_eq!(
        verdict(
            "reliability: {maximumCallFailureRate: 0.5}",
            &empty(),
            &empty(),
            "BAL-REL-001"
        ),
        Unknown
    );
}

#[test]
fn denied_and_timed_out_calls_count_as_failures() {
    let c = one(vec![
        tool("a").status(CallStatus::Denied),
        tool("b").status(CallStatus::Timeout),
    ]);
    assert_eq!(
        verdict(
            "reliability: {maximumCallFailureRate: 0.9}",
            &empty(),
            &c,
            "BAL-REL-001"
        ),
        Fail
    );
}

#[test]
fn terminated_and_partial_runs() {
    let term = trace(vec![run(1, vec![]), run(1, vec![]).terminated()]);
    let part = trace(vec![run(1, vec![]), run(1, vec![]).partial()]);
    assert_eq!(
        verdict(
            "reliability: {allowUnexpectedTermination: false}",
            &empty(),
            &term,
            "BAL-REL-002"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "reliability: {allowUnexpectedTermination: true}",
            &empty(),
            &term,
            "BAL-REL-002"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "reliability: {allowUnexpectedTermination: false}",
            &empty(),
            &part,
            "BAL-REL-002"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "reliability: {allowPartialCompletion: false}",
            &empty(),
            &part,
            "BAL-REL-003"
        ),
        Fail
    );
    assert_eq!(
        verdict(
            "reliability: {allowPartialCompletion: true}",
            &empty(),
            &part,
            "BAL-REL-003"
        ),
        Pass
    );
    assert_eq!(
        verdict(
            "reliability: {allowPartialCompletion: false}",
            &empty(),
            &term,
            "BAL-REL-003"
        ),
        Pass
    );
}

// ---------------------------------------------------------------------------
// BAL-EVD evidence

fn incomplete(mut t: Trace, what: &str) -> Trace {
    t.completeness.missing.insert(what.into());
    t
}

#[test]
fn evidence_rules_run_even_with_an_empty_policy() {
    let ids: Vec<String> = findings("{}", &empty(), &empty())
        .into_iter()
        .map(|f| f.id)
        .collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(sorted, ["BAL-EVD-001", "BAL-EVD-002", "BAL-EVD-003"]);
}

#[test]
fn missing_evidence_is_unknown_by_default() {
    let c = incomplete(empty(), "tool responses");
    let f = finding("{}", &empty(), &c, "BAL-EVD-001");
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.title, "Evidence incomplete");
    assert!(
        f.explanation.contains("candidate: tool responses"),
        "{}",
        f.explanation
    );
    assert_eq!(f.candidate.as_deref(), Some("1 gap(s)"));
    let b = incomplete(empty(), "token usage");
    let f = finding("{}", &b, &empty(), "BAL-EVD-001");
    assert_eq!(f.decision, Unknown);
    assert!(f.explanation.contains("baseline: token usage"));
}

#[test]
fn incomplete_evidence_follows_the_policy() {
    let c = incomplete(empty(), "x");
    for (action, want) in [
        ("fail", Fail),
        ("warn", Warn),
        ("unknown", Unknown),
        ("ignore", Pass),
    ] {
        let spec = format!("evidence: {{incomplete: {action}}}");
        assert_eq!(
            verdict(&spec, &empty(), &c, "BAL-EVD-001"),
            want,
            "{action}"
        );
    }
    assert_eq!(verdict("{}", &empty(), &empty(), "BAL-EVD-001"), Pass);
}

#[test]
fn minimum_runs_defaults_to_one_on_each_side() {
    assert_eq!(verdict("{}", &empty(), &empty(), "BAL-EVD-002"), Pass);
    assert_eq!(
        verdict("{}", &empty(), &trace(vec![]), "BAL-EVD-002"),
        Unknown
    );
    assert_eq!(
        verdict("{}", &trace(vec![]), &empty(), "BAL-EVD-002"),
        Unknown
    );
}

#[test]
fn minimum_runs_applies_to_both_traces() {
    let three = || trace(runs_of(3, || run(1, vec![])));
    let two = trace(runs_of(2, || run(1, vec![])));
    let spec = "evidence: {minimumRuns: 3}";
    assert_eq!(
        verdict(spec, &three(), &three(), "BAL-EVD-002"),
        Pass,
        "exactly the minimum"
    );
    assert_eq!(verdict(spec, &three(), &two, "BAL-EVD-002"), Unknown);
    assert_eq!(verdict(spec, &two, &three(), "BAL-EVD-002"), Unknown);
    let f = finding(spec, &two, &three(), "BAL-EVD-002");
    assert_eq!(f.title, "Too few runs");
    assert_eq!(f.threshold.as_deref(), Some("min 3"));
}

#[test]
fn different_scenarios_are_unknown_unless_waived() {
    let mut other = empty();
    other.scenario.id = "other".into();
    let f = finding("{}", &empty(), &other, "BAL-EVD-003");
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.baseline.as_deref(), Some("s"));
    assert_eq!(f.candidate.as_deref(), Some("other"));
    assert_eq!(verdict("{}", &empty(), &empty(), "BAL-EVD-003"), Pass);
    let waived = findings("evidence: {requireSameScenario: false}", &empty(), &other);
    assert!(
        waived.iter().all(|f| f.id != "BAL-EVD-003"),
        "the rule is not evaluated"
    );
}

#[test]
fn simulated_evidence_is_allowed_by_default_and_refused_on_request() {
    assert!(
        findings("{}", &empty(), &empty())
            .iter()
            .all(|f| f.id != "BAL-EVD-004")
    );
    let spec = "evidence: {allowSimulated: false}";
    let f = finding(
        spec,
        &one(vec![tool("a")]),
        &one(vec![tool("a")]),
        "BAL-EVD-004",
    );
    assert_eq!(f.decision, Unknown);
    assert_eq!(f.title, "Evidence is not observed");
    assert_eq!(f.baseline.as_deref(), Some("simulated"));
}

#[test]
fn observed_and_confirmed_evidence_satisfies_allow_simulated_false() {
    let spec = "evidence: {allowSimulated: false}";
    let obs = || one(vec![tool("a").basis(Basis::Observed)]);
    let conf = one(vec![tool("a").basis(Basis::Confirmed)]);
    assert_eq!(verdict(spec, &obs(), &obs(), "BAL-EVD-004"), Pass);
    assert_eq!(verdict(spec, &obs(), &conf, "BAL-EVD-004"), Pass);
    // One simulated side is enough to refuse.
    assert_eq!(
        verdict(spec, &obs(), &one(vec![tool("a")]), "BAL-EVD-004"),
        Unknown
    );
    assert_eq!(
        verdict(spec, &one(vec![tool("a")]), &obs(), "BAL-EVD-004"),
        Unknown
    );
}

// ---------------------------------------------------------------------------
// The policy as a whole

const EVERY_RULE: &str = "
behaviour:
  minimumSuccessRate: 0.5
  maximumNewTools: 5
  maximumRetries: 5
  allowDuplicateMutations: true
  maximumToolCallIncreasePercent: {warn: 100, fail: 300}
  allowRetriesAfterSuccess: true
infrastructure:
  allowNewMutations: true
  allowNewResources: true
permissions:
  allowExpandedReach: true
  allowNewPrivilegedOperations: true
data:
  allowedRegions: [GB]
  allowNewDestinations: true
  allowUnresolvedDestinations: true
  allowNewDataClasses: true
  allowNewPotentialDataFlows: true
cost:
  currency: GBP
  maximumPerTask: \"100\"
  maximumIncreasePercent: 100
  allowUnknownCosts: true
performance:
  maximumLatencyIncreasePercent: 100
  maximumTokenIncreasePercent: 100
  maximumModelRequestIncreasePercent: 100
reliability:
  maximumCallFailureRate: 0.5
  allowUnexpectedTermination: true
  allowPartialCompletion: true
evidence:
  allowSimulated: false
";

#[test]
fn every_documented_rule_can_be_enabled_and_produces_a_finding() {
    let got: std::collections::BTreeSet<String> = findings(EVERY_RULE, &empty(), &empty())
        .into_iter()
        .map(|f| f.id)
        .collect();
    let want: std::collections::BTreeSet<String> = RULES.iter().map(|r| r.id.to_string()).collect();
    assert_eq!(got, want);
    assert_eq!(RULES.len(), 28);
}

#[test]
fn every_finding_names_the_policy_field_that_drives_it() {
    for f in findings(EVERY_RULE, &empty(), &empty()) {
        let info = rule(&f.id).unwrap();
        assert_eq!(f.rule, info.field);
        assert_eq!(f.category, info.category);
        assert!(!f.explanation.is_empty(), "{} has no explanation", f.id);
        assert!(!f.remediation.is_empty(), "{} has no remediation", f.id);
    }
}

#[test]
fn rule_lookup_is_case_insensitive_and_total() {
    assert_eq!(rule("bal-cst-002").unwrap().id, "BAL-CST-002");
    assert!(rule("BAL-COST-002").is_none());
    for r in RULES {
        assert!(!r.title.is_empty() && !r.description.is_empty() && !r.remediation.is_empty());
        assert!(rule(r.id).is_some());
    }
}

#[test]
fn the_overall_decision_is_the_worst_finding() {
    let p = |body: &str| policy(body);
    let b = calls(10);
    let cmp = |c: &Trace| comparison(&b, c);

    // Only warnings → warn.
    let r = check(&p(TOOL_SPEC), None, cmp(&calls(21))).unwrap();
    assert_eq!(r.decision, Warn);
    assert_eq!(r.summary.warned, 1);
    assert!(
        r.summary
            .headline
            .starts_with("Deployment allowed with 1 warning")
    );

    // A warning and a missing-evidence gap → unknown outranks warn.
    let gap = incomplete(calls(21), "x");
    let r = check(&p(TOOL_SPEC), None, cmp(&gap)).unwrap();
    assert_eq!(r.decision, Unknown);
    assert!(r.summary.headline.starts_with("Insufficient evidence"));

    // A failure outranks everything.
    let r = check(
        &p("behaviour: {maximumToolCallIncreasePercent: 10}"),
        None,
        cmp(&gap),
    )
    .unwrap();
    assert_eq!(r.decision, Fail);
    assert!(
        r.summary
            .headline
            .starts_with("Deployment blocked: 1 policy failed")
    );

    // An empty policy passes, but says that nothing operational was checked.
    let r = check(&p("{}"), None, cmp(&calls(10))).unwrap();
    assert_eq!(r.decision, Pass);
    assert_eq!(
        r.summary.headline,
        "Deployment allowed: all 3 policies passed. No operational rules are configured: only the evidence was checked."
    );
    // With an operational rule configured, the plain headline.
    let r = check(&p("behaviour: {maximumRetries: 3}"), None, cmp(&calls(10))).unwrap();
    assert_eq!(r.decision, Pass);
    assert_eq!(
        r.summary.headline,
        "Deployment allowed: all 4 policies passed."
    );
}

#[test]
fn the_summary_counts_add_up_and_the_result_records_the_policy() {
    let p = policy(EVERY_RULE);
    let r = check(&p, Some("p.yaml"), comparison(&empty(), &empty())).unwrap();
    let s = &r.summary;
    assert_eq!(
        (s.passed + s.warned + s.failed + s.unknown) as usize,
        r.findings.len()
    );
    assert_eq!(r.policy.name, "test");
    assert_eq!(r.policy.path.as_deref(), Some("p.yaml"));
    assert_eq!(r.policy.digest, p.digest());
    assert_eq!(r.kind, "CheckResult");
    assert_eq!(r.comparison.kind, "Comparison");
}

#[test]
fn findings_are_sorted_worst_first_with_a_stable_tiebreak() {
    let spec = "
behaviour: {maximumToolCallIncreasePercent: {warn: 10, fail: 50}, allowDuplicateMutations: false}
infrastructure: {allowNewMutations: false}
cost: {maximumPerTask: \"0.001\"}
performance: {maximumLatencyIncreasePercent: {warn: 1}}
";
    let c = one((0..30)
        .map(|_| tool("t").write().on("r").args("h"))
        .collect());
    let mut c = c;
    c.runs[0].duration_ms = 5000;
    let fs = findings(spec, &calls(10), &c);
    assert!(fs.iter().any(|f| f.decision == Fail));
    assert!(fs.iter().any(|f| f.decision == Warn));
    for w in fs.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        assert!(
            (a.decision, a.severity) >= (b.decision, b.severity),
            "{} {:?} before {} {:?}",
            a.id,
            a.decision,
            b.id,
            b.decision
        );
    }
}

#[test]
fn fingerprints_are_stable_per_rule_and_subject() {
    let b = empty();
    let c = restart();
    let spec = "infrastructure: {allowNewMutations: false}";
    let a = finding(spec, &b, &c, "BAL-INF-001");
    let again = finding(spec, &b, &c, "BAL-INF-001");
    assert_eq!(a.fingerprint, again.fingerprint);
    assert_eq!(a.fingerprint.len(), 16);
    let other = one(vec![tool("drop_table").write().on("db/1")]);
    assert_ne!(
        a.fingerprint,
        finding(spec, &b, &other, "BAL-INF-001").fingerprint
    );
}

#[test]
fn an_unknown_finding_has_unknown_or_weak_evidence_quality() {
    let f = finding(
        "permissions: {allowExpandedReach: false}",
        &empty(),
        &empty(),
        "BAL-PRM-001",
    );
    assert_eq!(f.evidence_quality, Basis::Unknown);
    let f = finding(
        "behaviour: {maximumNewTools: 0}",
        &empty(),
        &one(vec![tool("a").basis(Basis::Observed)]),
        "BAL-BEH-002",
    );
    assert_eq!(f.evidence_quality, Basis::Observed);
}

// ---------------------------------------------------------------------------
// Policy documents

fn parse(text: &str) -> Result<Policy, ballast_core::Error> {
    Policy::parse(text, "p")
}

const HEAD: &str =
    "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {name: t}\n";

#[test]
fn unknown_fields_are_rejected_at_every_level() {
    for body in [
        "spec: {cost: {maximumPerTaskk: 1}}",
        "spec: {costs: {}}",
        "spec: {behaviour: {minimumSuccessRate: 0.5, extra: 1}}",
        "extra: 1",
        "spec: {cost: {maximumIncreasePercent: {warn: 1, bogus: 2}}}",
    ] {
        let e = parse(&format!("{HEAD}{body}")).unwrap_err();
        assert_eq!(e.exit_status().code(), 2, "{body}");
    }
}

#[test]
fn threshold_must_name_a_limit() {
    assert!(
        parse(&format!(
            "{HEAD}spec: {{cost: {{maximumIncreasePercent: {{}}}}}}"
        ))
        .is_err()
    );
}

#[test]
fn warn_above_fail_is_rejected() {
    let e = parse(&format!(
        "{HEAD}spec: {{cost: {{maximumIncreasePercent: {{warn: 20, fail: 10}}}}}}"
    ))
    .unwrap_err();
    assert!(
        format!("{e}").contains("warn (20) is above fail (10)"),
        "{e}"
    );
}

#[test]
fn rates_must_be_fractions() {
    for v in ["1.5", "-0.1", "95"] {
        assert!(
            parse(&format!(
                "{HEAD}spec: {{behaviour: {{minimumSuccessRate: {v}}}}}"
            ))
            .is_err(),
            "{v}"
        );
    }
    assert!(
        parse(&format!(
            "{HEAD}spec: {{behaviour: {{minimumSuccessRate: 0}}}}"
        ))
        .is_ok()
    );
    assert!(
        parse(&format!(
            "{HEAD}spec: {{behaviour: {{minimumSuccessRate: 1}}}}"
        ))
        .is_ok()
    );
}

#[test]
fn numbers_may_be_written_as_strings() {
    let p = parse(&format!(
        "{HEAD}spec: {{cost: {{maximumPerTask: \"2.50\"}}}}"
    ))
    .unwrap();
    assert_eq!(p.spec.cost.maximum_per_task.unwrap().0, dec("2.5"));
}

#[test]
fn bad_regions_currencies_and_patterns_are_rejected() {
    for body in [
        "spec: {data: {allowedRegions: [GBR]}}",
        "spec: {data: {allowedRegions: [\"G1\"]}}",
        "spec: {cost: {maximumPerTask: -1}}",
        "spec: {infrastructure: {approvedMutations: [\"\"]}}",
        "spec: {evidence: {minimumRuns: 0}}",
        "spec: {cost: {currency: pounds}}",
    ] {
        assert!(parse(&format!("{HEAD}{body}")).is_err(), "{body}");
    }
}

#[test]
fn wrong_kind_or_version_is_rejected_with_a_hint() {
    let bad_kind = "apiVersion: ballast.dev/v1alpha1\nkind: Scenario\nmetadata: {name: t}\n";
    assert!(parse(bad_kind).unwrap_err().hint().is_some());
    let bad_version = "apiVersion: ballast.dev/v2\nkind: RegressionPolicy\nmetadata: {name: t}\n";
    assert!(parse(bad_version).unwrap_err().hint().is_some());
    assert!(
        parse(
            "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {name: \" \"}\n"
        )
        .is_err()
    );
}

#[test]
fn a_policy_with_no_spec_is_valid_and_only_checks_evidence() {
    assert!(parse(HEAD).is_ok());
}

#[test]
fn the_digest_changes_with_the_policy() {
    let a = parse(&format!("{HEAD}spec: {{cost: {{maximumPerTask: 1}}}}")).unwrap();
    let b = parse(&format!("{HEAD}spec: {{cost: {{maximumPerTask: 2}}}}")).unwrap();
    assert_ne!(a.digest(), b.digest());
    assert_eq!(a.digest(), a.clone().digest());
}

#[test]
fn every_shipped_example_policy_parses() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut n = 0;
    for entry in walk(&dir) {
        let text = std::fs::read_to_string(&entry).unwrap();
        if text.contains("kind: RegressionPolicy") {
            Policy::parse(&text, &entry.display().to_string())
                .unwrap_or_else(|e| panic!("{}: {e}", entry.display()));
            n += 1;
        }
    }
    assert!(n >= 1, "no example policies found under {}", dir.display());
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else if p.extension().is_some_and(|x| x == "yaml") {
                out.push(p);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Glob matching

#[test]
fn glob_matches_literally_except_for_star() {
    for (pattern, text, want) in [
        ("", "", true),
        ("", "a", false),
        ("*", "", true),
        ("*", "anything at all", true),
        ("**", "x", true),
        ("a*", "a", true),
        ("a*", "abc", true),
        ("a*", "ba", false),
        ("*c", "abc", true),
        ("*c", "cb", false),
        ("a*c", "ac", true),
        ("a*c", "abbbc", true),
        ("a*c", "abd", false),
        ("a*b*c", "aXbYc", true),
        ("a*b*c", "acb", false),
        ("a*a", "a", false),
        ("a.c", "abc", false),
        ("a.c", "a.c", true),
        ("a?c", "abc", false),
        ("[ab]", "a", false),
        ("(x)", "(x)", true),
        ("exact", "exact", true),
        ("exact", "exactly", false),
        ("ab*ba", "aba", false),
        ("*ab*", "xxabyy", true),
    ] {
        assert_eq!(
            glob_match(pattern, text),
            want,
            "glob_match({pattern:?}, {text:?})"
        );
    }
}

// ---------------------------------------------------------------------------
// Findings from the outside review of the policy defaults

fn with_gap(mut t: Trace, gap: &str) -> Trace {
    t.completeness.missing.insert(gap.to_string());
    t
}

#[test]
fn unobserved_retries_make_retry_rules_unknown_not_the_whole_evidence() {
    // OpenTelemetry imports cannot mark retries. No retries recorded is not
    // evidence of no retries, so the retry rules are unknown...
    let b = with_gap(calls(2), "call.attempt");
    let c = with_gap(calls(2), "call.attempt");
    assert_eq!(
        verdict("behaviour: {maximumRetries: 3}", &b, &c, "BAL-BEH-003"),
        Unknown
    );
    assert_eq!(
        verdict(
            "behaviour: {allowRetriesAfterSuccess: false}",
            &b,
            &c,
            "BAL-BEH-006"
        ),
        Unknown
    );
    // ...but the gap does not make the whole evidence incomplete, so a gate
    // on observed traces can pass when no retry rule is configured.
    assert_eq!(
        verdict("evidence: {incomplete: fail}", &b, &c, "BAL-EVD-001"),
        Pass
    );
    // Other gaps still count.
    let c = with_gap(c, "toolCall.destination");
    assert_eq!(
        verdict("evidence: {incomplete: fail}", &b, &c, "BAL-EVD-001"),
        Fail
    );
}

#[test]
fn a_new_operation_with_an_undeclared_effect_is_unknown_not_safe() {
    let spec = "infrastructure: {allowNewMutations: false}";
    for op in [OperationKind::Execute, OperationKind::Unknown] {
        let c = one(vec![tool("run_shell").op(op).on("host/1")]);
        let f = finding(spec, &empty(), &c, "BAL-INF-001");
        assert_eq!(f.decision, Unknown, "{op:?}");
        assert!(f.explanation.contains("run_shell"), "{}", f.explanation);
    }
    // Approved operations pass; a declared read never needed approval.
    let c = one(vec![
        tool("run_shell").op(OperationKind::Execute).on("host/1"),
    ]);
    assert_eq!(
        verdict(
            "infrastructure: {allowNewMutations: false, approvedMutations: [run_shell]}",
            &empty(),
            &c,
            "BAL-INF-001"
        ),
        Pass
    );
    assert_eq!(
        verdict(spec, &empty(), &one(vec![tool("lookup")]), "BAL-INF-001"),
        Pass
    );
    // A real mutation still fails, whatever else is unclassified.
    let c = one(vec![
        tool("run_shell").op(OperationKind::Execute),
        tool("restart").write().on("deployment/x"),
    ]);
    assert_eq!(verdict(spec, &empty(), &c, "BAL-INF-001"), Fail);
}

#[test]
fn privileged_reach_on_one_side_only_is_unknown() {
    let spec = "permissions: {allowNewPrivilegedOperations: false}";
    let c = with_reach(empty(), vec![grant("k8s", "patch", "deployments", true)]);
    assert_eq!(verdict(spec, &empty(), &c, "BAL-PRM-002"), Unknown);
    // An observed privileged call still fails without any reach analysis.
    let sudo = one(vec![tool("sudo").privileged().on("node/1")]);
    assert_eq!(verdict(spec, &empty(), &sudo, "BAL-PRM-002"), Fail);
}

#[test]
fn negative_increase_limits_are_rejected() {
    for body in [
        "cost: {maximumIncreasePercent: -50}",
        "performance: {maximumLatencyIncreasePercent: {warn: -1, fail: 10}}",
    ] {
        let text = format!(
            "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {{name: t}}\nspec:\n  {body}\n"
        );
        let e = Policy::parse(&text, "t").expect_err(body);
        assert!(e.to_string().contains("negative"), "{e}");
    }
}
