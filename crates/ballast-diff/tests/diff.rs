//! Metrics, deltas and set changes on hand-built traces.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::compare::{Category, ChangeKind, Comparison, Side};
use ballast_core::evidence::Basis;
use ballast_core::trace::{CallStatus, OperationKind, Origin, Trace};
use ballast_cost::Catalogue;
use ballast_diff::{compare, delta, metrics, ratio};
use common::*;
use rust_decimal::Decimal;

fn cmp(b: &Trace, c: &Trace) -> Comparison {
    compare(b, c, &Catalogue::synthetic()).unwrap()
}

fn d(v: i64) -> Option<Decimal> {
    Some(Decimal::from(v))
}

// ---------------------------------------------------------------------------
// Metrics

#[test]
fn counts_calls_tokens_and_runs() {
    let t = trace(vec![
        run(1000, vec![model(100, 10, 5), tool("a"), tool("b")]),
        run(3000, vec![model(300, 30, 15), tool("a")]),
    ]);
    let m = metrics(&t);
    assert_eq!(m.runs, 2);
    assert_eq!(m.completed_runs, 2);
    assert_eq!(m.successful_tasks, 2);
    assert_eq!(m.success_rate, d(1));
    assert_eq!(m.tool_calls, 3);
    assert_eq!(m.model_calls, 2);
    assert_eq!(m.tool_calls_per_run, Some(dec("1.5")));
    assert_eq!(m.model_calls_per_run, d(1));
    assert_eq!(m.input_tokens, 400);
    assert_eq!(m.output_tokens, 40);
    assert_eq!(m.cached_input_tokens, 20);
    assert_eq!(m.total_tokens, 460);
    assert_eq!(m.tokens_per_run, d(230));
    assert_eq!(m.tool_call_counts["a"], 2);
    assert_eq!(m.tool_call_counts["b"], 1);
    assert_eq!(m.latency.mean_ms, d(2000));
    assert_eq!(m.latency.min_ms, Some(1000));
    assert_eq!(m.latency.max_ms, Some(3000));
}

#[test]
fn an_empty_trace_has_unknown_rates_not_zero_rates() {
    let m = metrics(&trace(vec![]));
    assert_eq!(m.runs, 0);
    assert_eq!(m.success_rate, None);
    assert_eq!(m.tool_calls_per_run, None);
    assert_eq!(m.tokens_per_run, None);
    assert_eq!(m.call_failure_rate, None);
    assert_eq!(m.latency.mean_ms, None);
    assert_eq!(m.latency.p95_ms, None);
}

#[test]
fn a_run_without_calls_has_no_failure_rate() {
    let m = metrics(&trace(vec![run(10, vec![])]));
    assert_eq!(m.call_failure_rate, None);
    assert_eq!(m.success_rate, d(1));
}

#[test]
fn run_outcomes_are_counted_separately() {
    let t = trace(vec![
        run(1, vec![]),
        run(1, vec![]).failed_task(),
        run(1, vec![]).terminated(),
        run(1, vec![]).partial(),
    ]);
    let m = metrics(&t);
    assert_eq!(
        (
            m.completed_runs,
            m.failed_runs,
            m.terminated_runs,
            m.partial_runs
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(m.successful_tasks, 1);
    assert_eq!(m.success_rate, Some(dec("0.25")));
}

#[test]
fn identical_successful_calls_in_a_run_are_duplicates() {
    let call = || tool("fetch").on("doc/1").args("h1");
    let m = metrics(&trace(vec![run(1, vec![call(), call(), call()])]));
    assert_eq!(m.duplicate_calls, 2, "the first call is not a duplicate");
    assert_eq!(m.duplicate_mutations, 0);
}

#[test]
fn calls_differing_in_tool_resource_or_arguments_are_not_duplicates() {
    let t = trace(vec![run(
        1,
        vec![
            tool("fetch").on("doc/1").args("h1"),
            tool("fetch").on("doc/1").args("h2"),
            tool("fetch").on("doc/2").args("h1"),
            tool("other").on("doc/1").args("h1"),
        ],
    )]);
    assert_eq!(metrics(&t).duplicate_calls, 0);
}

#[test]
fn duplicates_are_counted_within_a_run_not_across_runs() {
    let t = trace(runs_of(3, || run(1, vec![tool("fetch").on("x").args("h")])));
    assert_eq!(metrics(&t).duplicate_calls, 0);
}

#[test]
fn a_failed_call_followed_by_the_same_call_is_not_a_duplicate() {
    let t = trace(vec![run(
        1,
        vec![
            tool("fetch").on("x").args("h").status(CallStatus::Error),
            tool("fetch").on("x").args("h"),
        ],
    )]);
    assert_eq!(metrics(&t).duplicate_calls, 0);
}

#[test]
fn duplicate_mutations_are_a_subset_of_duplicate_calls() {
    let w = || tool("update").write().on("row/1").args("h");
    let t = trace(vec![run(
        1,
        vec![
            w(),
            w(),
            tool("get").on("row/1").args("h"),
            tool("get").on("row/1").args("h"),
        ],
    )]);
    let m = metrics(&t);
    assert_eq!(m.duplicate_calls, 2);
    assert_eq!(m.duplicate_mutations, 1);
}

#[test]
fn a_retry_after_success_is_counted_as_one() {
    // seq 0 succeeds; seq 1 retries it anyway.
    let t = trace(vec![run(
        1,
        vec![
            tool("pay").write().on("acct").args("h"),
            tool("pay").write().on("acct").args("h").retry(2, 0),
        ],
    )]);
    let m = metrics(&t);
    assert_eq!(m.retries, 1);
    assert_eq!(m.retries_after_success, 1);
    assert_eq!(m.max_retries_in_run, 1);
    // The repeated successful call is also a duplicate mutation.
    assert_eq!(m.duplicate_mutations, 1);
}

#[test]
fn a_retry_of_a_failure_is_not_a_retry_after_success() {
    let t = trace(vec![run(
        1,
        vec![
            tool("pay").status(CallStatus::Error),
            tool("pay").retry(2, 0),
        ],
    )]);
    let m = metrics(&t);
    assert_eq!(m.retries, 1);
    assert_eq!(m.retries_after_success, 0);
    assert_eq!(m.failed_calls, 1);
    assert_eq!(m.call_failure_rate, Some(dec("0.5")));
}

#[test]
fn model_call_retries_are_counted_too() {
    let mut retry = model(1, 1, 0);
    if let ballast_core::trace::Event::ModelCall(m) = &mut retry {
        m.attempt = 2;
        m.retry_of = Some(0);
    }
    let t = trace(vec![run(1, vec![model(1, 1, 0), retry])]);
    let m = metrics(&t);
    assert_eq!(m.retries, 1);
    assert_eq!(m.retries_after_success, 1);
}

#[test]
fn max_retries_is_the_worst_single_run() {
    let retried = |n: usize| {
        let mut ev = vec![tool("t").status(CallStatus::Error)];
        for i in 0..n {
            let status = if i + 1 == n {
                CallStatus::Success
            } else {
                CallStatus::Error
            };
            ev.push(tool("t").status(status).retry(i as u32 + 2, i as u64));
        }
        run(1, ev)
    };
    let m = metrics(&trace(vec![retried(1), retried(3), retried(2)]));
    assert_eq!(m.max_retries_in_run, 3);
    assert_eq!(m.retries, 6);
}

#[test]
fn mutations_are_writes_and_deletes_only() {
    let t = trace(vec![run(
        1,
        vec![
            tool("w").write().on("db/a"),
            tool("d").op(OperationKind::Delete).on("db/b"),
            tool("x").op(OperationKind::Execute).on("db/c"),
            tool("r").on("db/d"),
            tool("w2").write().on("db/e").status(CallStatus::Denied),
        ],
    )]);
    let m = metrics(&t);
    assert_eq!(m.mutation_attempts, 3);
    assert_eq!(m.mutations_succeeded, 2);
    assert_eq!(
        m.mutating_operations.iter().cloned().collect::<Vec<_>>(),
        ["d on db/b", "w on db/a", "w2 on db/e"]
    );
    assert_eq!(m.resources_mutated.len(), 3);
    assert_eq!(m.resources_accessed.len(), 5);
}

#[test]
fn a_mutation_without_a_resource_is_labelled_by_tool_alone() {
    let m = metrics(&trace(vec![run(1, vec![tool("wipe").write()])]));
    assert!(m.mutating_operations.contains("wipe"));
    assert!(m.resources_mutated.is_empty());
}

#[test]
fn privileged_operations_are_tracked() {
    let m = metrics(&trace(vec![run(
        1,
        vec![tool("sudo").privileged().on("node/1"), tool("plain")],
    )]));
    assert!(m.privileged_operations.contains("sudo on node/1"));
    assert_eq!(m.privileged_operations.len(), 1);
}

#[test]
fn destinations_are_resolved_only_with_a_region() {
    let t = trace(vec![run(
        1,
        vec![
            tool("a").to("known.example", Some("gb"), &["logs"]),
            tool("b").to("known.example", Some("gb"), &["pii"]),
            tool("c").to("noregion.example", None, &["logs"]),
            tool("d").to("emptyregion.example", Some(""), &[]),
        ],
    )]);
    let m = metrics(&t);
    assert_eq!(m.destinations.len(), 3);
    assert_eq!(m.destinations["known.example"].calls, 2);
    assert_eq!(
        m.destinations["known.example"]
            .data_classes
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["logs", "pii"]
    );
    assert_eq!(
        m.regions.iter().cloned().collect::<Vec<_>>(),
        ["GB"],
        "regions are upper-cased"
    );
    assert_eq!(
        m.unresolved_destinations
            .iter()
            .cloned()
            .collect::<Vec<_>>(),
        ["emptyregion.example", "noregion.example"]
    );
    assert_eq!(m.data_classes.len(), 2);
}

#[test]
fn model_destinations_count_as_destinations() {
    let mut e = model(1, 1, 0);
    if let ballast_core::trace::Event::ModelCall(mc) = &mut e {
        mc.destination = Some(ballast_core::trace::Destination {
            host: "llm.example".into(),
            region: Some("US".into()),
            data_classes: Default::default(),
        });
    }
    let m = metrics(&trace(vec![run(1, vec![e])]));
    assert!(m.destinations.contains_key("llm.example"));
    assert!(m.regions.contains("US"));
}

#[test]
fn percentiles_need_at_least_twenty_runs() {
    let make = |n: u64| trace((1..=n).map(|i| run(i * 100, vec![])).collect());
    for n in [1, 5, 19] {
        let l = metrics(&make(n)).latency;
        assert_eq!(l.p50_ms, None, "{n} runs");
        assert_eq!(l.p95_ms, None, "{n} runs");
        assert!(
            l.percentiles_note.contains("at least 20"),
            "{}",
            l.percentiles_note
        );
        assert!(l.mean_ms.is_some(), "the mean never needs a minimum");
    }
    let l = metrics(&make(20)).latency;
    // Nearest rank: p50 → rank 10 → 1000 ms; p95 → rank 19 → 1900 ms.
    assert_eq!(l.p50_ms, Some(1000));
    assert_eq!(l.p95_ms, Some(1900));
    assert!(l.percentiles_note.contains("20 runs"));
    let l = metrics(&make(100)).latency;
    assert_eq!(l.p50_ms, Some(5000));
    assert_eq!(l.p95_ms, Some(9500));
}

#[test]
fn percentiles_ignore_input_order() {
    let ascending: Vec<_> = (1..=25).map(|i| run(i * 10, vec![])).collect();
    let mut shuffled = ascending.clone();
    shuffled.reverse();
    shuffled.rotate_left(7);
    assert_eq!(
        metrics(&trace(ascending)).latency,
        metrics(&trace(shuffled)).latency
    );
}

#[test]
fn the_comparison_has_no_percentile_deltas_below_twenty_runs() {
    let t = trace(runs_of(5, || run(100, vec![])));
    let c = cmp(&t, &t);
    for id in ["performance.latencyP50Ms", "performance.latencyP95Ms"] {
        let m = c.metric(id).unwrap();
        assert_eq!(
            (m.baseline, m.candidate, m.absolute, m.percent),
            (None, None, None, None)
        );
        assert!(m.note.is_some());
    }
}

#[test]
fn tool_sequence_is_the_first_runs() {
    let t = trace(vec![
        run(1, vec![tool("a"), tool("b")]),
        run(1, vec![tool("c")]),
    ]);
    assert_eq!(metrics(&t).tool_sequence, ["a", "b"]);
}

#[test]
fn action_basis_is_the_weakest_event_basis() {
    let t = trace(vec![run(
        1,
        vec![
            tool("a").basis(Basis::Observed),
            tool("b").basis(Basis::Confirmed),
        ],
    )]);
    assert_eq!(metrics(&t).action_basis, Basis::Observed);
    let t = trace(vec![run(
        1,
        vec![
            tool("a").basis(Basis::Observed),
            tool("b").basis(Basis::Simulated),
        ],
    )]);
    assert_eq!(metrics(&t).action_basis, Basis::Simulated);
}

#[test]
fn potential_reach_and_declared_permissions_are_keyed() {
    let mut t = trace(vec![run(1, vec![])]);
    t.permissions.potential = vec![
        grant("k8s", "patch", "deployments", true),
        grant("k8s", "get", "pods", false),
    ];
    let m = metrics(&t);
    assert_eq!(m.potential_permissions.len(), 2);
    assert_eq!(m.privileged_potential_permissions.len(), 1);
    assert!(m.potential_permissions.contains("k8s:patch deployments"));
}

#[test]
fn the_timeline_is_capped_and_says_so() {
    let events: Vec<_> = (0..600).map(|_| tool("t")).collect();
    let t = trace(vec![run(1, events)]);
    let (entries, truncated) = ballast_diff::timeline(&t);
    assert_eq!(entries.len(), ballast_diff::metrics::TIMELINE_CAP);
    assert!(truncated);
    let (entries, truncated) = ballast_diff::timeline(&trace(vec![run(1, vec![tool("t")])]));
    assert_eq!(entries.len(), 1);
    assert!(!truncated);
    assert!(ballast_diff::timeline(&trace(vec![])).0.is_empty());
}

#[test]
fn ratio_never_divides_by_zero() {
    assert_eq!(ratio(5, 0), None);
    assert_eq!(ratio(0, 5), d(0));
    assert_eq!(ratio(1, 3).unwrap().round_dp(4), dec("0.3333"));
}

// ---------------------------------------------------------------------------
// Deltas

#[test]
fn delta_zero_baseline_has_no_percent() {
    let m = delta("x", Category::Behaviour, "X", "u", d(0), d(7));
    assert_eq!(m.absolute, d(7));
    assert_eq!(m.percent, None);
    assert!(m.note.as_deref().unwrap().contains("baseline is zero"));
}

#[test]
fn delta_zero_to_zero_is_zero_percent() {
    let m = delta("x", Category::Behaviour, "X", "u", d(0), d(0));
    assert_eq!(m.absolute, d(0));
    assert_eq!(m.percent, Some(Decimal::ZERO));
    assert_eq!(m.note, None);
}

#[test]
fn delta_unknown_sides_have_no_absolute_and_a_reason() {
    let m = delta("x", Category::Behaviour, "X", "u", None, d(1));
    assert_eq!((m.absolute, m.percent), (None, None));
    assert!(m.note.as_deref().unwrap().contains("baseline"));
    let m = delta("x", Category::Behaviour, "X", "u", d(1), None);
    assert_eq!((m.absolute, m.percent), (None, None));
    assert!(m.note.as_deref().unwrap().contains("candidate"));
    let m = delta("x", Category::Behaviour, "X", "u", None, None);
    assert!(m.note.as_deref().unwrap().contains("both"));
}

#[test]
fn delta_percent_is_exact_and_signed() {
    // Kept at full precision so policies compare the exact value.
    let m = delta("x", Category::Behaviour, "X", "u", d(3), d(4));
    let p = m.percent.unwrap();
    assert!(p > dec("33.333") && p < dec("33.334"), "{p}");
    let m = delta("x", Category::Behaviour, "X", "u", d(4), d(1));
    assert_eq!(m.absolute, d(-3));
    assert_eq!(m.percent, Some(dec("-75")));
    let m = delta("x", Category::Behaviour, "X", "u", d(10), d(10));
    assert_eq!(m.percent, Some(Decimal::ZERO));
}

#[test]
fn a_comparison_with_a_zero_baseline_metric_flags_it() {
    let b = trace(vec![run(1, vec![model(1, 1, 0)])]);
    let c = trace(vec![run(1, vec![model(1, 1, 0), tool("a"), tool("b")])]);
    let m = cmp(&b, &c);
    let tools = m.metric("behaviour.toolCallsPerRun").unwrap();
    assert_eq!(tools.baseline, d(0));
    assert_eq!(tools.candidate, d(2));
    assert_eq!(tools.percent, None);
    assert!(tools.note.is_some());
}

#[test]
fn per_run_metrics_normalise_for_different_run_counts() {
    let b = trace(runs_of(2, || run(1, vec![tool("a"), tool("a")])));
    let c = trace(runs_of(4, || run(1, vec![tool("a"), tool("a")])));
    let m = cmp(&b, &c);
    let tools = m.metric("behaviour.toolCallsPerRun").unwrap();
    assert_eq!(tools.percent, Some(Decimal::ZERO), "same calls per run");
    assert!(
        m.evidence
            .issues
            .iter()
            .any(|i| i.contains("different numbers of runs"))
    );
}

#[test]
fn every_metric_has_a_unique_stable_id() {
    let t = trace(vec![run(1, vec![model(1, 1, 1), tool("a")])]);
    let c = cmp(&t, &t);
    let mut ids: Vec<&str> = c.metrics.iter().map(|m| m.id.as_str()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n);
    for id in [
        "behaviour.successRate",
        "behaviour.toolCallsPerRun",
        "financial.costPerSuccessfulTask",
        "financial.costPerRun",
        "performance.tokensPerRun",
        "performance.latencyMeanMs",
        "performance.modelCallsPerRun",
        "reliability.terminatedRunRate",
        "infrastructure.potentialPermissions",
        "data.unresolvedDestinations",
    ] {
        assert!(c.metric(id).is_some(), "{id} missing");
    }
}

// ---------------------------------------------------------------------------
// Set changes and their evidence

fn changes<'a>(
    c: &'a Comparison,
    subject: &'a str,
    kind: ChangeKind,
) -> Vec<&'a ballast_core::compare::Change> {
    c.changes_of(subject, kind).collect()
}

#[test]
fn a_new_tool_is_an_added_change_with_the_first_matching_event_as_evidence() {
    let b = trace(vec![run(1, vec![tool("old")])]);
    let c = trace(vec![
        run(1, vec![tool("old")]),
        run(1, vec![model(1, 1, 0), tool("new"), tool("old")]),
    ]);
    let cmp = cmp(&b, &c);
    let added = changes(&cmp, "tool", ChangeKind::Added);
    assert_eq!(added.len(), 1);
    let ch = added[0];
    assert_eq!(ch.item, "new");
    assert_eq!(ch.category, Category::Behaviour);
    assert_eq!(ch.detail.as_deref(), Some("1 call(s) across 2 run(s)"));
    assert_eq!(ch.evidence.len(), 1);
    let ev = &ch.evidence[0];
    assert_eq!(ev.side, Side::Candidate);
    assert_eq!(ev.run, Some(1), "the first run the tool appears in");
    assert_eq!(ev.seq, Some(1), "the event's seq within that run");
    assert!(ev.summary.contains("new called"));
    assert!(ev.summary.contains("in 1 of 2 runs"), "{}", ev.summary);
    assert_eq!(ev.basis, Basis::Simulated);

    let removed = changes(&cmp, "tool", ChangeKind::Removed);
    assert!(removed.is_empty());
}

#[test]
fn a_dropped_tool_is_a_removed_change_with_baseline_evidence() {
    let b = trace(vec![run(1, vec![tool("gone"), tool("kept")])]);
    let c = trace(vec![run(1, vec![tool("kept")])]);
    let cmp = cmp(&b, &c);
    let removed = changes(&cmp, "tool", ChangeKind::Removed);
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].item, "gone");
    assert_eq!(removed[0].evidence[0].side, Side::Baseline);
    assert_eq!(removed[0].evidence[0].seq, Some(0));
}

#[test]
fn a_new_mutation_names_the_operation_and_its_outcome() {
    let b = trace(vec![run(1, vec![tool("read").on("d/1")])]);
    let c = trace(vec![run(
        1,
        vec![tool("restart").write().on("d/1").status(CallStatus::Denied)],
    )]);
    let cmp = cmp(&b, &c);
    let added = changes(&cmp, "mutation", ChangeKind::Added);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].item, "restart on d/1");
    assert_eq!(added[0].category, Category::Infrastructure);
    assert!(
        added[0].evidence[0]
            .summary
            .contains("attempted a write (denied)")
    );
}

#[test]
fn new_resources_and_privileged_operations_are_reported() {
    let b = trace(vec![run(1, vec![tool("a").on("r/1")])]);
    let c = trace(vec![run(
        1,
        vec![tool("a").on("r/1"), tool("b").on("r/2").privileged()],
    )]);
    let cmp = cmp(&b, &c);
    assert_eq!(changes(&cmp, "resource", ChangeKind::Added)[0].item, "r/2");
    let p = changes(&cmp, "privilegedOperation", ChangeKind::Added);
    assert_eq!(p[0].item, "b on r/2");
    assert!(p[0].evidence[0].summary.contains("privileged call b"));
}

#[test]
fn a_new_destination_carries_region_and_data_classes() {
    let b = trace(vec![run(
        1,
        vec![tool("a").to("in.example", Some("GB"), &["ops"])],
    )]);
    let c = trace(vec![run(
        1,
        vec![
            tool("a").to("in.example", Some("GB"), &["ops"]),
            tool("export").to("out.example", Some("US"), &["logs", "ops"]),
        ],
    )]);
    let cmp = cmp(&b, &c);
    let dst = changes(&cmp, "destination", ChangeKind::Added);
    assert_eq!(dst.len(), 1);
    assert_eq!(dst[0].item, "out.example");
    assert_eq!(dst[0].detail.as_deref(), Some("US; data: logs, ops"));
    assert!(
        dst[0].evidence[0]
            .summary
            .contains("export sent data to out.example")
    );
    assert_eq!(dst[0].evidence[0].seq, Some(1));
    // The region and the data class are changes of their own.
    assert_eq!(changes(&cmp, "region", ChangeKind::Added)[0].item, "US");
    assert_eq!(
        changes(&cmp, "dataClass", ChangeKind::Added)[0].item,
        "logs"
    );
}

#[test]
fn an_unresolved_destination_is_its_own_change() {
    let b = trace(vec![run(1, vec![tool("a")])]);
    let c = trace(vec![run(
        1,
        vec![tool("a").to("mystery.example", None, &[])],
    )]);
    let cmp = cmp(&b, &c);
    let u = changes(&cmp, "unresolvedDestination", ChangeKind::Added);
    assert_eq!(u.len(), 1);
    assert!(u[0].evidence[0].summary.contains("no known region"));
    assert_eq!(
        changes(&cmp, "destination", ChangeKind::Added)[0]
            .detail
            .as_deref(),
        Some("unresolved region")
    );
    assert!(changes(&cmp, "region", ChangeKind::Added).is_empty());
}

#[test]
fn potential_permissions_are_diffed_with_their_basis_as_evidence() {
    let mut b = trace(vec![run(1, vec![])]);
    let mut c = trace(vec![run(1, vec![])]);
    b.permissions.potential = vec![
        grant("k8s", "get", "pods", false),
        grant("k8s", "old", "x", false),
    ];
    c.permissions.potential = vec![
        grant("k8s", "get", "pods", false),
        grant("aws", "s3:*", "buckets", true),
    ];
    let cmp = cmp(&b, &c);
    let added = changes(&cmp, "potentialPermission", ChangeKind::Added);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].item, "aws:s3:* buckets");
    assert_eq!(added[0].evidence[0].basis, Basis::Potential);
    assert!(added[0].evidence[0].summary.contains("(privileged)"));
    assert_eq!(
        added[0].evidence[0].run, None,
        "a grant is not tied to an event"
    );
    let removed = changes(&cmp, "potentialPermission", ChangeKind::Removed);
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].evidence[0].side, Side::Baseline);
    assert_eq!(
        removed[0].evidence[0].summary,
        "present in the baseline only"
    );
}

#[test]
fn potential_data_flows_are_diffed() {
    let b = trace(vec![run(1, vec![])]);
    let mut c = trace(vec![run(1, vec![])]);
    c.data_flows = vec![ballast_core::trace::PotentialDataFlow {
        destination: "s3://x".into(),
        region: Some("US".into()),
        data_classes: Default::default(),
        kind: "egress".into(),
        path: None,
        source: Some("bonded".into()),
    }];
    let cmp = cmp(&b, &c);
    let f = changes(&cmp, "potentialDataFlow", ChangeKind::Added);
    assert_eq!(f.len(), 1);
    assert!(f[0].evidence[0].summary.contains("bonded"));
    assert_eq!(f[0].evidence[0].basis, Basis::Potential);
}

#[test]
fn changes_are_sorted_deterministically() {
    let b = trace(vec![run(1, vec![])]);
    let c = trace(vec![run(
        1,
        vec![
            tool("z").write().on("r/z"),
            tool("a").write().on("r/a"),
            tool("m").to("h.example", Some("US"), &["x"]),
        ],
    )]);
    let one = cmp(&b, &c);
    let two = cmp(&b, &c);
    assert_eq!(one.changes, two.changes);
    let keys: Vec<_> = one
        .changes
        .iter()
        .map(|c| (c.category, c.subject.clone(), c.kind, c.item.clone()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
}

// ---------------------------------------------------------------------------
// Evidence and caveats

#[test]
fn missing_evidence_is_carried_from_each_trace() {
    let mut b = trace(vec![run(1, vec![])]);
    let mut c = trace(vec![run(1, vec![])]);
    b.completeness.missing.insert("tool responses".into());
    c.completeness.missing.insert("token usage".into());
    let cmp = cmp(&b, &c);
    assert!(cmp.evidence.baseline_missing.contains("tool responses"));
    assert!(cmp.evidence.candidate_missing.contains("token usage"));
    assert!(!cmp.evidence.is_complete());
}

#[test]
fn issues_describe_scenario_origin_and_empty_traces() {
    let b = trace(vec![]);
    let mut c = trace(vec![run(1, vec![])]);
    c.scenario.id = "other".into();
    c.metadata.origin = Origin::Imported;
    let issues = cmp(&b, &c).evidence.issues.join("\n");
    assert!(issues.contains("baseline trace has no runs"));
    assert!(issues.contains("different scenarios (s and other)"));
    assert!(issues.contains("baseline is simulated and the candidate is imported"));
    assert!(issues.contains("different numbers of runs"));
}

#[test]
fn caveats_say_when_the_evidence_is_simulated_and_the_prices_synthetic() {
    let t = trace(vec![run(1, vec![])]);
    let c = cmp(&t, &t);
    assert!(
        c.caveats
            .iter()
            .any(|c| c.starts_with("Both traces are simulated"))
    );
    assert!(c.caveats.iter().any(|c| c.contains("synthetic prices")));

    let mut obs = t.clone();
    obs.metadata.origin = Origin::Imported;
    let mixed = cmp(&t, &obs);
    assert!(
        mixed
            .caveats
            .iter()
            .any(|c| c.contains("One trace is simulated"))
    );
    let both = cmp(&obs, &obs);
    assert!(!both.caveats.iter().any(|c| c.contains("simulated")));
}

// ---------------------------------------------------------------------------
// Cost in the comparison

#[test]
fn an_unpriced_model_leaves_the_cost_unknown_not_zero() {
    let b = trace(vec![run(1, vec![model(1000, 100, 0)])]);
    let c = trace(vec![run(1, vec![unpriced_model(1000, 100)])]);
    let cmp = cmp(&b, &c);
    assert!(cmp.candidate.cost.total.is_none());
    assert!(!cmp.candidate.cost.unpriced.is_empty());
    let m = cmp.metric("financial.costPerSuccessfulTask").unwrap();
    assert!(m.baseline.is_some());
    assert_eq!(m.candidate, None);
    assert_eq!((m.absolute, m.percent), (None, None));
}

#[test]
fn cost_per_successful_task_divides_by_successes_not_runs() {
    // Two runs of 1,000,000 output tokens (£12 each), one of which fails.
    let t = trace(vec![
        run(1, vec![model(0, 1_000_000, 0)]),
        run(1, vec![model(0, 1_000_000, 0)]).failed_task(),
    ]);
    let cmp = cmp(&t, &t);
    let cost = &cmp.baseline.cost;
    assert_eq!(cost.total, Some(dec("24")));
    assert_eq!(cost.per_run, Some(dec("12")));
    assert_eq!(cost.per_successful_task, Some(dec("24")));
}

#[test]
fn no_successful_task_means_no_cost_per_task() {
    let t = trace(vec![run(1, vec![model(0, 10, 0)]).failed_task()]);
    let cmp = cmp(&t, &t);
    assert_eq!(cmp.baseline.cost.per_successful_task, None);
}
