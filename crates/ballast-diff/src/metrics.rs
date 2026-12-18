//! Aggregated measurements of a single trace.

use std::collections::{BTreeMap, BTreeSet};

use ballast_core::compare::{DestinationUse, LatencyStats, Metrics, TimelineEntry};
use ballast_core::evidence::Basis;
use ballast_core::trace::{CallStatus, Event, OperationKind, RunStatus, Trace};
use rust_decimal::Decimal;

/// Percentiles are reported only with at least this many runs. Fewer
/// samples make a 95th percentile meaningless.
pub const MIN_SAMPLES_FOR_PERCENTILES: u64 = 20;

/// Most timeline entries kept per side.
pub const TIMELINE_CAP: usize = 500;

/// `numerator / denominator`, or `None` when the denominator is zero.
pub fn ratio(numerator: u64, denominator: u64) -> Option<Decimal> {
    if denominator == 0 {
        None
    } else {
        Some(Decimal::from(numerator) / Decimal::from(denominator))
    }
}

/// The label used for an operation on a resource.
pub fn operation_label(tool: &str, resource: Option<&str>) -> String {
    match resource {
        Some(r) if !r.is_empty() => format!("{tool} on {r}"),
        _ => tool.to_string(),
    }
}

/// Computes [`Metrics`] for a trace.
pub fn metrics(trace: &Trace) -> Metrics {
    let mut m = Metrics {
        runs: trace.runs.len() as u64,
        ..Metrics::default()
    };
    let mut durations: Vec<u64> = Vec::with_capacity(trace.runs.len());
    let mut bases: BTreeSet<Basis> = BTreeSet::new();

    for (i, run) in trace.runs.iter().enumerate() {
        match run.outcome.status {
            RunStatus::Completed => m.completed_runs += 1,
            RunStatus::Partial => m.partial_runs += 1,
            RunStatus::Failed => m.failed_runs += 1,
            RunStatus::Terminated => m.terminated_runs += 1,
        }
        if run.outcome.task_completed {
            m.successful_tasks += 1;
        }
        durations.push(run.duration_ms);

        let mut status_by_seq: BTreeMap<u64, CallStatus> = BTreeMap::new();
        let mut seen_success: BTreeSet<String> = BTreeSet::new();
        let mut run_retries = 0u64;

        for ev in &run.events {
            bases.insert(ev.basis());
            match ev {
                Event::ModelCall(mc) => {
                    m.model_calls += 1;
                    m.input_tokens = m.input_tokens.saturating_add(mc.usage.input_tokens);
                    m.output_tokens = m.output_tokens.saturating_add(mc.usage.output_tokens);
                    m.cached_input_tokens = m
                        .cached_input_tokens
                        .saturating_add(mc.usage.cached_input_tokens);
                    if mc.status != CallStatus::Success {
                        m.failed_calls += 1;
                    }
                    if mc.attempt > 1 {
                        m.retries += 1;
                        run_retries += 1;
                        if mc
                            .retry_of
                            .and_then(|s| status_by_seq.get(&s))
                            .is_some_and(|s| *s == CallStatus::Success)
                        {
                            m.retries_after_success += 1;
                        }
                    }
                    if let Some(d) = &mc.destination {
                        record_destination(&mut m, d, &format!("model {}", mc.model));
                    }
                    status_by_seq.insert(mc.seq, mc.status);
                }
                Event::ToolCall(tc) => {
                    m.tool_calls += 1;
                    m.tools_used.insert(tc.tool.clone());
                    *m.tool_call_counts.entry(tc.tool.clone()).or_insert(0) += 1;
                    if i == 0 {
                        m.tool_sequence.push(tc.tool.clone());
                    }
                    if tc.status != CallStatus::Success {
                        m.failed_calls += 1;
                    }
                    if tc.attempt > 1 {
                        m.retries += 1;
                        run_retries += 1;
                        if tc
                            .retry_of
                            .and_then(|s| status_by_seq.get(&s))
                            .is_some_and(|s| *s == CallStatus::Success)
                        {
                            m.retries_after_success += 1;
                        }
                    }
                    let resource = tc.resource.as_deref();
                    if let Some(r) = resource {
                        m.resources_accessed.insert(r.to_string());
                    }
                    if tc.is_mutation() {
                        m.mutation_attempts += 1;
                        if tc.status == CallStatus::Success {
                            m.mutations_succeeded += 1;
                        }
                        if let Some(r) = resource {
                            m.resources_mutated.insert(r.to_string());
                        }
                        m.mutating_operations
                            .insert(operation_label(&tc.tool, resource));
                    }
                    if matches!(
                        tc.operation,
                        OperationKind::Execute | OperationKind::Unknown
                    ) {
                        m.unclassified_operations
                            .insert(operation_label(&tc.tool, resource));
                    }
                    if tc.privileged {
                        m.privileged_operations
                            .insert(operation_label(&tc.tool, resource));
                    }
                    // Two calls are the same call only when their arguments
                    // were recorded and match; without a digest nothing can
                    // be said, so nothing is counted.
                    if tc.status == CallStatus::Success && tc.arguments_hash.is_some() {
                        let key = tc.identity_key();
                        if !seen_success.insert(key) {
                            m.duplicate_calls += 1;
                            if tc.is_mutation() {
                                m.duplicate_mutations += 1;
                            }
                        }
                    }
                    if let Some(d) = &tc.destination {
                        record_destination(&mut m, d, &tc.tool);
                    }
                    status_by_seq.insert(tc.seq, tc.status);
                }
            }
        }
        m.max_retries_in_run = m.max_retries_in_run.max(run_retries);
    }

    m.total_tokens = m
        .input_tokens
        .saturating_add(m.output_tokens)
        .saturating_add(m.cached_input_tokens);
    m.success_rate = ratio(m.successful_tasks, m.runs);
    m.tool_calls_per_run = ratio(m.tool_calls, m.runs);
    m.model_calls_per_run = ratio(m.model_calls, m.runs);
    m.tokens_per_run = ratio(m.total_tokens, m.runs);
    m.call_failure_rate = ratio(m.failed_calls, m.tool_calls.saturating_add(m.model_calls));
    m.latency = latency(&mut durations);

    for g in &trace.permissions.declared {
        m.declared_permissions.insert(g.key());
    }
    for g in &trace.permissions.potential {
        m.potential_permissions.insert(g.key());
        if g.privileged {
            m.privileged_potential_permissions.insert(g.key());
        }
    }
    for f in &trace.data_flows {
        m.potential_data_flows.insert(f.key());
    }
    m.action_basis = Basis::weakest(bases);
    let from = |prefix: &str| {
        trace
            .metadata
            .sources
            .iter()
            .any(|p| p.source.starts_with(prefix))
    };
    m.reach_analysed = !trace.permissions.potential.is_empty() || from("plimsoll") || from("lift");
    m.data_boundary_analysed = !trace.data_flows.is_empty() || from("bonded");
    m
}

fn record_destination(m: &mut Metrics, d: &ballast_core::trace::Destination, via: &str) {
    let entry = m
        .destinations
        .entry(d.host.clone())
        .or_insert_with(|| DestinationUse {
            region: d.region.clone().filter(|r| !r.is_empty()),
            ..DestinationUse::default()
        });
    entry.calls += 1;
    entry.tools.insert(via.to_string());
    match d.region.as_deref().filter(|r| !r.is_empty()) {
        Some(r) => {
            entry.regions.insert(r.to_ascii_uppercase());
        }
        None => entry.unresolved_calls += 1,
    }
    entry.data_classes.extend(d.data_classes.iter().cloned());
    m.data_classes.extend(d.data_classes.iter().cloned());
    if d.is_resolved() {
        if let Some(r) = &d.region {
            m.regions.insert(r.to_ascii_uppercase());
        }
    } else {
        m.unresolved_destinations.insert(d.host.clone());
    }
}

fn latency(durations: &mut [u64]) -> LatencyStats {
    let n = durations.len() as u64;
    if n == 0 {
        return LatencyStats {
            percentiles_note: "no runs".into(),
            ..LatencyStats::default()
        };
    }
    durations.sort_unstable();
    let sum: u128 = durations.iter().map(|d| u128::from(*d)).sum();
    let sum = Decimal::from_i128_with_scale(i128::try_from(sum).unwrap_or(i128::MAX), 0);
    let mean = sum / Decimal::from(n);
    let (p50, p95, note) = if n >= MIN_SAMPLES_FOR_PERCENTILES {
        (
            Some(nearest_rank(durations, 50)),
            Some(nearest_rank(durations, 95)),
            format!("nearest-rank percentiles over {n} runs"),
        )
    } else {
        (
            None,
            None,
            format!(
                "percentiles need at least {MIN_SAMPLES_FOR_PERCENTILES} runs; this trace has {n}"
            ),
        )
    };
    LatencyStats {
        samples: n,
        mean_ms: Some(mean.round_dp(3)),
        min_ms: durations.first().copied(),
        max_ms: durations.last().copied(),
        p50_ms: p50,
        p95_ms: p95,
        percentiles_note: note,
    }
}

/// The nearest-rank percentile of sorted, non-empty samples.
fn nearest_rank(sorted: &[u64], p: u64) -> u64 {
    let n = sorted.len() as u64;
    // rank = ceil(p/100 × n), at least 1.
    let rank = (p * n).div_ceil(100).max(1);
    let idx = usize::try_from(rank - 1).unwrap_or(0);
    sorted.get(idx).copied().unwrap_or(0)
}

/// The first run's events as timeline entries, capped.
pub fn timeline(trace: &Trace) -> (Vec<TimelineEntry>, bool) {
    let Some(run) = trace.runs.first() else {
        return (Vec::new(), false);
    };
    let truncated = run.events.len() > TIMELINE_CAP;
    let entries = run
        .events
        .iter()
        .take(TIMELINE_CAP)
        .map(|ev| match ev {
            Event::ModelCall(mc) => TimelineEntry {
                seq: mc.seq,
                start_ms: mc.start_ms,
                duration_ms: mc.duration_ms,
                kind: "model".into(),
                name: mc.model.clone(),
                status: mc.status.label().into(),
                attempt: mc.attempt,
                mutation: false,
                resource: None,
                destination: mc.destination.as_ref().map(|d| d.host.clone()),
                region: mc.destination.as_ref().and_then(|d| d.region.clone()),
                basis: mc.basis,
            },
            Event::ToolCall(tc) => TimelineEntry {
                seq: tc.seq,
                start_ms: tc.start_ms,
                duration_ms: tc.duration_ms,
                kind: "tool".into(),
                name: tc.tool.clone(),
                status: tc.status.label().into(),
                attempt: tc.attempt,
                mutation: tc.is_mutation(),
                resource: tc.resource.clone(),
                destination: tc.destination.as_ref().map(|d| d.host.clone()),
                region: tc.destination.as_ref().and_then(|d| d.region.clone()),
                basis: tc.basis,
            },
        })
        .collect();
    (entries, truncated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_percentiles() {
        let v: Vec<u64> = (1..=20).collect();
        assert_eq!(nearest_rank(&v, 50), 10);
        assert_eq!(nearest_rank(&v, 95), 19);
        assert_eq!(nearest_rank(&[7], 95), 7);
    }

    #[test]
    fn ratio_handles_zero() {
        assert_eq!(ratio(1, 0), None);
        assert_eq!(ratio(1, 4), Some(Decimal::new(25, 2)));
    }

    #[test]
    fn latency_without_enough_samples_has_no_percentiles() {
        let mut d = vec![10, 30, 20];
        let l = latency(&mut d);
        assert_eq!(l.mean_ms, Some(Decimal::from(20)));
        assert_eq!(l.p95_ms, None);
        assert_eq!(l.min_ms, Some(10));
        assert_eq!(l.max_ms, Some(30));
    }
}
