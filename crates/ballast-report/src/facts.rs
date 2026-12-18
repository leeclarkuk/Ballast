//! Facts every human-readable renderer shows, extracted once so the terminal,
//! Markdown and HTML reports print identical numbers.

use std::collections::BTreeSet;

use ballast_core::compare::{
    Change, ChangeKind, Comparison, CostComponent, CostReport, EvidenceRef, Metrics, TraceSummary,
};
use ballast_core::evidence::Basis;
use ballast_core::finding::{CheckResult, Decision, Finding};
use ballast_core::money;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::RenderOptions;

pub(crate) const UNKNOWN: &str = "unknown";

/// One row of a baseline-versus-candidate table.
#[derive(Debug, Clone)]
pub(crate) struct Row {
    pub label: String,
    pub baseline: String,
    pub candidate: String,
}

/// One metric difference, formatted for display.
#[derive(Debug, Clone)]
pub(crate) struct DeltaRow {
    pub label: String,
    pub baseline: String,
    pub candidate: String,
    pub absolute: String,
    pub percent: String,
    pub note: String,
    /// Whether the value differs, or cannot be compared.
    pub changed: bool,
}

/// Counts of findings by decision.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Counts {
    pub pass: usize,
    pub warn: usize,
    pub unknown: usize,
    pub fail: usize,
    /// Whether any rule other than the evidence rules was evaluated.
    pub operational: bool,
}

pub(crate) fn counts(result: &CheckResult) -> Counts {
    let mut c = Counts::default();
    for f in &result.findings {
        c.operational |= !f.id.starts_with("BAL-EVD-");
        match f.decision {
            Decision::Pass => c.pass += 1,
            Decision::Warn => c.warn += 1,
            Decision::Unknown => c.unknown += 1,
            Decision::Fail => c.fail += 1,
        }
    }
    c
}

/// The overall decision as a headline.
pub(crate) fn decision_headline(d: Decision) -> &'static str {
    match d {
        Decision::Fail => "DEPLOYMENT BLOCKED",
        Decision::Unknown => "INSUFFICIENT EVIDENCE",
        Decision::Warn => "DEPLOYMENT ALLOWED WITH WARNINGS",
        Decision::Pass => "DEPLOYMENT ALLOWED",
    }
}

/// The overall decision as a sentence-case phrase.
pub(crate) fn decision_phrase(d: Decision) -> &'static str {
    match d {
        Decision::Fail => "Deployment blocked",
        Decision::Unknown => "Insufficient evidence",
        Decision::Warn => "Deployment allowed with warnings",
        Decision::Pass => "Deployment allowed",
    }
}

/// Findings worst first: by decision, then severity. Stable otherwise.
pub(crate) fn sorted_findings(result: &CheckResult) -> Vec<&Finding> {
    let mut v: Vec<&Finding> = result.findings.iter().collect();
    v.sort_by_key(|f| std::cmp::Reverse((f.decision, f.severity)));
    v
}

pub(crate) fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The report title: the option, else the scenario's name, else its id.
pub(crate) fn title(c: &Comparison, opts: &RenderOptions) -> String {
    opts.title
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .or_else(|| c.candidate.scenario.name.clone())
        .unwrap_or_else(|| c.candidate.scenario.id.clone())
}

// ---------------------------------------------------------------- numbers

/// A decimal to at most one decimal place, without trailing zeros.
pub(crate) fn dec(d: Decimal) -> String {
    group_thousands(
        &d.round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero)
            .normalize()
            .to_string(),
    )
}

/// Inserts thousands separators into the integer part of a plain decimal
/// string: `1661100` becomes `1,661,100`.
pub(crate) fn group_thousands(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map_or(("", s), |r| ("-", r));
    let (int, frac) = rest
        .split_once('.')
        .map_or((rest, None), |(i, f)| (i, Some(f)));
    if int.len() <= 3 || !int.bytes().all(|b| b.is_ascii_digit()) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + int.len() / 3);
    for (i, ch) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    match frac {
        Some(f) => format!("{sign}{out}.{f}"),
        None => format!("{sign}{out}"),
    }
}

fn millis(d: Decimal) -> String {
    if d.abs() >= Decimal::from(1000) {
        format!("{} s", dec(d / Decimal::from(1000)))
    } else {
        format!("{} ms", dec(d))
    }
}

pub(crate) fn money_opt(d: Option<Decimal>, currency: &str) -> String {
    d.map_or_else(|| UNKNOWN.to_string(), |d| money::format(d, currency))
}

fn is_currency(unit: &str) -> bool {
    unit.len() == 3 && unit.bytes().all(|b| b.is_ascii_uppercase())
}

fn with_unit(unit: &str, v: Decimal) -> String {
    if is_currency(unit) {
        money::format(v, unit)
    } else {
        match unit {
            "ms" => millis(v),
            "ratio" => money::format_percent(v * Decimal::from(100)),
            "" => dec(v),
            u => format!("{} {u}", dec(v)),
        }
    }
}

fn signed(v: Decimal, text: String) -> String {
    if v > Decimal::ZERO {
        format!("+{text}")
    } else {
        text
    }
}

/// A rate held as a ratio, shown as a percentage.
fn rate(m: &Metrics) -> String {
    m.success_rate.map_or_else(
        || UNKNOWN.to_string(),
        |r| money::format_percent(r * Decimal::from(100)),
    )
}

/// A per-run figure: the per-run mean when there are several runs, the total
/// when there is one.
fn per_run(m: &Metrics, total: u64, mean: Option<Decimal>) -> Option<Decimal> {
    match m.runs {
        0 => None,
        1 => Some(Decimal::from(total)),
        _ => mean,
    }
}

fn usage_missing(t: &TraceSummary) -> bool {
    t.completeness.missing.iter().any(|m| m.contains("usage"))
}

// ---------------------------------------------------------- headline table

/// The agent version row, shown above the headline table.
pub(crate) fn version_row(c: &Comparison) -> Row {
    Row {
        label: "Agent version".into(),
        baseline: c.baseline.agent.version.clone(),
        candidate: c.candidate.agent.version.clone(),
    }
}

fn task_completed(t: &TraceSummary) -> String {
    let m = &t.metrics;
    match (m.runs, m.success_rate) {
        (0, _) | (_, None) => UNKNOWN.to_string(),
        (1, Some(r)) if r == Decimal::ONE => "Yes".into(),
        (1, Some(_)) => "No".into(),
        (n, Some(_)) => format!("{} of {n} runs", m.successful_tasks),
    }
}

/// The headline rows: task completion, tool calls, destinations, mutations,
/// cost, tokens and latency. Counts are per run when either side has more
/// than one run.
pub(crate) fn headline_rows(c: &Comparison) -> Vec<Row> {
    let (b, k) = (&c.baseline, &c.candidate);
    let several = b.metrics.runs > 1 || k.metrics.runs > 1;
    let suffix = if several { " (per run)" } else { "" };
    let count = |d: Option<Decimal>| d.map_or_else(|| UNKNOWN.to_string(), dec);

    let tool_calls = |t: &TraceSummary| {
        count(per_run(
            &t.metrics,
            t.metrics.tool_calls,
            t.metrics.tool_calls_per_run,
        ))
    };
    let cost = |t: &TraceSummary| {
        let d = if t.metrics.runs > 1 {
            t.cost.per_run
        } else {
            t.cost.total
        };
        money_opt(d, &t.cost.currency)
    };
    let tokens = |t: &TraceSummary| {
        if usage_missing(t) && t.metrics.total_tokens == 0 {
            UNKNOWN.to_string()
        } else {
            count(per_run(
                &t.metrics,
                t.metrics.total_tokens,
                t.metrics.tokens_per_run,
            ))
        }
    };
    let latency = |t: &TraceSummary| {
        t.metrics
            .latency
            .mean_ms
            .map_or_else(|| UNKNOWN.to_string(), millis)
    };
    let row = |label: &str, f: &dyn Fn(&TraceSummary) -> String| Row {
        label: label.to_string(),
        baseline: f(b),
        candidate: f(k),
    };

    vec![
        row("Task completed", &task_completed),
        row(&format!("Tool calls{suffix}"), &tool_calls),
        row("External destinations", &|t| {
            t.metrics.destinations.len().to_string()
        }),
        row("Resource mutations", &|t| {
            t.metrics.resources_mutated.len().to_string()
        }),
        row(&format!("Estimated cost{suffix}"), &cost),
        row(&format!("Tokens{suffix}"), &tokens),
        row(&format!("Latency{suffix}"), &latency),
    ]
}

// ------------------------------------------------------------ differences

pub(crate) fn delta_rows(c: &Comparison) -> Vec<DeltaRow> {
    c.metrics
        .iter()
        .map(|m| {
            let value = |v: Option<Decimal>| {
                v.map_or_else(|| UNKNOWN.to_string(), |v| with_unit(&m.unit, v))
            };
            DeltaRow {
                label: m.label.clone(),
                baseline: value(m.baseline),
                candidate: value(m.candidate),
                absolute: m
                    .absolute
                    .map_or_else(|| UNKNOWN.to_string(), |a| signed(a, with_unit(&m.unit, a))),
                percent: m
                    .percent
                    .map(|p| signed(p, money::format_percent(p)))
                    .unwrap_or_default(),
                note: m.note.clone().unwrap_or_default(),
                changed: m.absolute != Some(Decimal::ZERO),
            }
        })
        .collect()
}

impl DeltaRow {
    /// The change as one phrase, such as `+8 (+200%)` or `+3 (baseline is zero)`.
    pub(crate) fn change_text(&self) -> String {
        match (self.percent.is_empty(), self.note.is_empty()) {
            (false, _) => format!("{} ({})", self.absolute, self.percent),
            (true, false) => format!("{} ({})", self.absolute, self.note),
            (true, true) => self.absolute.clone(),
        }
    }
}

fn subject_label(subject: &str) -> String {
    match subject {
        "dataClass" => "data class".into(),
        "resourceMutated" => "mutated resource".into(),
        "potentialPermission" => "potential permission".into(),
        "declaredPermission" => "declared permission".into(),
        "privilegedOperation" => "privileged operation".into(),
        other => other.to_string(),
    }
}

pub(crate) fn kind_word(k: ChangeKind) -> &'static str {
    match k {
        ChangeKind::Added => "added",
        ChangeKind::Removed => "removed",
        ChangeKind::Changed => "changed",
    }
}

/// A set change as one line, such as `added destination: paste.example.com (US)`.
pub(crate) fn change_line(ch: &Change) -> String {
    let mut s = format!(
        "{} {}: {}",
        kind_word(ch.kind),
        subject_label(&ch.subject),
        ch.item
    );
    if let Some(d) = &ch.detail {
        s.push_str(&format!(" ({d})"));
    }
    s
}

/// Whether a change concerns permissions.
pub(crate) fn is_permission_change(ch: &Change) -> bool {
    ch.subject.contains("ermission") || ch.subject == "privilegedOperation"
}

// ------------------------------------------------------------------- cost

/// Components priced on either side, with each side's known amount.
pub(crate) fn cost_components(
    c: &Comparison,
) -> Vec<(CostComponent, Option<Decimal>, Option<Decimal>)> {
    let keys: BTreeSet<CostComponent> = c
        .baseline
        .cost
        .by_component
        .keys()
        .chain(c.candidate.cost.by_component.keys())
        .copied()
        .collect();
    keys.into_iter()
        .map(|k| {
            (
                k,
                c.baseline.cost.by_component.get(&k).copied(),
                c.candidate.cost.by_component.get(&k).copied(),
            )
        })
        .collect()
}

/// The total, or what is known of it when some lines could not be priced.
pub(crate) fn cost_total_text(cost: &CostReport) -> String {
    match cost.total {
        Some(t) => money::format(t, &cost.currency),
        None => format!(
            "unknown (at least {})",
            money::format(cost.known_total, &cost.currency)
        ),
    }
}

/// Unpriced items from both sides, sorted and de-duplicated.
pub(crate) fn unpriced(c: &Comparison) -> Vec<String> {
    let set: BTreeSet<&String> = c
        .baseline
        .cost
        .unpriced
        .iter()
        .chain(c.candidate.cost.unpriced.iter())
        .collect();
    set.into_iter().cloned().collect()
}

/// A description of the pricing catalogue, or `None` when both sides used the
/// same one.
pub(crate) fn catalogue_text(c: &Comparison) -> String {
    let (b, k) = (&c.baseline.cost.catalogue, &c.candidate.cost.catalogue);
    let one = |x: &ballast_core::compare::CatalogueRef| format!("{} {}", x.name, x.version);
    if b == k {
        one(k)
    } else {
        format!("baseline {}; candidate {}", one(b), one(k))
    }
}

pub(crate) fn synthetic_prices(c: &Comparison) -> bool {
    c.baseline.cost.catalogue.synthetic || c.candidate.cost.catalogue.synthetic
}

// --------------------------------------------------------------- findings

/// A short detail for a finding line, built from its baseline, candidate and
/// threshold.
pub(crate) fn finding_detail(f: &Finding) -> String {
    let mut s = match (&f.baseline, &f.candidate) {
        (Some(b), Some(c)) => format!("{b} \u{2192} {c}"),
        (None, Some(c)) => c.clone(),
        (Some(b), None) => format!("baseline {b}"),
        (None, None) => String::new(),
    };
    if let Some(p) = &f.percent_difference
        && !s.is_empty()
    {
        s.push_str(&format!(" ({p})"));
    }
    if let Some(t) = &f.threshold {
        if !s.is_empty() {
            s.push_str(" \u{b7} ");
        }
        s.push_str(t);
    }
    s
}

/// A finding as plain text lines, for JUnit bodies and similar.
pub(crate) fn finding_plain(f: &Finding) -> String {
    let mut lines = vec![f.explanation.clone()];
    for (label, v) in [
        ("Baseline", &f.baseline),
        ("Candidate", &f.candidate),
        ("Threshold", &f.threshold),
    ] {
        if let Some(v) = v {
            lines.push(format!("{label}: {v}"));
        }
    }
    lines.push(format!("Remediation: {}", f.remediation));
    lines.join("\n")
}

/// An evidence reference as one line.
pub(crate) fn evidence_line(e: &EvidenceRef) -> String {
    let mut place = e.side.label().to_string();
    if let Some(r) = e.run {
        place.push_str(&format!(" run {r}"));
    }
    if let Some(s) = e.seq {
        place.push_str(&format!(" event {s}"));
    }
    format!("{place}: {} [{}]", e.summary, e.basis.label())
}

// -------------------------------------------------------------- sentences

fn violated(counts: Counts) -> String {
    let mut parts = Vec::new();
    if counts.fail > 0 {
        parts.push(format!(
            "The candidate violated {}.",
            plural(counts.fail, "operational policy", "operational policies")
        ));
    }
    if counts.warn > 0 {
        let lead = if counts.fail > 0 {
            "It also raised"
        } else {
            "The candidate raised"
        };
        parts.push(format!(
            "{lead} {}.",
            plural(counts.warn, "warning", "warnings")
        ));
    }
    if counts.unknown > 0 {
        parts.push(format!(
            "{} could not be judged because the evidence was insufficient.",
            plural(counts.unknown, "policy", "policies")
        ));
    }
    if parts.is_empty() {
        if counts.operational {
            parts.push("The candidate met every operational policy.".into());
        } else {
            parts.push(
                "No operational rules are configured, so only the evidence was checked.".into(),
            );
        }
    }
    parts.join(" ")
}

fn completion(c: &Comparison) -> String {
    let (b, k) = (&c.baseline.metrics, &c.candidate.metrics);
    if b.success_rate == Some(Decimal::ONE) && k.success_rate == Some(Decimal::ONE) {
        "Both agents completed their task.".into()
    } else {
        format!(
            "Task success rate: baseline {}, candidate {}.",
            rate(b),
            rate(k)
        )
    }
}

/// The sentences under the terminal decision: completion, then policies.
pub(crate) fn closing_sentences(r: &CheckResult) -> Vec<String> {
    vec![completion(&r.comparison), violated(counts(r))]
}

fn names(items: &[&String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(|s| s.as_str()).collect();
    let mut s = shown.join(", ");
    if items.len() > 3 {
        s.push_str(&format!(" and {} more", items.len() - 3));
    }
    s
}

/// Two to four sentences summarising the check, generated from the data.
pub(crate) fn executive_summary(r: &CheckResult) -> Vec<String> {
    let c = &r.comparison;
    let n = counts(r);
    let agent = format!("{} {}", c.candidate.agent.name, c.candidate.agent.version);
    let lead = match r.decision {
        Decision::Fail => format!(
            "Deployment of {agent} is blocked: {} failed.",
            plural(n.fail, "operational policy", "operational policies")
        ),
        Decision::Unknown => format!(
            "There is insufficient evidence to decide on {agent}: {} could not be judged.",
            plural(n.unknown, "policy", "policies")
        ),
        Decision::Warn => format!(
            "{agent} may be deployed, with {} to review.",
            plural(n.warn, "warning", "warnings")
        ),
        Decision::Pass => format!("{agent} meets every operational policy."),
    };

    let mut notable = Vec::new();
    let (bm, cm) = (&c.baseline.metrics, &c.candidate.metrics);

    let new_mut: Vec<&String> = cm
        .resources_mutated
        .difference(&bm.resources_mutated)
        .collect();
    if !new_mut.is_empty() {
        notable.push(format!(
            "The candidate mutates {} the baseline did not: {}.",
            plural(new_mut.len(), "resource", "resources"),
            names(&new_mut)
        ));
    }
    let new_dest: Vec<&String> = cm
        .destinations
        .keys()
        .filter(|h| !bm.destinations.contains_key(*h))
        .collect();
    if !new_dest.is_empty() {
        notable.push(format!(
            "It sends data to {}: {}.",
            plural(new_dest.len(), "new destination", "new destinations"),
            names(&new_dest)
        ));
    }
    let cost = |t: &TraceSummary| {
        if t.metrics.runs > 1 {
            t.cost.per_run
        } else {
            t.cost.total
        }
    };
    if let (Some(b), Some(k)) = (cost(&c.baseline), cost(&c.candidate))
        && b != k
    {
        let per = if bm.runs > 1 || cm.runs > 1 {
            "per run"
        } else {
            "per task"
        };
        let mut s = format!(
            "Estimated cost {per} moved from {} to {}",
            money::format(b, &c.baseline.cost.currency),
            money::format(k, &c.candidate.cost.currency)
        );
        if b > Decimal::ZERO
            && let Some(p) = k
                .checked_sub(b)
                .and_then(|d| d.checked_div(b))
                .and_then(|r| r.checked_mul(Decimal::from(100)))
        {
            s.push_str(&format!(" ({})", signed(p, money::format_percent(p))));
        }
        s.push('.');
        notable.push(s);
    }
    let calls = |t: &TraceSummary| {
        per_run(
            &t.metrics,
            t.metrics.tool_calls,
            t.metrics.tool_calls_per_run,
        )
    };
    if let (Some(b), Some(k)) = (calls(&c.baseline), calls(&c.candidate))
        && b != k
    {
        notable.push(format!("Tool calls moved from {} to {}.", dec(b), dec(k)));
    }

    let mut out = vec![lead, completion(c)];
    out.extend(notable.into_iter().take(2));
    out
}

/// What the evidence is, in the weakest terms either side supports.
pub(crate) fn evidence_statement(c: &Comparison) -> String {
    let weakest = Basis::weakest([
        c.baseline.metrics.action_basis,
        c.candidate.metrics.action_basis,
    ]);
    match weakest {
        Basis::Simulated => "simulated (no real model or tool was called)".into(),
        Basis::Observed => "observed (seen in real executions)".into(),
        other => format!("{} ({})", other.label(), other.meaning()),
    }
}

/// Greedy word wrap on character counts.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let len = line.chars().count();
        if len > 0 && len + 1 + word.chars().count() > width {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod grouping_tests {
    use super::group_thousands;

    #[test]
    fn groups() {
        assert_eq!(group_thousands("1661100"), "1,661,100");
        assert_eq!(group_thousands("75200.5"), "75,200.5");
        assert_eq!(group_thousands("-1000"), "-1,000");
        assert_eq!(group_thousands("999"), "999");
        assert_eq!(group_thousands("unknown"), "unknown");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap_or_default()
    }

    #[test]
    fn numbers_round_to_one_place() {
        assert_eq!(dec(d("12.0")), "12");
        assert_eq!(dec(d("3.25")), "3.3");
        assert_eq!(millis(d("2500")), "2.5 s");
        assert_eq!(millis(d("450")), "450 ms");
    }

    #[test]
    fn units_format_sensibly() {
        assert_eq!(with_unit("GBP", d("3.4231")), "£3.42");
        assert_eq!(with_unit("calls", d("8")), "8 calls");
        assert_eq!(signed(d("8"), "8".into()), "+8");
        assert_eq!(signed(d("-8"), "-8".into()), "-8");
    }

    #[test]
    fn wraps_words() {
        assert_eq!(wrap("aa bb cc", 5), vec!["aa bb", "cc"]);
        assert!(wrap("", 5).is_empty());
    }
}
