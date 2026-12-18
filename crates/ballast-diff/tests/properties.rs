//! Properties of metrics and comparison over arbitrary traces.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::compare::ChangeKind;
use ballast_core::trace::Trace;
use ballast_cost::Catalogue;
use ballast_diff::{compare, metrics};
use common::*;
use proptest::prelude::*;
use rust_decimal::Decimal;

fn cmp(b: &Trace, c: &Trace) -> ballast_core::compare::Comparison {
    compare(b, c, &Catalogue::synthetic()).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Comparing a trace with itself shows no change at all.
    #[test]
    fn a_trace_compared_with_itself_changes_nothing(t in arb_trace()) {
        let c = cmp(&t, &t);
        for ch in &c.changes {
            prop_assert!(
                ch.kind != ChangeKind::Added && ch.kind != ChangeKind::Removed,
                "unexpected change {ch:?}"
            );
        }
        prop_assert!(c.changes.is_empty());
        for m in &c.metrics {
            prop_assert!(
                m.percent.is_none() || m.percent == Some(Decimal::ZERO),
                "{} has percent {:?}",
                m.id,
                m.percent
            );
            if let Some(abs) = m.absolute {
                prop_assert!(abs.is_zero(), "{} moved by {abs}", m.id);
            }
            prop_assert_eq!(m.baseline, m.candidate);
        }
    }

    /// The comparison is a pure function of its inputs.
    #[test]
    fn comparison_is_deterministic(a in arb_trace(), b in arb_trace()) {
        let x = serde_json::to_string(&cmp(&a, &b)).unwrap();
        let y = serde_json::to_string(&cmp(&a, &b)).unwrap();
        prop_assert_eq!(x, y);
    }

    /// What one direction adds, the other removes.
    #[test]
    fn added_and_removed_mirror_each_other(a in arb_trace(), b in arb_trace()) {
        let forward = cmp(&a, &b);
        let backward = cmp(&b, &a);
        for subject in ["tool", "mutation", "destination", "region", "dataClass", "unresolvedDestination", "potentialPermission", "declaredPermission"] {
            let added: Vec<_> = forward.changes_of(subject, ChangeKind::Added).map(|c| c.item.clone()).collect();
            let removed: Vec<_> = backward.changes_of(subject, ChangeKind::Removed).map(|c| c.item.clone()).collect();
            prop_assert_eq!(added, removed, "subject {}", subject);
        }
    }

    /// Every change cites evidence that exists in the trace it names, or is
    /// a removal/aggregate with none.
    #[test]
    fn evidence_refs_point_at_real_events(a in arb_trace(), b in arb_trace()) {
        let c = cmp(&a, &b);
        for ch in c.changes.iter().filter(|c| c.kind == ChangeKind::Added) {
            for ev in &ch.evidence {
                if let (Some(run), Some(seq)) = (ev.run, ev.seq) {
                    let found = b.runs.get(run as usize)
                        .is_some_and(|r| r.events.iter().any(|e| e.seq() == seq));
                    prop_assert!(found, "{ch:?} cites run {run} event {seq}, which is not in the candidate");
                }
            }
        }
    }

    /// Counters obey their definitions.
    #[test]
    fn metric_invariants_hold(t in arb_trace()) {
        let m = metrics(&t);
        prop_assert_eq!(m.completed_runs + m.partial_runs + m.failed_runs + m.terminated_runs, m.runs);
        prop_assert!(m.successful_tasks <= m.runs);
        prop_assert!(m.duplicate_mutations <= m.duplicate_calls);
        prop_assert!(m.duplicate_calls <= m.tool_calls);
        prop_assert!(m.retries_after_success <= m.retries);
        prop_assert!(m.max_retries_in_run <= m.retries);
        prop_assert!(m.mutations_succeeded <= m.mutation_attempts);
        prop_assert!(m.mutation_attempts <= m.tool_calls);
        prop_assert!(m.failed_calls <= m.tool_calls + m.model_calls);
        prop_assert_eq!(m.total_tokens, m.input_tokens + m.output_tokens + m.cached_input_tokens);
        prop_assert_eq!(m.tool_call_counts.values().sum::<u64>(), m.tool_calls);
        prop_assert!(m.privileged_potential_permissions.is_subset(&m.potential_permissions));
        prop_assert!(m.unresolved_destinations.iter().all(|h| m.destinations.contains_key(h)));
        if let Some(rate) = m.success_rate {
            prop_assert!(rate >= Decimal::ZERO && rate <= Decimal::ONE);
        }
        if let Some(rate) = m.call_failure_rate {
            prop_assert!(rate >= Decimal::ZERO && rate <= Decimal::ONE);
        }
        prop_assert_eq!(m.success_rate.is_none(), m.runs == 0);
        let l = &m.latency;
        if m.runs >= 20 {
            prop_assert!(l.min_ms <= l.p50_ms && l.p50_ms <= l.p95_ms && l.p95_ms <= l.max_ms);
        } else {
            prop_assert!(l.p50_ms.is_none() && l.p95_ms.is_none());
        }
    }

    /// Cost is never silently zero when something is unpriced.
    #[test]
    fn unpriced_items_always_leave_the_total_empty(t in arb_trace()) {
        let cost = ballast_diff::summarise(&t, &Catalogue::synthetic()).cost;
        prop_assert_eq!(cost.total.is_none(), !cost.unpriced.is_empty());
        if let Some(total) = cost.total {
            prop_assert_eq!(total, cost.known_total);
        }
    }
}
