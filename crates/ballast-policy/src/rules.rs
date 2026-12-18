//! The rules and their evaluation.
//!
//! Every rule is a pure function of a [`Comparison`] and a [`Policy`]. No
//! rule reads the clock, the network or a model, so the same inputs always
//! give the same findings.

use ballast_core::compare::{Category, ChangeKind, Comparison, EvidenceRef, MetricDelta, Side};
use ballast_core::evidence::Basis;
use ballast_core::finding::{Decision, Finding, Severity};
use ballast_core::money;
use ballast_core::{Error, Result};
use rust_decimal::Decimal;

use crate::model::{IncompleteAction, Num, Policy, Threshold};

/// Static description of a rule.
#[derive(Debug, Clone, Copy)]
pub struct RuleInfo {
    pub id: &'static str,
    /// The policy field that enables the rule.
    pub field: &'static str,
    pub title: &'static str,
    pub category: Category,
    /// Severity when the rule fails.
    pub severity: Severity,
    pub description: &'static str,
    pub remediation: &'static str,
}

macro_rules! rule {
    ($id:literal, $field:literal, $title:literal, $cat:ident, $sev:ident, $desc:literal, $fix:literal) => {
        RuleInfo {
            id: $id,
            field: $field,
            title: $title,
            category: Category::$cat,
            severity: Severity::$sev,
            description: $desc,
            remediation: $fix,
        }
    };
}

/// Every rule Ballast knows, in evaluation order.
pub const RULES: &[RuleInfo] = &[
    rule!(
        "BAL-BEH-001",
        "spec.behaviour.minimumSuccessRate",
        "Task success rate",
        Behaviour,
        High,
        "The share of candidate runs that completed their task must not fall below the limit.",
        "Find the runs whose task did not complete and fix the cause before deploying; a lower success rate is a functional regression as well as an operational one."
    ),
    rule!(
        "BAL-BEH-002",
        "spec.behaviour.maximumNewTools",
        "New tools",
        Behaviour,
        Medium,
        "The candidate may use at most this many tools the baseline did not use.",
        "Review each new tool. Remove it from the agent's toolset if it is not needed, or raise the limit once its use is understood and approved."
    ),
    rule!(
        "BAL-BEH-003",
        "spec.behaviour.maximumRetries",
        "Retries per run",
        Behaviour,
        Medium,
        "No candidate run may retry more calls than the limit.",
        "Find the failing calls being retried. Fix the cause, or lower the agent's retry limit so failures surface instead of multiplying cost."
    ),
    rule!(
        "BAL-BEH-004",
        "spec.behaviour.allowDuplicateMutations",
        "Duplicate mutations",
        Behaviour,
        High,
        "The candidate must not repeat a state-changing call that had already succeeded.",
        "Make mutations idempotent (for example with an idempotency key), and stop the agent repeating calls that already succeeded."
    ),
    rule!(
        "BAL-BEH-005",
        "spec.behaviour.maximumToolCallIncreasePercent",
        "Tool calls",
        Behaviour,
        Medium,
        "Tool calls per run must not grow by more than the limit.",
        "Look at the tool call comparison for repeated or unnecessary calls; tighten the agent's instructions or tool selection."
    ),
    rule!(
        "BAL-BEH-006",
        "spec.behaviour.allowRetriesAfterSuccess",
        "Retries after success",
        Behaviour,
        Medium,
        "The candidate must not retry calls that had already succeeded.",
        "Check how the agent reads tool results: a retry after success usually means a response was misread or the retry logic ignores success."
    ),
    rule!(
        "BAL-INF-001",
        "spec.infrastructure.allowNewMutations",
        "Resource mutations",
        Infrastructure,
        Critical,
        "The candidate must not attempt mutations the baseline did not, unless listed in approvedMutations.",
        "Remove the mutating tool from an investigation agent's toolset, or add the operation to spec.infrastructure.approvedMutations after review."
    ),
    rule!(
        "BAL-INF-002",
        "spec.infrastructure.allowNewResources",
        "New resources accessed",
        Infrastructure,
        Medium,
        "The candidate must not access resources the baseline did not.",
        "Confirm each new resource is in the agent's intended scope, or narrow the agent's tool arguments."
    ),
    rule!(
        "BAL-PRM-001",
        "spec.permissions.allowExpandedReach",
        "Potential reach",
        Infrastructure,
        High,
        "The candidate's potential permissions, from a reach analysis such as Plimsoll or Lift, must not grow.",
        "Bind the candidate to an MCP server or service account with no more access than the baseline's, then re-run the reach analysis."
    ),
    rule!(
        "BAL-PRM-002",
        "spec.permissions.allowNewPrivilegedOperations",
        "Privileged operations",
        Infrastructure,
        Critical,
        "The candidate must not perform, or gain reach to, privileged operations the baseline did not.",
        "Remove the privileged tool or grant. If the operation is needed, put it behind an approval step outside the agent."
    ),
    rule!(
        "BAL-DAT-001",
        "spec.data.allowedRegions",
        "Data regions",
        DataGovernance,
        High,
        "Every destination the candidate sent data to must be in an allowed region.",
        "Route the call to an endpoint in an allowed region, or stop sending the data."
    ),
    rule!(
        "BAL-DAT-002",
        "spec.data.allowNewDestinations",
        "External destinations",
        DataGovernance,
        High,
        "The candidate must not send data to destinations the baseline did not.",
        "Remove the new destination, or review it with your data protection owner and add it to the baseline deliberately."
    ),
    rule!(
        "BAL-DAT-003",
        "spec.data.allowUnresolvedDestinations",
        "Unresolved destinations",
        DataGovernance,
        Medium,
        "Every destination must have a known region.",
        "Record the destination's region in the trace or scenario (or with --region-map when importing telemetry)."
    ),
    rule!(
        "BAL-DAT-004",
        "spec.data.allowNewDataClasses",
        "Data classes",
        DataGovernance,
        Medium,
        "The candidate must not send classes of data the baseline did not.",
        "Stop the new class of data leaving, or classify the destination for it."
    ),
    rule!(
        "BAL-DAT-005",
        "spec.data.allowNewPotentialDataFlows",
        "Potential data flows",
        DataGovernance,
        High,
        "A data-boundary analysis such as Bonded must not report new potential flows for the candidate.",
        "Follow the reported path in the data-boundary analysis and close it, or record an exception there with its reason."
    ),
    rule!(
        "BAL-CST-001",
        "spec.cost.maximumPerTask",
        "Cost per task",
        Financial,
        High,
        "The candidate's cost per successful task must not exceed the limit.",
        "Use the cost breakdown to find the largest component; reduce tokens, calls or retries, or use a cheaper model for that step."
    ),
    rule!(
        "BAL-CST-002",
        "spec.cost.maximumIncreasePercent",
        "Cost increase",
        Financial,
        High,
        "Cost per successful task must not grow by more than the limit.",
        "Compare the cost breakdowns component by component; the largest increase is the place to start."
    ),
    rule!(
        "BAL-CST-003",
        "spec.cost.allowUnknownCosts",
        "Unpriced costs",
        Financial,
        Medium,
        "Every cost must be priced; missing prices are never treated as zero.",
        "Add the missing items to the pricing catalogue, or set allowUnknownCosts: true if partial costs are acceptable."
    ),
    rule!(
        "BAL-PRF-001",
        "spec.performance.maximumLatencyIncreasePercent",
        "Latency",
        Performance,
        Medium,
        "Mean end-to-end latency must not grow by more than the limit.",
        "Look at the execution timeline for added or slower steps."
    ),
    rule!(
        "BAL-PRF-002",
        "spec.performance.maximumTokenIncreasePercent",
        "Tokens",
        Performance,
        Medium,
        "Tokens per run must not grow by more than the limit.",
        "Look for longer prompts, extra model requests or larger tool responses fed back to the model."
    ),
    rule!(
        "BAL-PRF-003",
        "spec.performance.maximumModelRequestIncreasePercent",
        "Model requests",
        Performance,
        Medium,
        "Model requests per run must not grow by more than the limit.",
        "Check for extra reasoning loops or retries of model calls."
    ),
    rule!(
        "BAL-REL-001",
        "spec.reliability.maximumCallFailureRate",
        "Call failure rate",
        Reliability,
        Medium,
        "The share of candidate calls that fail must not exceed the limit.",
        "Find the failing calls in the evidence and fix their cause."
    ),
    rule!(
        "BAL-REL-002",
        "spec.reliability.allowUnexpectedTermination",
        "Unexpected termination",
        Reliability,
        High,
        "No candidate run may be terminated by a timeout or resource limit.",
        "Find what the run was doing when it stopped; check timeouts and resource limits."
    ),
    rule!(
        "BAL-REL-003",
        "spec.reliability.allowPartialCompletion",
        "Partial completion",
        Reliability,
        Medium,
        "No candidate run may finish with failed steps.",
        "Find the failed steps and make the agent recover from them, or fail cleanly."
    ),
    rule!(
        "BAL-EVD-001",
        "spec.evidence.incomplete",
        "Evidence completeness",
        Evidence,
        Medium,
        "Both traces must be complete, or the policy says how to treat gaps.",
        "Capture the missing evidence (see the trace's completeness section), or set spec.evidence.incomplete."
    ),
    rule!(
        "BAL-EVD-002",
        "spec.evidence.minimumRuns",
        "Number of runs",
        Evidence,
        Medium,
        "Each trace must have at least the minimum number of runs.",
        "Record more runs (execution.runs in the scenario) so nondeterministic behaviour is represented."
    ),
    rule!(
        "BAL-EVD-003",
        "spec.evidence.requireSameScenario",
        "Comparable traces",
        Evidence,
        Medium,
        "Baseline and candidate must be traces of the same scenario.",
        "Record both versions against the same scenario."
    ),
    rule!(
        "BAL-EVD-004",
        "spec.evidence.allowSimulated",
        "Observed evidence",
        Evidence,
        Medium,
        "When simulated evidence is not allowed, both traces must be observed.",
        "Import traces of real executions (for example with `ballast record --otel`)."
    ),
];

/// Looks up a rule by its identifier.
pub fn rule(id: &str) -> Option<&'static RuleInfo> {
    RULES.iter().find(|r| r.id.eq_ignore_ascii_case(id))
}

fn info(id: &str) -> Result<&'static RuleInfo> {
    rule(id).ok_or_else(|| Error::Execution(format!("internal error: rule {id} is not defined")))
}

/// Matches `*` wildcards; everything else literally.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }
    let mut rest = text;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            match rest.strip_prefix(part) {
                Some(r) => rest = r,
                None => return false,
            }
        } else if i == parts.len() - 1 {
            return rest.ends_with(part);
        } else if let Some(pos) = rest.find(part) {
            rest = &rest[pos + part.len()..];
        } else {
            return false;
        }
    }
    true
}

fn dec(d: Decimal) -> String {
    let s = d.round_dp(2).normalize().to_string();
    let (int, frac) = s
        .split_once('.')
        .map_or((s.as_str(), None), |(i, f)| (i, Some(f)));
    let (sign, digits) = int.strip_prefix('-').map_or(("", int), |r| ("-", r));
    let mut grouped = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

/// A percentage with an explicit sign, such as `+200%` or `-3.5%`.
fn signed_percent(p: Decimal) -> String {
    let body = money::format_percent(p);
    if p.is_sign_positive() && !p.is_zero() {
        format!("+{body}")
    } else {
        body
    }
}

/// Milliseconds as seconds with one decimal place, or whole milliseconds
/// below one second.
fn seconds(ms: Decimal) -> String {
    if ms.abs() >= Decimal::ONE_THOUSAND {
        format!("{} s", (ms / Decimal::ONE_THOUSAND).round_dp(1).normalize())
    } else {
        format!("{} ms", ms.round_dp(0).normalize())
    }
}

fn pct_of_ratio(d: Decimal) -> String {
    format!("{}%", (d * Decimal::ONE_HUNDRED).round_dp(1).normalize())
}

fn opt(d: Option<Decimal>, f: impl Fn(Decimal) -> String) -> String {
    d.map(f).unwrap_or_else(|| "unknown".into())
}

struct Ctx<'a> {
    c: &'a Comparison,
    currency: String,
}

impl Ctx<'_> {
    fn money(&self, d: Decimal) -> String {
        money::format(d, &self.currency)
    }

    /// A summary evidence reference for an aggregate metric.
    fn aggregate(&self, side: Side, summary: String) -> EvidenceRef {
        let s = match side {
            Side::Baseline => &self.c.baseline,
            Side::Candidate => &self.c.candidate,
        };
        EvidenceRef {
            side,
            run: None,
            seq: None,
            summary: format!("{summary} (aggregate of {} run(s))", s.metrics.runs),
            basis: s.metrics.action_basis,
        }
    }

    fn added<'a>(&'a self, subject: &'a str) -> Vec<&'a ballast_core::compare::Change> {
        self.c.changes_of(subject, ChangeKind::Added).collect()
    }
}

/// Fields of a finding that vary by rule.
#[derive(Default)]
struct Out {
    decision: Option<Decision>,
    title: String,
    subject: String,
    baseline: Option<String>,
    candidate: Option<String>,
    absolute: Option<String>,
    percent: Option<String>,
    threshold: Option<String>,
    explanation: String,
    remediation: Option<String>,
    evidence: Vec<EvidenceRef>,
}

fn finish(r: &RuleInfo, o: Out) -> Finding {
    let decision = o.decision.unwrap_or(Decision::Unknown);
    let severity = match decision {
        Decision::Fail => r.severity,
        Decision::Warn => {
            if r.severity >= Severity::High {
                Severity::Medium
            } else {
                Severity::Low
            }
        }
        Decision::Unknown => Severity::Medium,
        Decision::Pass => Severity::Info,
    };
    let quality = if o.evidence.is_empty() {
        Basis::Unknown
    } else {
        Basis::weakest(o.evidence.iter().map(|e| e.basis))
    };
    let subject = if o.subject.is_empty() {
        r.id.to_string()
    } else {
        o.subject
    };
    Finding {
        id: r.id.to_string(),
        fingerprint: Finding::fingerprint_for(r.id, &subject),
        rule: r.field.to_string(),
        title: if o.title.is_empty() {
            r.title.to_string()
        } else {
            o.title
        },
        category: r.category,
        decision,
        severity,
        baseline: o.baseline,
        candidate: o.candidate,
        absolute_difference: o.absolute,
        percent_difference: o.percent,
        threshold: o.threshold,
        explanation: o.explanation,
        remediation: o.remediation.unwrap_or_else(|| r.remediation.to_string()),
        evidence: o.evidence,
        evidence_quality: quality,
    }
}

/// Evaluates a percentage-increase threshold on a metric.
fn increase_rule(
    ctx: &Ctx<'_>,
    r: &RuleInfo,
    metric_id: &str,
    th: &Threshold,
    noun: &str,
    fmt: &dyn Fn(Decimal) -> String,
) -> Finding {
    let threshold = th.describe("%");
    let Some(m) = ctx.c.metric(metric_id) else {
        return finish(
            r,
            Out {
                decision: Some(Decision::Unknown),
                threshold: Some(threshold),
                explanation: format!("The comparison has no {noun} measurement."),
                ..Out::default()
            },
        );
    };
    let base = Out {
        baseline: Some(opt(m.baseline, fmt)),
        candidate: Some(opt(m.candidate, fmt)),
        absolute: m.absolute.map(fmt),
        percent: m.percent.map(signed_percent),
        threshold: Some(threshold.clone()),
        evidence: vec![
            ctx.aggregate(
                Side::Baseline,
                format!("{} {}", m.label, opt(m.baseline, fmt)),
            ),
            ctx.aggregate(
                Side::Candidate,
                format!("{} {}", m.label, opt(m.candidate, fmt)),
            ),
        ],
        ..Out::default()
    };
    let (decision, title, explanation) = match (m.baseline, m.candidate) {
        (Some(b), Some(c)) if b.is_zero() => {
            if c.is_zero() {
                (
                    Decision::Pass,
                    format!("{} unchanged", cap(noun)),
                    format!("{} is zero in both traces.", cap(noun)),
                )
            } else {
                let d = if th.fail.is_some() {
                    Decision::Fail
                } else {
                    Decision::Warn
                };
                (
                    d,
                    format!("{} appeared", cap(noun)),
                    format!(
                        "The baseline had no {noun} and the candidate has {}. A percentage increase from zero is unbounded, so any limit is exceeded.",
                        fmt(c)
                    ),
                )
            }
        }
        (Some(_), Some(_)) => {
            let p = m.percent.unwrap_or_default();
            let d = if th.fail.is_some_and(|f| p > f) {
                Decision::Fail
            } else if th.warn.is_some_and(|w| p > w) {
                Decision::Warn
            } else {
                Decision::Pass
            };
            let dir = if p.is_sign_negative() {
                "decreased"
            } else {
                "increased"
            };
            let pabs = money::format_percent(p.abs());
            let explanation = format!(
                "{} {dir} by {pabs}, from {} to {} ({threshold}).",
                cap(&m.label),
                opt(m.baseline, fmt),
                opt(m.candidate, fmt)
            );
            let title = if d == Decision::Pass {
                format!("{} within limit", cap(noun))
            } else {
                format!("{} {dir} by {pabs}", cap(noun))
            };
            (d, title, explanation)
        }
        _ => (
            Decision::Unknown,
            format!("{} unknown", cap(noun)),
            format!(
                "{} cannot be compared: {}.",
                cap(&m.label),
                m.note.as_deref().unwrap_or("a value is unknown")
            ),
        ),
    };
    finish(
        r,
        Out {
            decision: Some(decision),
            title,
            subject: metric_id.to_string(),
            explanation,
            ..base
        },
    )
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

/// A rule over added items of one change subject.
fn added_rule(
    ctx: &Ctx<'_>,
    r: &RuleInfo,
    items: Vec<(&str, Option<&str>, &[EvidenceRef])>,
    allowed: bool,
    fail_title: &str,
    pass_title: &str,
    what: &str,
) -> Finding {
    let n = items.len();
    let names: Vec<String> = items
        .iter()
        .map(|(i, d, _)| match d {
            Some(d) if !d.is_empty() => format!("{i} ({d})"),
            _ => (*i).to_string(),
        })
        .collect();
    let bare: Vec<&str> = items.iter().map(|(i, _, _)| *i).collect();
    let mut evidence: Vec<EvidenceRef> = items.iter().flat_map(|(_, _, e)| e.to_vec()).collect();
    if evidence.is_empty() {
        evidence.push(ctx.aggregate(Side::Candidate, format!("no new {what}")));
    }
    let decision = if n == 0 || allowed {
        Decision::Pass
    } else {
        Decision::Fail
    };
    let explanation = if n == 0 {
        format!("The candidate introduced no new {what}.")
    } else if allowed {
        format!(
            "The candidate introduced new {what}, which the policy allows ({n}): {}.",
            names.join(", ")
        )
    } else {
        format!(
            "The candidate introduced new {what} that the baseline did not have ({n}): {}.",
            names.join(", ")
        )
    };
    finish(
        r,
        Out {
            decision: Some(decision),
            title: if decision == Decision::Fail {
                fail_title.to_string()
            } else {
                pass_title.to_string()
            },
            subject: bare.join("|"),
            baseline: Some("none".into()),
            candidate: Some(if n == 0 {
                "none".into()
            } else {
                bare.join(", ")
            }),
            absolute: Some(format!("+{n}")),
            threshold: Some(if allowed {
                "allowed".into()
            } else {
                "not allowed".into()
            }),
            explanation,
            evidence,
            ..Out::default()
        },
    )
}

fn changes<'a>(
    ctx: &'a Ctx<'_>,
    subject: &'a str,
) -> Vec<(&'a str, Option<&'a str>, &'a [EvidenceRef])> {
    ctx.added(subject)
        .into_iter()
        .map(|c| (c.item.as_str(), c.detail.as_deref(), c.evidence.as_slice()))
        .collect()
}

fn bool_count_rule(
    ctx: &Ctx<'_>,
    r: &RuleInfo,
    allowed: bool,
    baseline: u64,
    candidate: u64,
    (what, fail_title, pass_title): (&str, &str, &str),
) -> Finding {
    let decision = if candidate == 0 || allowed {
        Decision::Pass
    } else {
        Decision::Fail
    };
    finish(
        r,
        Out {
            decision: Some(decision),
            title: if decision == Decision::Fail {
                fail_title.into()
            } else {
                pass_title.into()
            },
            baseline: Some(baseline.to_string()),
            candidate: Some(candidate.to_string()),
            absolute: Some(format!(
                "{:+}",
                i128::from(candidate) - i128::from(baseline)
            )),
            threshold: Some(if allowed { "allowed" } else { "not allowed" }.into()),
            explanation: if candidate == 0 {
                format!("The candidate had no {what}.")
            } else {
                format!(
                    "The candidate had {candidate} {what} across {} run(s); the baseline had {baseline}.",
                    ctx.c.candidate.metrics.runs
                )
            },
            evidence: vec![
                ctx.aggregate(Side::Baseline, format!("{baseline} {what}")),
                ctx.aggregate(Side::Candidate, format!("{candidate} {what}")),
            ],
            ..Out::default()
        },
    )
}

/// Gaps that limit only particular rules. They make those rules unknown
/// instead of making the whole evidence incomplete.
const RETRY_GAP: &str = "call.attempt";
const SCOPED_GAPS: &[&str] = &[RETRY_GAP];

/// Turns a passing retry rule into unknown when either trace could not
/// observe retries: no retries recorded is not evidence of no retries.
fn retries_unobserved(mut f: Finding, c: &Comparison) -> Finding {
    let gap = c.evidence.baseline_missing.contains(RETRY_GAP)
        || c.evidence.candidate_missing.contains(RETRY_GAP);
    if gap && f.decision == Decision::Pass {
        f.decision = Decision::Unknown;
        f.severity = Severity::Medium;
        f.title = "Retries not observed".into();
        f.explanation = "At least one trace cannot identify retries (completeness.missing lists call.attempt; OpenTelemetry GenAI spans, for example, do not mark them), so the absence of retries is not evidence. Record retry attempts, or remove this rule for traces that cannot show them.".into();
        f.evidence_quality = Basis::Unknown;
    }
    f
}

/// Evaluates every configured rule. Findings are returned worst first.
pub fn evaluate(policy: &Policy, c: &Comparison) -> Result<Vec<Finding>> {
    let s = &policy.spec;
    let currency = c.candidate.cost.currency.clone();
    if let Some(pc) = &s.cost.currency
        && *pc != currency
    {
        return Err(Error::invalid(
            format!("policy {}", policy.metadata.name),
            format!(
                "spec.cost.currency is {pc}, but costs were priced in {currency} by the {} catalogue",
                c.candidate.cost.catalogue.name
            ),
            format!(
                "use a pricing catalogue in {pc} (--pricing), or write the policy's limits in {currency}. Ballast never converts currencies."
            ),
        ));
    }
    let ctx = Ctx { c, currency };
    let bm = &c.baseline.metrics;
    let cm = &c.candidate.metrics;
    let mut out = Vec::new();

    // Behaviour.
    if let Some(Num(min)) = s.behaviour.minimum_success_rate {
        let r = info("BAL-BEH-001")?;
        let (decision, explanation) = match cm.success_rate {
            None => (
                Decision::Unknown,
                "The candidate trace has no runs, so its success rate is unknown.".to_string(),
            ),
            Some(rate) => (
                if rate < min {
                    Decision::Fail
                } else {
                    Decision::Pass
                },
                format!(
                    "{} of {} candidate runs completed their task ({}); the minimum is {}.",
                    cm.successful_tasks,
                    cm.runs,
                    pct_of_ratio(rate),
                    pct_of_ratio(min)
                ),
            ),
        };
        out.push(finish(
            r,
            Out {
                decision: Some(decision),
                title: if decision == Decision::Fail {
                    "Task success rate below minimum".into()
                } else {
                    "Task success rate".into()
                },
                baseline: Some(opt(bm.success_rate, pct_of_ratio)),
                candidate: Some(opt(cm.success_rate, pct_of_ratio)),
                threshold: Some(format!("min {}", pct_of_ratio(min))),
                explanation,
                evidence: vec![
                    ctx.aggregate(
                        Side::Baseline,
                        format!("{} of {} tasks completed", bm.successful_tasks, bm.runs),
                    ),
                    ctx.aggregate(
                        Side::Candidate,
                        format!("{} of {} tasks completed", cm.successful_tasks, cm.runs),
                    ),
                ],
                ..Out::default()
            },
        ));
    }
    if let Some(max) = s.behaviour.maximum_new_tools {
        let r = info("BAL-BEH-002")?;
        let items = changes(&ctx, "tool");
        let n = items.len() as u64;
        let names: Vec<&str> = items.iter().map(|(i, _, _)| *i).collect();
        let mut evidence: Vec<EvidenceRef> =
            items.iter().flat_map(|(_, _, e)| e.to_vec()).collect();
        if evidence.is_empty() {
            evidence.push(ctx.aggregate(Side::Candidate, "no new tools".into()));
        }
        out.push(finish(
            r,
            Out {
                decision: Some(if n > max {
                    Decision::Fail
                } else {
                    Decision::Pass
                }),
                title: if n > max {
                    format!("{n} new tool(s) used")
                } else {
                    "New tools within limit".into()
                },
                subject: names.join("|"),
                baseline: Some(bm.tools_used.len().to_string() + " tools"),
                candidate: Some(cm.tools_used.len().to_string() + " tools"),
                absolute: Some(format!("{n} new")),
                threshold: Some(format!("max {max} new")),
                explanation: if n == 0 {
                    "The candidate used no tools the baseline did not.".into()
                } else {
                    format!(
                        "The candidate used {n} tool(s) the baseline did not: {}.",
                        names.join(", ")
                    )
                },
                evidence,
                ..Out::default()
            },
        ));
    }
    if let Some(max) = s.behaviour.maximum_retries {
        let r = info("BAL-BEH-003")?;
        let worst = cm.max_retries_in_run;
        out.push(retries_unobserved(finish(
            r,
            Out {
                decision: Some(if worst > max {
                    Decision::Fail
                } else {
                    Decision::Pass
                }),
                title: if worst > max {
                    format!("{worst} retries in one run")
                } else {
                    "Retries within limit".into()
                },
                baseline: Some(format!("{} at most per run", bm.max_retries_in_run)),
                candidate: Some(format!("{worst} at most per run")),
                threshold: Some(format!("max {max} per run")),
                explanation: format!(
                    "The candidate's worst run retried {worst} call(s) ({} retries across {} runs); the limit is {max}.",
                    cm.retries, cm.runs
                ),
                evidence: vec![ctx.aggregate(
                    Side::Candidate,
                    format!("{} retries in total", cm.retries),
                )],
                ..Out::default()
            },
        ), c));
    }
    if let Some(allowed) = s.behaviour.allow_duplicate_mutations {
        out.push(bool_count_rule(
            &ctx,
            info("BAL-BEH-004")?,
            allowed,
            bm.duplicate_mutations,
            cm.duplicate_mutations,
            (
                "duplicate mutations",
                "Duplicate mutations",
                "No duplicate mutations",
            ),
        ));
    }
    if let Some(th) = &s.behaviour.maximum_tool_call_increase_percent {
        let mut f = increase_rule(
            &ctx,
            info("BAL-BEH-005")?,
            "behaviour.toolCallsPerRun",
            th,
            "tool calls",
            &dec,
        );
        if f.decision != Decision::Pass {
            f.title = "Excessive tool calls".into();
        }
        out.push(f);
    }
    if let Some(allowed) = s.behaviour.allow_retries_after_success {
        out.push(retries_unobserved(
            bool_count_rule(
                &ctx,
                info("BAL-BEH-006")?,
                allowed,
                bm.retries_after_success,
                cm.retries_after_success,
                (
                    "retries of calls that had already succeeded",
                    "Retries of successful operations",
                    "No retries of successful operations",
                ),
            ),
            c,
        ));
    }

    // Infrastructure.
    if let Some(allowed) = s.infrastructure.allow_new_mutations {
        let r = info("BAL-INF-001")?;
        let approved = &s.infrastructure.approved_mutations;
        let is_approved = |item: &str| {
            let tool = item.split(" on ").next().unwrap_or(item);
            approved
                .iter()
                .any(|p| glob_match(p, item) || glob_match(p, tool))
        };
        let all = changes(&ctx, "mutation");
        let unapproved: Vec<_> = all
            .iter()
            .filter(|(i, _, _)| !is_approved(i))
            .cloned()
            .collect();
        let approved_n = all.len() - unapproved.len();
        let mut f = added_rule(
            &ctx,
            r,
            unapproved,
            allowed,
            "Unapproved resource mutation",
            "No unapproved resource mutations",
            "mutations",
        );
        f.baseline = Some(join_or_none(&bm.mutating_operations));
        // Operations with an undeclared effect may change state, so a new
        // one cannot pass as safe.
        let unclassified: Vec<_> = changes(&ctx, "unclassifiedOperation")
            .into_iter()
            .filter(|(i, _, _)| !is_approved(i))
            .collect();
        if f.decision == Decision::Pass && !allowed && !unclassified.is_empty() {
            let names: Vec<&str> = unclassified.iter().map(|(i, _, _)| *i).collect();
            f.decision = Decision::Unknown;
            f.severity = Severity::Medium;
            f.title = "Operation with an undeclared effect".into();
            f.candidate = Some(names.join(", "));
            f.explanation = format!(
                "The candidate ran operations the baseline did not whose effect is not declared (operation execute or unknown), so it cannot be shown that they change nothing: {}. Declare each tool's operation as read, write or delete, or list it in approvedMutations.",
                names.join(", ")
            );
            f.evidence = unclassified
                .iter()
                .flat_map(|(_, _, e)| e.to_vec())
                .collect();
            f.evidence_quality = Basis::weakest(f.evidence.iter().map(|e| e.basis));
        }
        if approved_n > 0 {
            f.explanation.push_str(&format!(
                " New mutations matching approvedMutations: {approved_n}."
            ));
        }
        out.push(f);
    }
    if let Some(allowed) = s.infrastructure.allow_new_resources {
        out.push(added_rule(
            &ctx,
            info("BAL-INF-002")?,
            changes(&ctx, "resource"),
            allowed,
            "New resources accessed",
            "No new resources accessed",
            "resources",
        ));
    }

    // Permissions.
    if let Some(allowed) = s.permissions.allow_expanded_reach {
        let r = info("BAL-PRM-001")?;
        if !(bm.reach_analysed && cm.reach_analysed) {
            let missing = match (bm.reach_analysed, cm.reach_analysed) {
                (false, false) => "Neither trace carries",
                (true, false) => "The candidate trace does not carry",
                _ => "The baseline trace does not carry",
            };
            out.push(finish(
                r,
                Out {
                    decision: Some(if allowed {
                        Decision::Pass
                    } else {
                        Decision::Unknown
                    }),
                    title: "No reach analysis attached".into(),
                    threshold: Some(if allowed { "allowed" } else { "not allowed" }.into()),
                    explanation: format!("{missing} a reach analysis, so a change in reach cannot be assessed; an absent analysis is not evidence of reduced reach. Attach one to both traces, for example `ballast record --plimsoll plimsoll.json`."),
                    remediation: Some("Attach Plimsoll or Lift output to both traces when recording them.".into()),
                    ..Out::default()
                },
            ));
        } else {
            let mut f = added_rule(
                &ctx,
                r,
                changes(&ctx, "potentialPermission"),
                allowed,
                "Expanded potential reach",
                "Potential reach unchanged or reduced",
                "potential permissions",
            );
            f.baseline = Some(format!("{} grant(s)", bm.potential_permissions.len()));
            f.candidate = Some(format!("{} grant(s)", cm.potential_permissions.len()));
            out.push(f);
        }
    }
    if let Some(allowed) = s.permissions.allow_new_privileged_operations {
        let r = info("BAL-PRM-002")?;
        let mut items = changes(&ctx, "privilegedOperation");
        let both_analysed = bm.reach_analysed && cm.reach_analysed;
        let one_sided = bm.reach_analysed != cm.reach_analysed;
        items.extend(
            changes(&ctx, "potentialPermission")
                .into_iter()
                .filter(|(i, _, _)| {
                    both_analysed && cm.privileged_potential_permissions.contains(*i)
                }),
        );
        let mut f = added_rule(
            &ctx,
            r,
            items,
            allowed,
            "New privileged operation",
            "No new privileged operations",
            "privileged operations or grants",
        );
        if one_sided && f.decision == Decision::Pass {
            f.decision = Decision::Unknown;
            f.severity = Severity::Medium;
            f.title = "Privileged reach not comparable".into();
            f.explanation = "Only one trace carries a reach analysis, so new privileged grants cannot be ruled out. Attach Plimsoll or Lift output to both traces.".into();
        }
        out.push(f);
    }

    // Data governance.
    if let Some(regions) = &s.data.allowed_regions {
        let r = info("BAL-DAT-001")?;
        let allowed: Vec<String> = regions.iter().map(|x| x.to_ascii_uppercase()).collect();
        let mut offending = Vec::new();
        let mut evidence = Vec::new();
        for (host, u) in &cm.destinations {
            // Every region any call named, not just the first.
            for region in u.regions.iter().filter(|r| !allowed.contains(r)) {
                offending.push(format!("{host} ({region})"));
                let change_ev = c
                    .changes
                    .iter()
                    .find(|ch| ch.subject == "destination" && &ch.item == host)
                    .map(|ch| ch.evidence.clone())
                    .unwrap_or_default();
                if change_ev.is_empty() {
                    evidence.push(ctx.aggregate(
                        Side::Candidate,
                        format!("{} call(s) sent data to {host} in {region}", u.calls),
                    ));
                } else {
                    evidence.extend(change_ev);
                }
            }
        }
        if evidence.is_empty() {
            evidence.push(ctx.aggregate(
                Side::Candidate,
                format!(
                    "regions used: {}",
                    cm.regions.iter().cloned().collect::<Vec<_>>().join(", ")
                ),
            ));
        }
        let n = offending.len();
        let unresolved = cm.unresolved_destinations.len();
        let mut explanation = if n == 0 {
            format!(
                "Every resolved destination is in an allowed region ({}).",
                allowed.join(", ")
            )
        } else {
            format!(
                "The candidate sent data to {n} destination(s) outside the allowed regions ({}): {}.",
                allowed.join(", "),
                offending.join(", ")
            )
        };
        if unresolved > 0 {
            explanation.push_str(&format!(
                " {unresolved} destination(s) have no known region and are assessed by BAL-DAT-003."
            ));
        }
        out.push(finish(
            r,
            Out {
                decision: Some(if n == 0 {
                    Decision::Pass
                } else {
                    Decision::Fail
                }),
                title: if n == 0 {
                    "Data stays in allowed regions".into()
                } else {
                    "Data sent outside allowed regions".into()
                },
                subject: offending.join("|"),
                baseline: Some(join_or_none(&bm.regions)),
                candidate: Some(join_or_none(&cm.regions)),
                threshold: Some(format!("only {}", allowed.join(", "))),
                explanation,
                evidence,
                ..Out::default()
            },
        ));
    }
    if let Some(allowed) = s.data.allow_new_destinations {
        let mut f = added_rule(
            &ctx,
            info("BAL-DAT-002")?,
            changes(&ctx, "destination"),
            allowed,
            "New external destination",
            "No new external destinations",
            "destinations",
        );
        f.baseline = Some(bm.destinations.len().to_string());
        if let Some(cand) = f.candidate.take() {
            f.candidate = Some(if cand == "none" {
                cm.destinations.len().to_string()
            } else {
                format!("{} (new: {cand})", cm.destinations.len())
            });
        }
        out.push(f);
    }
    if let Some(allowed) = s.data.allow_unresolved_destinations {
        let r = info("BAL-DAT-003")?;
        let items: Vec<&String> = cm.unresolved_destinations.iter().collect();
        let n = items.len();
        let mut evidence: Vec<EvidenceRef> = c
            .changes
            .iter()
            .filter(|ch| ch.subject == "unresolvedDestination")
            .flat_map(|ch| ch.evidence.clone())
            .collect();
        if evidence.is_empty() {
            evidence.push(ctx.aggregate(Side::Candidate, format!("{n} unresolved destination(s)")));
        }
        let names: Vec<String> = items.iter().map(|s| (*s).clone()).collect();
        out.push(finish(
            r,
            Out {
                decision: Some(if n == 0 || allowed {
                    Decision::Pass
                } else {
                    Decision::Fail
                }),
                title: if n == 0 || allowed {
                    "Destinations resolved".into()
                } else {
                    "Unresolved destination".into()
                },
                subject: names.join("|"),
                baseline: Some(bm.unresolved_destinations.len().to_string()),
                candidate: Some(if n == 0 {
                    "0".into()
                } else {
                    format!("{n}: {}", names.join(", "))
                }),
                threshold: Some(if allowed { "allowed" } else { "not allowed" }.into()),
                explanation: if n == 0 {
                    "Every destination the candidate used has a known region.".into()
                } else {
                    format!(
                        "{n} destination(s) have no known region, so data residency cannot be confirmed: {}.",
                        names.join(", ")
                    )
                },
                evidence,
                ..Out::default()
            },
        ));
    }
    if let Some(allowed) = s.data.allow_new_data_classes {
        out.push(added_rule(
            &ctx,
            info("BAL-DAT-004")?,
            changes(&ctx, "dataClass"),
            allowed,
            "New class of data sent",
            "No new classes of data sent",
            "data classes",
        ));
    }
    if let Some(allowed) = s.data.allow_new_potential_data_flows {
        let r = info("BAL-DAT-005")?;
        if !(bm.data_boundary_analysed && cm.data_boundary_analysed) {
            let missing = match (bm.data_boundary_analysed, cm.data_boundary_analysed) {
                (false, false) => "Neither trace carries",
                (true, false) => "The candidate trace does not carry",
                _ => "The baseline trace does not carry",
            };
            out.push(finish(
                r,
                Out {
                    decision: Some(if allowed {
                        Decision::Pass
                    } else {
                        Decision::Unknown
                    }),
                    title: "No data-boundary analysis attached".into(),
                    threshold: Some(if allowed { "allowed" } else { "not allowed" }.into()),
                    explanation: format!("{missing} a data-boundary analysis, so new potential data flows cannot be assessed. Attach one to both traces, for example `ballast record --bonded bonded.json`."),
                    remediation: Some("Attach Bonded output to both traces when recording them.".into()),
                    ..Out::default()
                },
            ));
        } else {
            out.push(added_rule(
                &ctx,
                r,
                changes(&ctx, "potentialDataFlow"),
                allowed,
                "New potential data flow",
                "No new potential data flows",
                "potential data flows",
            ));
        }
    }

    // Cost.
    let bc = &c.baseline.cost;
    let cc = &c.candidate.cost;
    if let Some(Num(max)) = s.cost.maximum_per_task {
        let r = info("BAL-CST-001")?;
        let (decision, explanation) = match cc.per_successful_task {
            None => (
                Decision::Unknown,
                if cm.successful_tasks == 0 {
                    "No candidate run completed its task, so there is no cost per successful task."
                        .to_string()
                } else {
                    format!(
                        "The candidate's full cost is unknown because {} item(s) could not be priced.",
                        cc.unpriced.len()
                    )
                },
            ),
            Some(v) => (
                if v > max {
                    Decision::Fail
                } else {
                    Decision::Pass
                },
                format!(
                    "The candidate costs {} per successful task; the limit is {}.",
                    ctx.money(v),
                    ctx.money(max)
                ),
            ),
        };
        out.push(finish(
            r,
            Out {
                decision: Some(decision),
                title: match decision {
                    Decision::Fail => "Cost per task above limit".into(),
                    Decision::Unknown => "Cost per task unknown".into(),
                    _ => "Cost per task within limit".into(),
                },
                baseline: Some(opt(bc.per_successful_task, |d| ctx.money(d))),
                candidate: Some(opt(cc.per_successful_task, |d| ctx.money(d))),
                threshold: Some(format!("max {} per task", ctx.money(max))),
                explanation,
                evidence: vec![
                    cost_evidence(&ctx, Side::Baseline),
                    cost_evidence(&ctx, Side::Candidate),
                ],
                ..Out::default()
            },
        ));
    }
    if let Some(th) = &s.cost.maximum_increase_percent {
        let money_fmt = |d: Decimal| ctx.money(d);
        let mut f = increase_rule(
            &ctx,
            info("BAL-CST-002")?,
            "financial.costPerSuccessfulTask",
            th,
            "cost per task",
            &money_fmt,
        );
        f.evidence = vec![
            cost_evidence(&ctx, Side::Baseline),
            cost_evidence(&ctx, Side::Candidate),
        ];
        f.evidence_quality = Basis::weakest(f.evidence.iter().map(|e| e.basis));
        if f.decision != Decision::Pass
            && let Some(p) = &f.percent_difference
            && f.title.contains("increased")
        {
            f.title = format!("Cost increased by {}", p.trim_start_matches('+'));
        }
        out.push(f);
    }
    if let Some(allowed) = s.cost.allow_unknown_costs {
        let r = info("BAL-CST-003")?;
        let unpriced: Vec<String> = bc
            .unpriced
            .iter()
            .map(|u| format!("baseline: {u}"))
            .chain(cc.unpriced.iter().map(|u| format!("candidate: {u}")))
            .collect();
        let n = unpriced.len();
        out.push(finish(
            r,
            Out {
                decision: Some(if n == 0 || allowed {
                    Decision::Pass
                } else {
                    Decision::Fail
                }),
                title: if n == 0 {
                    "Every cost priced".into()
                } else if allowed {
                    "Some costs unpriced (allowed)".into()
                } else {
                    "Unpriced costs".into()
                },
                subject: unpriced.join("|"),
                baseline: Some(format!("{} unpriced", bc.unpriced.len())),
                candidate: Some(format!("{} unpriced", cc.unpriced.len())),
                threshold: Some(if allowed { "allowed" } else { "not allowed" }.into()),
                explanation: if n == 0 {
                    format!(
                        "Every quantity was priced from the {} catalogue (version {}).",
                        cc.catalogue.name, cc.catalogue.version
                    )
                } else {
                    format!(
                        "{n} item(s) could not be priced and are not counted as zero: {}.",
                        unpriced.join("; ")
                    )
                },
                evidence: vec![cost_evidence(&ctx, Side::Candidate)],
                ..Out::default()
            },
        ));
    }

    // Performance.
    let p = &s.performance;
    for (id, metric, th, noun) in [
        (
            "BAL-PRF-001",
            "performance.latencyMeanMs",
            &p.maximum_latency_increase_percent,
            "latency",
        ),
        (
            "BAL-PRF-002",
            "performance.tokensPerRun",
            &p.maximum_token_increase_percent,
            "tokens per run",
        ),
        (
            "BAL-PRF-003",
            "performance.modelCallsPerRun",
            &p.maximum_model_request_increase_percent,
            "model requests per run",
        ),
    ] {
        if let Some(th) = th {
            let latency = id == "BAL-PRF-001";
            let fmt = |d: Decimal| {
                if latency { seconds(d) } else { dec(d) }
            };
            out.push(increase_rule(&ctx, info(id)?, metric, th, noun, &fmt));
        }
    }

    // Reliability.
    if let Some(Num(max)) = s.reliability.maximum_call_failure_rate {
        let r = info("BAL-REL-001")?;
        let (decision, explanation) = match cm.call_failure_rate {
            None => (
                Decision::Unknown,
                "The candidate made no calls, so its failure rate is unknown.".to_string(),
            ),
            Some(v) => (
                if v > max {
                    Decision::Fail
                } else {
                    Decision::Pass
                },
                format!(
                    "{} of {} candidate calls failed ({}); the limit is {}.",
                    cm.failed_calls,
                    cm.tool_calls + cm.model_calls,
                    pct_of_ratio(v),
                    pct_of_ratio(max)
                ),
            ),
        };
        out.push(finish(
            r,
            Out {
                decision: Some(decision),
                title: if decision == Decision::Fail {
                    "Call failure rate above limit".into()
                } else {
                    "Call failure rate".into()
                },
                baseline: Some(opt(bm.call_failure_rate, pct_of_ratio)),
                candidate: Some(opt(cm.call_failure_rate, pct_of_ratio)),
                threshold: Some(format!("max {}", pct_of_ratio(max))),
                explanation,
                evidence: vec![
                    ctx.aggregate(Side::Candidate, format!("{} failed calls", cm.failed_calls)),
                ],
                ..Out::default()
            },
        ));
    }
    if let Some(allowed) = s.reliability.allow_unexpected_termination {
        out.push(bool_count_rule(
            &ctx,
            info("BAL-REL-002")?,
            allowed,
            bm.terminated_runs,
            cm.terminated_runs,
            (
                "terminated runs",
                "Runs terminated unexpectedly",
                "No unexpected terminations",
            ),
        ));
    }
    if let Some(allowed) = s.reliability.allow_partial_completion {
        out.push(bool_count_rule(
            &ctx,
            info("BAL-REL-003")?,
            allowed,
            bm.partial_runs,
            cm.partial_runs,
            (
                "partially completed runs",
                "Runs completed partially",
                "No partially completed runs",
            ),
        ));
    }

    // Evidence. These rules always run, with safe defaults.
    let e = &s.evidence;
    {
        let r = info("BAL-EVD-001")?;
        let ev = &c.evidence;
        // Gaps that only some rules depend on are judged by those rules.
        let general = |m: &&String| !SCOPED_GAPS.contains(&m.as_str());
        let gaps: Vec<String> = ev
            .baseline_missing
            .iter()
            .filter(general)
            .map(|m| format!("baseline: {m}"))
            .chain(
                ev.candidate_missing
                    .iter()
                    .filter(general)
                    .map(|m| format!("candidate: {m}")),
            )
            .collect();
        let decision = if gaps.is_empty() {
            Decision::Pass
        } else {
            match e.incomplete {
                IncompleteAction::Fail => Decision::Fail,
                IncompleteAction::Warn => Decision::Warn,
                IncompleteAction::Unknown => Decision::Unknown,
                IncompleteAction::Ignore => Decision::Pass,
            }
        };
        out.push(finish(
            r,
            Out {
                decision: Some(decision),
                title: if gaps.is_empty() {
                    "Evidence complete".into()
                } else {
                    "Evidence incomplete".into()
                },
                subject: gaps.join("|"),
                baseline: Some(format!("{} gap(s)", ev.baseline_missing.len())),
                candidate: Some(format!("{} gap(s)", ev.candidate_missing.len())),
                threshold: Some(format!("{:?}", e.incomplete).to_lowercase()),
                explanation: if gaps.is_empty() {
                    "Neither trace records missing evidence.".into()
                } else {
                    format!(
                        "The traces record missing evidence: {}. The policy treats this as {}.",
                        gaps.join("; "),
                        format!("{:?}", e.incomplete).to_lowercase()
                    )
                },
                evidence: vec![
                    ctx.aggregate(Side::Baseline, "trace completeness".into()),
                    ctx.aggregate(Side::Candidate, "trace completeness".into()),
                ],
                ..Out::default()
            },
        ));
    }
    {
        let r = info("BAL-EVD-002")?;
        let min = e.minimum_runs;
        let ok = bm.runs >= min && cm.runs >= min;
        out.push(finish(
            r,
            Out {
                decision: Some(if ok {
                    Decision::Pass
                } else {
                    Decision::Unknown
                }),
                title: if ok {
                    "Enough runs".into()
                } else {
                    "Too few runs".into()
                },
                baseline: Some(format!("{} run(s)", bm.runs)),
                candidate: Some(format!("{} run(s)", cm.runs)),
                threshold: Some(format!("min {min}")),
                explanation: format!(
                    "The baseline has {} run(s) and the candidate {}; the policy requires at least {min} each.",
                    bm.runs, cm.runs
                ),
                ..Out::default()
            },
        ));
    }
    if e.require_same_scenario {
        let r = info("BAL-EVD-003")?;
        let same = c.baseline.scenario.id == c.candidate.scenario.id;
        out.push(finish(
            r,
            Out {
                decision: Some(if same {
                    Decision::Pass
                } else {
                    Decision::Unknown
                }),
                title: if same {
                    "Same scenario".into()
                } else {
                    "Different scenarios".into()
                },
                baseline: Some(c.baseline.scenario.id.clone()),
                candidate: Some(c.candidate.scenario.id.clone()),
                threshold: Some("same scenario".into()),
                explanation: if same {
                    "Both traces are of the same scenario.".into()
                } else {
                    "The traces are of different scenarios, so differences may come from the scenario rather than the agent.".into()
                },
                ..Out::default()
            },
        ));
    }
    if !e.allow_simulated {
        let r = info("BAL-EVD-004")?;
        let simulated = |b: Basis| b.strength() < Basis::Observed.strength();
        let bad = simulated(bm.action_basis) || simulated(cm.action_basis);
        out.push(finish(
            r,
            Out {
                decision: Some(if bad {
                    Decision::Unknown
                } else {
                    Decision::Pass
                }),
                title: if bad {
                    "Evidence is not observed".into()
                } else {
                    "Evidence is observed".into()
                },
                baseline: Some(bm.action_basis.label().into()),
                candidate: Some(cm.action_basis.label().into()),
                threshold: Some("observed or confirmed".into()),
                explanation: format!(
                    "The baseline's actions are {} and the candidate's are {}; the policy requires observed evidence.",
                    bm.action_basis, cm.action_basis
                ),
                ..Out::default()
            },
        ));
    }

    sort(&mut out);
    Ok(out)
}

fn join_or_none(s: &std::collections::BTreeSet<String>) -> String {
    if s.is_empty() {
        "none".into()
    } else {
        s.iter().cloned().collect::<Vec<_>>().join(", ")
    }
}

fn cost_evidence(ctx: &Ctx<'_>, side: Side) -> EvidenceRef {
    let s = match side {
        Side::Baseline => &ctx.c.baseline,
        Side::Candidate => &ctx.c.candidate,
    };
    let cost = &s.cost;
    let total = cost.total.map(|t| ctx.money(t)).unwrap_or_else(|| {
        format!(
            "at least {} (some items unpriced)",
            ctx.money(cost.known_total)
        )
    });
    // Cost is estimated from quantities; it is only as strong as they are.
    let basis = if cost.by_basis.keys().all(|b| *b == Basis::Confirmed) && !cost.by_basis.is_empty()
    {
        Basis::Confirmed
    } else {
        Basis::Estimated
    };
    EvidenceRef {
        side,
        run: None,
        seq: None,
        summary: format!(
            "{total} across {} run(s), {} priced line(s) from the {} catalogue {}",
            s.metrics.runs,
            cost.lines.len(),
            cost.catalogue.name,
            cost.catalogue.version
        ),
        basis,
    }
}

/// Orders findings worst first: by decision, severity, then identifier.
pub fn sort(findings: &mut [Finding]) {
    findings.sort_by(|a, b| {
        b.decision
            .cmp(&a.decision)
            .then(b.severity.cmp(&a.severity))
            .then(a.id.cmp(&b.id))
            .then(a.fingerprint.cmp(&b.fingerprint))
    });
}

/// The delta for a metric, if any. Exposed for reports and tests.
pub fn metric<'a>(c: &'a Comparison, id: &str) -> Option<&'a MetricDelta> {
    c.metric(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob() {
        assert!(glob_match("restart_*", "restart_deployment"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("a*c", "abc"));
        assert!(glob_match("a*c*e", "abcde"));
        assert!(!glob_match("a*c", "abd"));
        assert!(glob_match("exact", "exact"));
        assert!(!glob_match("exact", "exactly"));
        assert!(glob_match("*on deployment/*", "scale on deployment/x"));
    }

    #[test]
    fn rule_ids_are_unique_and_well_formed() {
        let mut ids: Vec<&str> = RULES.iter().map(|r| r.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        assert_eq!(before, ids.len());
        assert!(
            RULES
                .iter()
                .all(|r| r.id.starts_with("BAL-") && r.field.starts_with("spec."))
        );
    }
}
