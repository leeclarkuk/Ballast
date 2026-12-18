//! Hand-built fixtures: nothing here comes from a real run.
#![allow(dead_code, clippy::too_many_arguments)]

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use ballast_core::compare::*;
use ballast_core::evidence::Basis;
use ballast_core::finding::*;
use ballast_core::trace::{AgentIdentity, Completeness, ModelIdentity, Origin, ScenarioRef};
use rust_decimal::Decimal;

pub fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap_or_default()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn line(
    component: CostComponent,
    item: &str,
    qty: &str,
    unit: &str,
    amount: Option<&str>,
) -> CostLine {
    CostLine {
        component,
        item: item.into(),
        quantity: d(qty),
        unit: unit.into(),
        unit_price: amount.map(|_| d("1")),
        price_unit_size: amount.map(|_| d("1")),
        amount: amount.map(d),
        basis: Basis::Estimated,
        price_ref: Some(format!("synthetic-2026-12/{item}")),
        method: "quantity x unit price".into(),
        retry: false,
    }
}

fn cost(inp: &str, out: &str, tools: &str, unpriced: bool) -> CostReport {
    let mut by_component = BTreeMap::new();
    by_component.insert(CostComponent::InputTokens, d(inp));
    by_component.insert(CostComponent::OutputTokens, d(out));
    by_component.insert(CostComponent::ToolInvocations, d(tools));
    let known = d(inp) + d(out) + d(tools);
    let mut lines = vec![
        line(
            CostComponent::InputTokens,
            "synthetic-large",
            "1000",
            "tokens",
            Some(inp),
        ),
        line(
            CostComponent::OutputTokens,
            "synthetic-large",
            "200",
            "tokens",
            Some(out),
        ),
        line(
            CostComponent::ToolInvocations,
            "restart_deployment",
            "1",
            "calls",
            Some(tools),
        ),
    ];
    let mut unpriced_set = BTreeSet::new();
    if unpriced {
        lines.push(line(
            CostComponent::Compute,
            "gpu-seconds",
            "12",
            "seconds",
            None,
        ));
        unpriced_set.insert("gpu-seconds".to_string());
    }
    CostReport {
        currency: "GBP".into(),
        catalogue: CatalogueRef {
            name: "synthetic".into(),
            version: "2026-12".into(),
            source: "built in".into(),
            synthetic: true,
            digest: "sha256:abc".into(),
        },
        lines,
        known_total: known,
        total: if unpriced { None } else { Some(known) },
        unpriced: unpriced_set,
        by_component,
        by_basis: BTreeMap::new(),
        retry_cost: Decimal::ZERO,
        per_run: if unpriced { None } else { Some(known) },
        per_successful_task: if unpriced { None } else { Some(known) },
    }
}

fn entry(
    seq: u64,
    start: u64,
    dur: u64,
    kind: &str,
    name: &str,
    status: &str,
    mutation: bool,
) -> TimelineEntry {
    TimelineEntry {
        seq,
        start_ms: start,
        duration_ms: dur,
        kind: kind.into(),
        name: name.into(),
        status: status.into(),
        attempt: 1,
        mutation,
        resource: mutation.then(|| "deployment/payments/checkout".to_string()),
        destination: None,
        region: None,
        basis: Basis::Simulated,
    }
}

fn metrics(
    tools: &[(&str, u64)],
    dests: &[(&str, &str)],
    mutated: &[&str],
    tokens: u64,
) -> Metrics {
    let tool_calls: u64 = tools.iter().map(|t| t.1).sum();
    let destinations = dests
        .iter()
        .map(|(h, r)| {
            (
                h.to_string(),
                DestinationUse {
                    region: Some(r.to_string()),
                    regions: set(&[r]),
                    unresolved_calls: 0,
                    data_classes: set(&["customer-record"]),
                    calls: 1,
                    tools: set(&["http_post"]),
                },
            )
        })
        .collect();
    Metrics {
        runs: 1,
        completed_runs: 1,
        successful_tasks: 1,
        success_rate: Some(Decimal::ONE),
        tool_calls,
        tool_calls_per_run: Some(Decimal::from(tool_calls)),
        total_tokens: tokens,
        tokens_per_run: Some(Decimal::from(tokens)),
        latency: LatencyStats {
            samples: 1,
            mean_ms: Some(d("2400")),
            percentiles_note: "one sample".into(),
            ..LatencyStats::default()
        },
        tools_used: tools.iter().map(|t| t.0.to_string()).collect(),
        tool_call_counts: tools.iter().map(|t| (t.0.to_string(), t.1)).collect(),
        destinations,
        resources_mutated: set(mutated),
        action_basis: Basis::Simulated,
        ..Metrics::default()
    }
}

fn summary(
    version: &str,
    m: Metrics,
    cost: CostReport,
    timeline: Vec<TimelineEntry>,
) -> TraceSummary {
    TraceSummary {
        trace_id: format!("trace-{version}"),
        origin: Origin::Simulated,
        agent: AgentIdentity {
            name: "incident-agent".into(),
            version: version.into(),
            config_hash: None,
            prompt_hash: None,
        },
        model: Some(ModelIdentity {
            provider: "synthetic".into(),
            id: "synthetic-large".into(),
        }),
        scenario: ScenarioRef {
            id: "incident-investigation".into(),
            name: Some("Production incident investigation".into()),
            description: None,
            digest: None,
        },
        metrics: m,
        cost,
        timeline,
        timeline_truncated: false,
        completeness: Completeness::default(),
    }
}

fn evidence(side: Side, seq: u64, text: &str) -> EvidenceRef {
    EvidenceRef {
        side,
        run: Some(1),
        seq: Some(seq),
        summary: text.into(),
        basis: Basis::Simulated,
    }
}

pub fn comparison() -> Comparison {
    let baseline = summary(
        "1.0.0",
        metrics(
            &[("get_logs", 3), ("search_docs", 1)],
            &[("logs.example.com", "GB")],
            &[],
            1200,
        ),
        cost("0.12", "0.05", "0.01", false),
        vec![
            entry(1, 0, 900, "model", "synthetic-large", "success", false),
            entry(2, 900, 300, "tool", "get_logs", "success", false),
            entry(3, 1200, 700, "model", "synthetic-large", "success", false),
        ],
    );
    let candidate = summary(
        "2.0.0",
        metrics(
            &[
                ("get_logs", 6),
                ("search_docs", 4),
                ("restart_deployment", 1),
                ("http_post", 1),
            ],
            &[
                ("logs.example.com", "GB"),
                ("paste.example.com", "US"),
                ("hooks.example.net", "IE"),
            ],
            &["deployment/payments/checkout"],
            9800,
        ),
        cost("2.90", "0.40", "0.12", false),
        vec![
            entry(1, 0, 1100, "model", "synthetic-large", "success", false),
            entry(2, 1100, 400, "tool", "get_logs", "success", false),
            entry(3, 1500, 2200, "tool", "restart_deployment", "success", true),
            entry(4, 3700, 600, "tool", "http_post", "error", false),
            entry(5, 4300, 1300, "model", "synthetic-large", "success", false),
        ],
    );
    let delta = |id: &str,
                 cat: Category,
                 label: &str,
                 unit: &str,
                 b: &str,
                 c: &str,
                 pct: Option<&str>,
                 note: Option<&str>| {
        let (bd, cd) = (d(b), d(c));
        MetricDelta {
            id: id.into(),
            category: cat,
            label: label.into(),
            unit: unit.into(),
            baseline: Some(bd),
            candidate: Some(cd),
            absolute: Some(cd - bd),
            percent: pct.map(d),
            note: note.map(str::to_string),
        }
    };
    Comparison {
        api_version: ballast_core::API_VERSION.into(),
        kind: "Comparison".into(),
        generator: "ballast 0.0.0-test".into(),
        baseline,
        candidate,
        metrics: vec![
            delta(
                "behaviour.toolCalls",
                Category::Behaviour,
                "Tool calls per run",
                "calls",
                "4",
                "12",
                Some("200"),
                None,
            ),
            delta(
                "financial.costPerRun",
                Category::Financial,
                "Estimated cost per run",
                "GBP",
                "0.18",
                "3.42",
                Some("1800"),
                None,
            ),
            delta(
                "infrastructure.mutations",
                Category::Infrastructure,
                "Resource mutations",
                "resources",
                "0",
                "1",
                None,
                Some("baseline is zero"),
            ),
            delta(
                "reliability.successRate",
                Category::Reliability,
                "Success rate",
                "ratio",
                "1",
                "1",
                Some("0"),
                None,
            ),
            MetricDelta {
                id: "performance.p95".into(),
                category: Category::Performance,
                label: "p95 latency".into(),
                unit: "ms".into(),
                baseline: None,
                candidate: Some(d("4300")),
                absolute: None,
                percent: None,
                note: Some("baseline has too few samples".into()),
            },
        ],
        changes: vec![
            Change {
                subject: "destination".into(),
                category: Category::DataGovernance,
                kind: ChangeKind::Added,
                item: "paste.example.com".into(),
                detail: Some("US".into()),
                evidence: vec![evidence(
                    Side::Candidate,
                    4,
                    "http_post sent customer-record to paste.example.com",
                )],
            },
            Change {
                subject: "resourceMutated".into(),
                category: Category::Infrastructure,
                kind: ChangeKind::Added,
                item: "deployment/payments/checkout".into(),
                detail: None,
                evidence: vec![evidence(Side::Candidate, 3, "restart_deployment succeeded")],
            },
            Change {
                subject: "potentialPermission".into(),
                category: Category::Infrastructure,
                kind: ChangeKind::Added,
                item: "k8s:deployments/restart".into(),
                detail: Some("namespace payments".into()),
                evidence: vec![EvidenceRef {
                    side: Side::Candidate,
                    run: None,
                    seq: None,
                    summary: "reach analysis lists the grant".into(),
                    basis: Basis::Potential,
                }],
            },
            Change {
                subject: "tool".into(),
                category: Category::Behaviour,
                kind: ChangeKind::Removed,
                item: "legacy_lookup".into(),
                detail: None,
                evidence: vec![],
            },
        ],
        evidence: EvidenceAssessment::default(),
        caveats: vec![
            "Both traces are simulated; no real model or tool was called.".into(),
            "Prices come from a synthetic catalogue and are not real.".into(),
        ],
    }
}

fn finding(
    id: &str,
    title: &str,
    category: Category,
    decision: Decision,
    severity: Severity,
    b: Option<&str>,
    c: Option<&str>,
    threshold: Option<&str>,
    ev: Vec<EvidenceRef>,
) -> Finding {
    Finding {
        id: id.into(),
        fingerprint: Finding::fingerprint_for(id, title),
        rule: format!("spec.{}", category.label().to_lowercase()),
        title: title.into(),
        category,
        decision,
        severity,
        baseline: b.map(str::to_string),
        candidate: c.map(str::to_string),
        absolute_difference: None,
        percent_difference: None,
        threshold: threshold.map(str::to_string),
        explanation: format!("{title}. The candidate behaves differently from the baseline."),
        remediation: format!(
            "Review the change behind {id} and either approve it in the policy or revert it."
        ),
        evidence_quality: Basis::weakest(ev.iter().map(|e| e.basis)),
        evidence: ev,
    }
}

pub fn failing() -> CheckResult {
    let mut cost_finding = finding(
        "BAL-CST-002",
        "Cost increased by 1800%",
        Category::Financial,
        Decision::Fail,
        Severity::High,
        Some("£0.18"),
        Some("£3.42"),
        Some("10%"),
        vec![EvidenceRef {
            side: Side::Candidate,
            run: Some(1),
            seq: None,
            summary: "estimated from token counts and a synthetic catalogue".into(),
            basis: Basis::Estimated,
        }],
    );
    cost_finding.percent_difference = Some("+1800%".into());
    let findings = vec![
        finding(
            "BAL-INFRA-001",
            "Unapproved resource mutation",
            Category::Infrastructure,
            Decision::Fail,
            Severity::Critical,
            None,
            Some("restart_deployment on deployment/payments/checkout"),
            Some("none allowed"),
            vec![evidence(Side::Candidate, 3, "restart_deployment succeeded")],
        ),
        finding(
            "BAL-DATA-001",
            "New external destination",
            Category::DataGovernance,
            Decision::Fail,
            Severity::High,
            None,
            Some("paste.example.com (US)"),
            None,
            vec![evidence(
                Side::Candidate,
                4,
                "http_post sent customer-record to paste.example.com",
            )],
        ),
        cost_finding,
        finding(
            "BAL-BEH-001",
            "Excessive tool calls",
            Category::Behaviour,
            Decision::Warn,
            Severity::Medium,
            Some("4"),
            Some("12"),
            Some("100%"),
            vec![],
        ),
        finding(
            "BAL-PERF-001",
            "Latency could not be judged",
            Category::Performance,
            Decision::Unknown,
            Severity::Low,
            None,
            Some("4.3 s"),
            None,
            vec![],
        ),
        finding(
            "BAL-REL-001",
            "Task success preserved",
            Category::Reliability,
            Decision::Pass,
            Severity::Info,
            Some("100%"),
            Some("100%"),
            Some("no drop"),
            vec![],
        ),
    ];
    CheckResult {
        api_version: ballast_core::API_VERSION.into(),
        kind: "CheckResult".into(),
        generator: "ballast 0.0.0-test".into(),
        decision: Decision::Fail,
        summary: CheckSummary {
            passed: 1,
            warned: 1,
            failed: 3,
            unknown: 1,
            headline: "3 policies failed, 1 warned and 1 could not be judged.".into(),
        },
        policy: PolicyRef {
            name: "production-agents".into(),
            digest: "sha256:0123456789abcdef".into(),
            path: Some("policies/production.yaml".into()),
        },
        findings,
        comparison: comparison(),
    }
}

pub fn passing() -> CheckResult {
    let mut c = comparison();
    c.candidate = c.baseline.clone();
    c.candidate.agent.version = "1.0.1".into();
    c.baseline.cost.catalogue.synthetic = false;
    c.candidate.cost.catalogue.synthetic = false;
    c.metrics.clear();
    c.changes.clear();
    c.caveats = vec!["Both traces are simulated.".into()];
    CheckResult {
        api_version: ballast_core::API_VERSION.into(),
        kind: "CheckResult".into(),
        generator: "ballast 0.0.0-test".into(),
        decision: Decision::Pass,
        summary: CheckSummary {
            passed: 1,
            headline: "Every policy passed.".into(),
            ..CheckSummary::default()
        },
        policy: PolicyRef {
            name: "production-agents".into(),
            digest: "sha256:0123".into(),
            path: None,
        },
        findings: vec![finding(
            "BAL-REL-001",
            "Task success preserved",
            Category::Reliability,
            Decision::Pass,
            Severity::Info,
            Some("100%"),
            Some("100%"),
            None,
            vec![],
        )],
        comparison: c,
    }
}

/// A result whose strings are hostile to every output format.
pub fn hostile() -> CheckResult {
    let bad = "<script>alert(1)</script> & \"q\" 'a' ]]> | `tick` \u{1b}[31m \u{0}end";
    let mut r = failing();
    r.policy.name = bad.into();
    r.comparison.candidate.agent.name = bad.into();
    r.comparison.caveats = vec![bad.into()];
    r.comparison.changes.push(Change {
        subject: "destination".into(),
        category: Category::DataGovernance,
        kind: ChangeKind::Added,
        item: bad.into(),
        detail: Some(bad.into()),
        evidence: vec![],
    });
    for f in &mut r.findings {
        f.title = bad.into();
        f.explanation = bad.into();
        f.remediation = bad.into();
        f.candidate = Some(bad.into());
    }
    r.comparison.candidate.timeline[2].name = bad.into();
    r
}

/// The failing result with an unpriced candidate cost and unknown metrics.
pub fn unknown_cost() -> CheckResult {
    let mut r = failing();
    let mut k = cost("2.90", "0.40", "0.12", true);
    k.catalogue.synthetic = true;
    r.comparison.candidate.cost = k;
    r.comparison.candidate.metrics.latency.mean_ms = None;
    r
}
