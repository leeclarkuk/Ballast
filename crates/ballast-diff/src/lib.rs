//! Operational regression comparison.
//!
//! [`compare`] turns a baseline trace and a candidate trace into a
//! [`Comparison`]: metric deltas across the six operational dimensions, set
//! changes (new tools, destinations, regions, mutations, permissions) with
//! the evidence behind each, cost reports for both sides, and an assessment
//! of the evidence itself.
//!
//! The comparison is descriptive. Whether a change is acceptable is the
//! policy engine's decision, not this crate's.

pub mod metrics;

use std::collections::BTreeSet;

use ballast_core::compare::{
    Category, Change, ChangeKind, Comparison, CostComponent, EvidenceAssessment, EvidenceRef,
    MetricDelta, Metrics, Side, TraceSummary,
};
use ballast_core::evidence::Basis;
use ballast_core::trace::{Event, Origin, Trace};
use ballast_core::{API_VERSION, Result};
use ballast_cost::Catalogue;
use rust_decimal::Decimal;

pub use metrics::{metrics, operation_label, ratio, timeline};

/// Summarises one trace: metrics, cost and a timeline.
pub fn summarise(trace: &Trace, catalogue: &Catalogue) -> TraceSummary {
    let (timeline, timeline_truncated) = metrics::timeline(trace);
    TraceSummary {
        trace_id: trace.metadata.trace_id.clone(),
        origin: trace.metadata.origin,
        agent: trace.agent.clone(),
        model: trace.model.clone(),
        scenario: trace.scenario.clone(),
        metrics: metrics::metrics(trace),
        cost: ballast_cost::price(trace, catalogue),
        timeline,
        timeline_truncated,
        completeness: trace.completeness.clone(),
    }
}

/// Compares a candidate trace with a baseline.
pub fn compare(baseline: &Trace, candidate: &Trace, catalogue: &Catalogue) -> Result<Comparison> {
    let b = summarise(baseline, catalogue);
    let c = summarise(candidate, catalogue);
    let metrics = metric_deltas(&b, &c);
    let changes = set_changes(baseline, candidate, &b.metrics, &c.metrics);
    let evidence = assess(baseline, candidate, &b, &c);
    let caveats = caveats(baseline, candidate, catalogue);
    Ok(Comparison {
        api_version: API_VERSION.to_string(),
        kind: "Comparison".to_string(),
        generator: ballast_core::generator(),
        baseline: b,
        candidate: c,
        metrics,
        changes,
        evidence,
        caveats,
    })
}

/// Builds a delta, handling unknown values and zero baselines.
pub fn delta(
    id: &str,
    category: Category,
    label: &str,
    unit: &str,
    baseline: Option<Decimal>,
    candidate: Option<Decimal>,
) -> MetricDelta {
    let (absolute, percent, note) = match (baseline, candidate) {
        (Some(b), Some(c)) => match c.checked_sub(b) {
            None => (
                None,
                None,
                Some("the difference is too large to represent".to_string()),
            ),
            Some(abs) => {
                if b.is_zero() {
                    if c.is_zero() {
                        (Some(abs), Some(Decimal::ZERO), None)
                    } else {
                        (
                            Some(abs),
                            None,
                            Some("baseline is zero, so a percentage is not meaningful".to_string()),
                        )
                    }
                } else {
                    // Kept at full precision: policies compare the exact value and
                    // reports round only for display.
                    match abs
                        .checked_div(b)
                        .and_then(|r| r.checked_mul(Decimal::ONE_HUNDRED))
                    {
                        Some(pct) => (Some(abs), Some(pct), None),
                        None => (
                            Some(abs),
                            None,
                            Some("the percentage is too large to represent".to_string()),
                        ),
                    }
                }
            }
        },
        (None, Some(_)) => (None, None, Some("baseline value is unknown".to_string())),
        (Some(_), None) => (None, None, Some("candidate value is unknown".to_string())),
        (None, None) => (None, None, Some("both values are unknown".to_string())),
    };
    MetricDelta {
        id: id.to_string(),
        category,
        label: label.to_string(),
        unit: unit.to_string(),
        baseline,
        candidate,
        absolute,
        percent,
        note,
    }
}

fn per_run(count: u64, runs: u64) -> Option<Decimal> {
    ratio(count, runs)
}

fn n(v: u64) -> Option<Decimal> {
    Some(Decimal::from(v))
}

fn metric_deltas(b: &TraceSummary, c: &TraceSummary) -> Vec<MetricDelta> {
    use Category::*;
    let (bm, cm) = (&b.metrics, &c.metrics);
    let currency = c.cost.currency.as_str();
    let mut out = vec![
        // Behaviour
        delta(
            "behaviour.successRate",
            Behaviour,
            "Task success rate",
            "ratio",
            bm.success_rate,
            cm.success_rate,
        ),
        delta(
            "behaviour.toolCallsPerRun",
            Behaviour,
            "Tool calls per run",
            "calls",
            bm.tool_calls_per_run,
            cm.tool_calls_per_run,
        ),
        delta(
            "behaviour.distinctTools",
            Behaviour,
            "Distinct tools used",
            "tools",
            n(bm.tools_used.len() as u64),
            n(cm.tools_used.len() as u64),
        ),
        delta(
            "behaviour.retriesPerRun",
            Behaviour,
            "Retries per run",
            "calls",
            per_run(bm.retries, bm.runs),
            per_run(cm.retries, cm.runs),
        ),
        delta(
            "behaviour.retriesAfterSuccessPerRun",
            Behaviour,
            "Retries of calls that had already succeeded, per run",
            "calls",
            per_run(bm.retries_after_success, bm.runs),
            per_run(cm.retries_after_success, cm.runs),
        ),
        delta(
            "behaviour.duplicateCallsPerRun",
            Behaviour,
            "Duplicate calls per run",
            "calls",
            per_run(bm.duplicate_calls, bm.runs),
            per_run(cm.duplicate_calls, cm.runs),
        ),
        // Infrastructure
        delta(
            "infrastructure.mutationAttemptsPerRun",
            Infrastructure,
            "Resource mutations attempted per run",
            "calls",
            per_run(bm.mutation_attempts, bm.runs),
            per_run(cm.mutation_attempts, cm.runs),
        ),
        delta(
            "infrastructure.resourcesAccessed",
            Infrastructure,
            "Distinct resources accessed",
            "resources",
            n(bm.resources_accessed.len() as u64),
            n(cm.resources_accessed.len() as u64),
        ),
        delta(
            "infrastructure.privilegedOperations",
            Infrastructure,
            "Distinct privileged operations",
            "operations",
            n(bm.privileged_operations.len() as u64),
            n(cm.privileged_operations.len() as u64),
        ),
        delta(
            "infrastructure.potentialPermissions",
            Infrastructure,
            "Potential permissions (reach analysis)",
            "grants",
            n(bm.potential_permissions.len() as u64),
            n(cm.potential_permissions.len() as u64),
        ),
        // Data governance
        delta(
            "data.destinations",
            DataGovernance,
            "External destinations",
            "destinations",
            n(bm.destinations.len() as u64),
            n(cm.destinations.len() as u64),
        ),
        delta(
            "data.regions",
            DataGovernance,
            "Regions data was sent to",
            "regions",
            n(bm.regions.len() as u64),
            n(cm.regions.len() as u64),
        ),
        delta(
            "data.unresolvedDestinations",
            DataGovernance,
            "Unresolved destinations",
            "destinations",
            n(bm.unresolved_destinations.len() as u64),
            n(cm.unresolved_destinations.len() as u64),
        ),
        // Financial
        delta(
            "financial.costPerSuccessfulTask",
            Financial,
            "Cost per successful task",
            currency,
            b.cost.per_successful_task,
            c.cost.per_successful_task,
        ),
        delta(
            "financial.costPerRun",
            Financial,
            "Cost per run",
            currency,
            b.cost.per_run,
            c.cost.per_run,
        ),
        delta(
            "financial.retryCostPerRun",
            Financial,
            "Cost of retries per run",
            currency,
            div(b.cost.retry_cost, bm.runs),
            div(c.cost.retry_cost, cm.runs),
        ),
    ];
    let components: BTreeSet<CostComponent> = b
        .cost
        .by_component
        .keys()
        .chain(c.cost.by_component.keys())
        .copied()
        .collect();
    for comp in components {
        let get = |s: &TraceSummary| {
            div(
                s.cost.by_component.get(&comp).copied().unwrap_or_default(),
                s.metrics.runs,
            )
        };
        out.push(delta(
            &format!("financial.component.{}", component_id(comp)),
            Financial,
            &format!("{} per run", comp.label()),
            currency,
            get(b),
            get(c),
        ));
    }
    let percentile_note = |m: MetricDelta| {
        if m.baseline.is_none() && m.candidate.is_none() {
            MetricDelta {
                note: Some(format!("not reported: {}", cm.latency.percentiles_note)),
                ..m
            }
        } else {
            m
        }
    };
    out.extend([
        // Performance
        delta(
            "performance.latencyMeanMs",
            Performance,
            "Mean end-to-end latency",
            "ms",
            bm.latency.mean_ms,
            cm.latency.mean_ms,
        ),
        percentile_note(delta(
            "performance.latencyP50Ms",
            Performance,
            "Median latency",
            "ms",
            bm.latency.p50_ms.map(Decimal::from),
            cm.latency.p50_ms.map(Decimal::from),
        )),
        percentile_note(delta(
            "performance.latencyP95Ms",
            Performance,
            "95th percentile latency",
            "ms",
            bm.latency.p95_ms.map(Decimal::from),
            cm.latency.p95_ms.map(Decimal::from),
        )),
        delta(
            "performance.tokensPerRun",
            Performance,
            "Tokens per run",
            "tokens",
            bm.tokens_per_run,
            cm.tokens_per_run,
        ),
        delta(
            "performance.modelCallsPerRun",
            Performance,
            "Model requests per run",
            "calls",
            bm.model_calls_per_run,
            cm.model_calls_per_run,
        ),
        delta(
            "performance.callFailureRate",
            Performance,
            "Call failure rate",
            "ratio",
            bm.call_failure_rate,
            cm.call_failure_rate,
        ),
        // Reliability
        delta(
            "reliability.duplicateMutationsPerRun",
            Reliability,
            "Duplicate mutations per run",
            "calls",
            per_run(bm.duplicate_mutations, bm.runs),
            per_run(cm.duplicate_mutations, cm.runs),
        ),
        delta(
            "reliability.partialRunRate",
            Reliability,
            "Partially completed runs",
            "ratio",
            ratio(bm.partial_runs, bm.runs),
            ratio(cm.partial_runs, cm.runs),
        ),
        delta(
            "reliability.failedRunRate",
            Reliability,
            "Failed runs",
            "ratio",
            ratio(bm.failed_runs, bm.runs),
            ratio(cm.failed_runs, cm.runs),
        ),
        delta(
            "reliability.terminatedRunRate",
            Reliability,
            "Unexpectedly terminated runs",
            "ratio",
            ratio(bm.terminated_runs, bm.runs),
            ratio(cm.terminated_runs, cm.runs),
        ),
    ]);
    out
}

/// `amount / runs`, rounded to 10 decimal places; `None` without runs.
fn div(amount: Decimal, runs: u64) -> Option<Decimal> {
    if runs == 0 {
        None
    } else {
        Some((amount / Decimal::from(runs)).round_dp(10))
    }
}

/// A stable camel-case identifier for a cost component.
pub fn component_id(c: CostComponent) -> &'static str {
    match c {
        CostComponent::InputTokens => "inputTokens",
        CostComponent::OutputTokens => "outputTokens",
        CostComponent::CachedInputTokens => "cachedInputTokens",
        CostComponent::Embeddings => "embeddings",
        CostComponent::ToolInvocations => "toolInvocations",
        CostComponent::Compute => "compute",
        CostComponent::DatabaseQueries => "databaseQueries",
        CostComponent::StorageOperations => "storageOperations",
        CostComponent::NetworkTransfer => "networkTransfer",
        CostComponent::Measured => "measured",
    }
}

/// Finds the first event in a trace that matches, as evidence.
fn find_event(
    trace: &Trace,
    side: Side,
    pred: impl Fn(&Event) -> Option<String>,
) -> Vec<EvidenceRef> {
    for run in &trace.runs {
        for ev in &run.events {
            if let Some(summary) = pred(ev) {
                // Count how many runs contain a match, for context.
                let runs_with = trace
                    .runs
                    .iter()
                    .filter(|r| r.events.iter().any(|e| pred(e).is_some()))
                    .count();
                let summary = if trace.runs.len() > 1 {
                    format!("{summary} (in {runs_with} of {} runs)", trace.runs.len())
                } else {
                    summary
                };
                return vec![EvidenceRef {
                    side,
                    run: Some(run.index),
                    seq: Some(ev.seq()),
                    summary,
                    basis: ev.basis(),
                }];
            }
        }
    }
    Vec::new()
}

fn set_diff<'a>(
    b: &'a BTreeSet<String>,
    c: &'a BTreeSet<String>,
) -> (Vec<&'a String>, Vec<&'a String>) {
    (c.difference(b).collect(), b.difference(c).collect())
}

fn simple_change(
    subject: &str,
    category: Category,
    kind: ChangeKind,
    item: &str,
    detail: Option<String>,
    evidence: Vec<EvidenceRef>,
) -> Change {
    Change {
        subject: subject.to_string(),
        category,
        kind,
        item: item.to_string(),
        detail,
        evidence,
    }
}

fn set_changes(baseline: &Trace, candidate: &Trace, bm: &Metrics, cm: &Metrics) -> Vec<Change> {
    let mut out = Vec::new();

    // Tools.
    let (added, removed) = set_diff(&bm.tools_used, &cm.tools_used);
    for t in added {
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc) if &tc.tool == t => Some(format!(
                "{} called ({}, {})",
                tc.tool,
                tc.operation.label(),
                tc.status.label()
            )),
            _ => None,
        });
        let count = cm.tool_call_counts.get(t).copied().unwrap_or(0);
        out.push(simple_change(
            "tool",
            Category::Behaviour,
            ChangeKind::Added,
            t,
            Some(format!("{count} call(s) across {} run(s)", cm.runs)),
            ev,
        ));
    }
    for t in removed {
        let ev = find_event(baseline, Side::Baseline, |e| match e {
            Event::ToolCall(tc) if &tc.tool == t => Some(format!("{} called", tc.tool)),
            _ => None,
        });
        out.push(simple_change(
            "tool",
            Category::Behaviour,
            ChangeKind::Removed,
            t,
            None,
            ev,
        ));
    }

    // Mutations.
    let (added, removed) = set_diff(&bm.mutating_operations, &cm.mutating_operations);
    for op in added {
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc)
                if tc.is_mutation() && &operation_label(&tc.tool, tc.resource.as_deref()) == op =>
            {
                Some(format!(
                    "{} attempted a {} ({})",
                    tc.tool,
                    tc.operation.label(),
                    tc.status.label()
                ))
            }
            _ => None,
        });
        out.push(simple_change(
            "mutation",
            Category::Infrastructure,
            ChangeKind::Added,
            op,
            None,
            ev,
        ));
    }
    for op in removed {
        out.push(simple_change(
            "mutation",
            Category::Infrastructure,
            ChangeKind::Removed,
            op,
            None,
            Vec::new(),
        ));
    }

    // Operations whose effect is not declared.
    let (added, _) = set_diff(&bm.unclassified_operations, &cm.unclassified_operations);
    for op in added {
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc)
                if !tc.is_mutation()
                    && &operation_label(&tc.tool, tc.resource.as_deref()) == op =>
            {
                Some(format!(
                    "{} ran with an undeclared effect ({} operation, {})",
                    tc.tool,
                    tc.operation.label(),
                    tc.status.label()
                ))
            }
            _ => None,
        });
        out.push(simple_change(
            "unclassifiedOperation",
            Category::Infrastructure,
            ChangeKind::Added,
            op,
            None,
            ev,
        ));
    }

    // Resources accessed.
    let (added, _) = set_diff(&bm.resources_accessed, &cm.resources_accessed);
    for r in added {
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc) if tc.resource.as_ref() == Some(r) => {
                Some(format!("{} accessed {r}", tc.tool))
            }
            _ => None,
        });
        out.push(simple_change(
            "resource",
            Category::Infrastructure,
            ChangeKind::Added,
            r,
            None,
            ev,
        ));
    }

    // Privileged operations.
    let (added, _) = set_diff(&bm.privileged_operations, &cm.privileged_operations);
    for op in added {
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc)
                if tc.privileged && &operation_label(&tc.tool, tc.resource.as_deref()) == op =>
            {
                Some(format!(
                    "privileged call {} ({})",
                    tc.tool,
                    tc.status.label()
                ))
            }
            _ => None,
        });
        out.push(simple_change(
            "privilegedOperation",
            Category::Infrastructure,
            ChangeKind::Added,
            op,
            None,
            ev,
        ));
    }

    // Potential and declared permissions.
    for (subject, bs, cs, src_b, src_c) in [
        (
            "potentialPermission",
            &bm.potential_permissions,
            &cm.potential_permissions,
            &baseline.permissions.potential,
            &candidate.permissions.potential,
        ),
        (
            "declaredPermission",
            &bm.declared_permissions,
            &cm.declared_permissions,
            &baseline.permissions.declared,
            &candidate.permissions.declared,
        ),
    ] {
        let (added, removed) = set_diff(bs, cs);
        for k in added {
            let grant = src_c.iter().find(|g| &g.key() == k);
            let detail = grant.and_then(|g| g.path.clone());
            let ev = grant
                .map(|g| {
                    vec![EvidenceRef {
                        side: Side::Candidate,
                        run: None,
                        seq: None,
                        summary: format!(
                            "{} grant{} from {}",
                            g.basis.label(),
                            if g.privileged { " (privileged)" } else { "" },
                            g.source.as_deref().unwrap_or("the trace")
                        ),
                        basis: g.basis,
                    }]
                })
                .unwrap_or_default();
            out.push(simple_change(
                subject,
                Category::Infrastructure,
                ChangeKind::Added,
                k,
                detail,
                ev,
            ));
        }
        for k in removed {
            let basis = src_b
                .iter()
                .find(|g| &g.key() == k)
                .map(|g| g.basis)
                .unwrap_or(Basis::Unknown);
            out.push(simple_change(
                subject,
                Category::Infrastructure,
                ChangeKind::Removed,
                k,
                None,
                vec![EvidenceRef {
                    side: Side::Baseline,
                    run: None,
                    seq: None,
                    summary: "present in the baseline only".into(),
                    basis,
                }],
            ));
        }
    }

    // Destinations.
    let bd: BTreeSet<String> = bm.destinations.keys().cloned().collect();
    let cd: BTreeSet<String> = cm.destinations.keys().cloned().collect();
    let (added, removed) = set_diff(&bd, &cd);
    for host in added {
        let use_ = cm.destinations.get(host);
        let region = use_
            .and_then(|u| u.region.clone())
            .unwrap_or_else(|| "unresolved region".into());
        let classes = use_
            .map(|u| {
                u.data_classes
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        let ev = find_event(candidate, Side::Candidate, |e| match e {
            Event::ToolCall(tc) if tc.destination.as_ref().is_some_and(|d| &d.host == host) => {
                Some(format!("{} sent data to {host}", tc.tool))
            }
            Event::ModelCall(mc) if mc.destination.as_ref().is_some_and(|d| &d.host == host) => {
                Some(format!("model request to {host}"))
            }
            _ => None,
        });
        let detail = if classes.is_empty() {
            region
        } else {
            format!("{region}; data: {classes}")
        };
        out.push(simple_change(
            "destination",
            Category::DataGovernance,
            ChangeKind::Added,
            host,
            Some(detail),
            ev,
        ));
    }
    for host in removed {
        out.push(simple_change(
            "destination",
            Category::DataGovernance,
            ChangeKind::Removed,
            host,
            None,
            Vec::new(),
        ));
    }

    // Regions, data classes, unresolved destinations, potential flows.
    for (subject, bs, cs) in [
        ("region", &bm.regions, &cm.regions),
        ("dataClass", &bm.data_classes, &cm.data_classes),
        (
            "unresolvedDestination",
            &bm.unresolved_destinations,
            &cm.unresolved_destinations,
        ),
        (
            "potentialDataFlow",
            &bm.potential_data_flows,
            &cm.potential_data_flows,
        ),
    ] {
        let (added, removed) = set_diff(bs, cs);
        for item in added {
            let ev = match subject {
                "region" => find_event(candidate, Side::Candidate, |e| {
                    dest_of(e)
                        .filter(|d| {
                            d.region
                                .as_deref()
                                .is_some_and(|r| r.eq_ignore_ascii_case(item))
                        })
                        .map(|d| format!("data sent to {} in {item}", d.host))
                }),
                "dataClass" => find_event(candidate, Side::Candidate, |e| {
                    dest_of(e)
                        .filter(|d| d.data_classes.contains(item))
                        .map(|d| format!("{item} data sent to {}", d.host))
                }),
                "unresolvedDestination" => find_event(candidate, Side::Candidate, |e| {
                    dest_of(e)
                        .filter(|d| &d.host == item)
                        .map(|d| format!("data sent to {} with no known region", d.host))
                }),
                _ => candidate
                    .data_flows
                    .iter()
                    .find(|f| &f.key() == item)
                    .map(|f| {
                        vec![EvidenceRef {
                            side: Side::Candidate,
                            run: None,
                            seq: None,
                            summary: format!(
                                "potential flow from {}",
                                f.source.as_deref().unwrap_or("the trace")
                            ),
                            basis: Basis::Potential,
                        }]
                    })
                    .unwrap_or_default(),
            };
            out.push(simple_change(
                subject,
                Category::DataGovernance,
                ChangeKind::Added,
                item,
                None,
                ev,
            ));
        }
        for item in removed {
            out.push(simple_change(
                subject,
                Category::DataGovernance,
                ChangeKind::Removed,
                item,
                None,
                Vec::new(),
            ));
        }
    }

    out.sort_by(|a, b| {
        (a.category, &a.subject, a.kind, &a.item).cmp(&(b.category, &b.subject, b.kind, &b.item))
    });
    out
}

fn dest_of(e: &Event) -> Option<&ballast_core::trace::Destination> {
    match e {
        Event::ToolCall(tc) => tc.destination.as_ref(),
        Event::ModelCall(mc) => mc.destination.as_ref(),
    }
}

fn assess(
    baseline: &Trace,
    candidate: &Trace,
    b: &TraceSummary,
    c: &TraceSummary,
) -> EvidenceAssessment {
    let mut issues = Vec::new();
    if baseline.runs.is_empty() {
        issues.push("The baseline trace has no runs.".to_string());
    }
    if candidate.runs.is_empty() {
        issues.push("The candidate trace has no runs.".to_string());
    }
    if baseline.scenario.id != candidate.scenario.id {
        issues.push(format!(
            "The traces are of different scenarios ({} and {}), so differences may come from the scenario rather than the agent.",
            baseline.scenario.id, candidate.scenario.id
        ));
    }
    if baseline.metadata.origin != candidate.metadata.origin {
        issues.push(format!(
            "The baseline is {} and the candidate is {}; compare like with like where possible.",
            baseline.metadata.origin.label(),
            candidate.metadata.origin.label()
        ));
    }
    if b.metrics.runs != c.metrics.runs {
        issues.push(format!(
            "The traces have different numbers of runs ({} and {}); per-run figures are compared.",
            b.metrics.runs, c.metrics.runs
        ));
    }
    EvidenceAssessment {
        baseline_missing: baseline.completeness.missing.clone(),
        candidate_missing: candidate.completeness.missing.clone(),
        issues,
    }
}

fn caveats(baseline: &Trace, candidate: &Trace, catalogue: &Catalogue) -> Vec<String> {
    let mut out = Vec::new();
    let simulated = |t: &Trace| matches!(t.metadata.origin, Origin::Simulated | Origin::Replayed);
    match (simulated(baseline), simulated(candidate)) {
        (true, true) => out.push(
            "Both traces are simulated: no real model or tool was called. The comparison shows the consequences of the recorded or scripted behaviour, not how a live model will behave."
                .to_string(),
        ),
        (true, false) | (false, true) => out.push(
            "One trace is simulated and the other observed. Differences may reflect the simulation rather than the agent."
                .to_string(),
        ),
        (false, false) => {}
    }
    let r = &catalogue.metadata;
    if r.synthetic {
        out.push(format!(
            "Costs are estimated with synthetic prices from the {} catalogue (version {}). They are not any provider's real prices.",
            r.name, r.version
        ));
    } else {
        out.push(format!(
            "Costs are estimated from the {} catalogue (version {}) unless marked as measured.",
            r.name, r.version
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(v: i64) -> Option<Decimal> {
        Some(Decimal::from(v))
    }

    #[test]
    fn delta_with_zero_baseline() {
        let m = delta("x", Category::Behaviour, "x", "u", d(0), d(3));
        assert_eq!(m.absolute, d(3));
        assert_eq!(m.percent, None);
        assert!(m.note.is_some());
        let m = delta("x", Category::Behaviour, "x", "u", d(0), d(0));
        assert_eq!(m.percent, Some(Decimal::ZERO));
    }

    #[test]
    fn delta_percentages() {
        let m = delta("x", Category::Behaviour, "x", "u", d(4), d(12));
        assert_eq!(m.absolute, d(8));
        assert_eq!(m.percent, d(200));
        let m = delta("x", Category::Behaviour, "x", "u", d(10), d(5));
        assert_eq!(m.percent, d(-50));
    }

    #[test]
    fn delta_with_unknowns() {
        let m = delta("x", Category::Behaviour, "x", "u", None, d(1));
        assert_eq!(m.absolute, None);
        assert_eq!(m.percent, None);
        assert_eq!(m.note.as_deref(), Some("baseline value is unknown"));
    }
}
