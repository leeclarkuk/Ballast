//! `ballast demo`: the offline demonstration.
//!
//! Nothing here is hard-coded output. The demo parses the example scenarios
//! and policy shipped in `examples/incident-investigation/`, simulates every
//! run, compares the traces, prices them with the synthetic catalogue and
//! applies the policy, using exactly the code paths `ballast record`,
//! `ballast compare` and `ballast check` use.

use std::path::PathBuf;

use ballast_core::finding::{CheckResult, Decision};
use ballast_core::trace::Trace;
use ballast_core::{ExitStatus, Result, io, money};
use ballast_cost::Catalogue;
use ballast_policy::Policy;
use ballast_replay::Scenario;
use ballast_report::{Format, RenderOptions};
use clap::Args;

use crate::{Ctx, emit, ui};

pub const BASELINE: &str = include_str!("../../../examples/incident-investigation/baseline.yaml");
pub const CANDIDATE: &str = include_str!("../../../examples/incident-investigation/candidate.yaml");
pub const CANDIDATE_FIXED: &str =
    include_str!("../../../examples/incident-investigation/candidate-fixed.yaml");
pub const POLICY: &str = include_str!("../../../examples/incident-investigation/ballast.yaml");
pub const PRICING: &str = include_str!("../../ballast-cost/data/synthetic.yaml");

#[derive(Debug, Args)]
pub struct DemoArgs {
    /// Also write a standalone HTML report of the regression to this path.
    #[arg(long, value_name = "PATH")]
    html: Option<PathBuf>,
    /// Write every artefact (traces, results and reports in every format)
    /// into this directory, to explore or to feed other commands.
    #[arg(long, value_name = "DIR")]
    output_dir: Option<PathBuf>,
    /// Print both check results as JSON instead of the terminal report.
    #[arg(long)]
    json: bool,
}

/// The demonstration's results, for tests and other callers.
#[derive(Debug)]
pub struct DemoOutcome {
    pub baseline: Trace,
    pub candidate: Trace,
    pub fixed: Trace,
    pub regression: CheckResult,
    pub corrected: CheckResult,
}

/// Runs the whole demonstration pipeline.
pub fn execute() -> Result<DemoOutcome> {
    let sim = |text: &str, name: &str| -> Result<Trace> {
        let s = Scenario::parse(text, name)?;
        ballast_replay::simulate(&s)
    };
    let baseline = sim(BASELINE, "examples/incident-investigation/baseline.yaml")?;
    let candidate = sim(CANDIDATE, "examples/incident-investigation/candidate.yaml")?;
    let fixed = sim(
        CANDIDATE_FIXED,
        "examples/incident-investigation/candidate-fixed.yaml",
    )?;
    let policy = Policy::parse(POLICY, "examples/incident-investigation/ballast.yaml")?;
    let catalogue = Catalogue::synthetic();
    let policy_path = Some("examples/incident-investigation/ballast.yaml");
    let regression = ballast_policy::check(
        &policy,
        policy_path,
        ballast_diff::compare(&baseline, &candidate, &catalogue)?,
    )?;
    let corrected = ballast_policy::check(
        &policy,
        policy_path,
        ballast_diff::compare(&baseline, &fixed, &catalogue)?,
    )?;
    Ok(DemoOutcome {
        baseline,
        candidate,
        fixed,
        regression,
        corrected,
    })
}

pub fn run(ctx: &Ctx, a: DemoArgs) -> Result<ExitStatus> {
    let o = execute()?;
    let opts = RenderOptions {
        color: ctx.color,
        verbose: ctx.verbose,
        title: None,
    };

    if a.json {
        let v = serde_json::json!({
            "regression": o.regression,
            "corrected": o.corrected,
        });
        emit(None, &io::to_json_pretty(&v)?)?;
    } else {
        let mut text = ballast_report::render_check(&o.regression, Format::Terminal, &opts)?;
        text.push_str(&corrected_section(ctx.color, &o.corrected));
        if !ctx.quiet {
            text.push_str(&next_steps(
                ctx.color,
                a.html.is_none() && a.output_dir.is_none(),
            ));
        }
        emit(None, &text)?;
    }

    // Create the artefact directory first, so --html may point inside it.
    if let Some(dir) = &a.output_dir {
        write_artefacts(ctx, dir, &o)?;
    }
    if let Some(p) = &a.html {
        let plain = RenderOptions {
            color: false,
            ..opts.clone()
        };
        let html = ballast_report::render_check(&o.regression, Format::Html, &plain)?;
        io::write_file(p, html.as_bytes())?;
        ctx.note(format!("wrote HTML report to {}", p.display()));
    }
    // The demonstration itself succeeded. The decisions are in the output;
    // `ballast check` is the command whose exit status gates deployments.
    Ok(ExitStatus::Passed)
}

fn corrected_section(color: bool, r: &CheckResult) -> String {
    let c = &r.comparison;
    let cand = &c.candidate;
    let mut s = String::new();
    s.push_str(&format!(
        "\n  {}\n\n",
        ui::style(
            color,
            "1",
            &format!("After the fix: {} {}", cand.agent.name, cand.agent.version)
        )
    ));
    let label = match r.decision {
        Decision::Pass => ui::style(color, "1;32", "PASS"),
        Decision::Warn => ui::style(color, "1;33", "WARN"),
        Decision::Unknown => ui::style(color, "1;35", "UNKNOWN"),
        Decision::Fail => ui::style(color, "1;31", "FAIL"),
    };
    let currency = cand.cost.currency.as_str();
    let cost = c
        .metric("financial.costPerSuccessfulTask")
        .map(|m| {
            let f = |d: Option<ballast_core::Decimal>| {
                d.map(|v| money::format(v, currency))
                    .unwrap_or_else(|| "unknown".into())
            };
            let pct = m
                .percent
                .map(|p| {
                    format!(
                        " ({}{})",
                        if p.is_sign_negative() { "" } else { "+" },
                        money::format_percent(p)
                    )
                })
                .unwrap_or_default();
            format!("cost {} → {} per task{pct}", f(m.baseline), f(m.candidate))
        })
        .unwrap_or_default();
    let calls = c
        .metric("behaviour.toolCallsPerRun")
        .map(|m| {
            let f = |d: Option<ballast_core::Decimal>| {
                d.map(|v| v.round_dp(1).normalize().to_string())
                    .unwrap_or_else(|| "unknown".into())
            };
            format!("tool calls {} → {}", f(m.baseline), f(m.candidate))
        })
        .unwrap_or_default();
    let what = match r.decision {
        Decision::Pass => format!("All {} policies passed", r.summary.passed),
        _ => r.summary.headline.clone(),
    };
    s.push_str(&format!("  {label}   {what}\n"));
    s.push_str(&format!(
        "         {}\n",
        ui::style(color, "2", &format!("{cost}; {calls}"))
    ));
    for f in r.problems() {
        s.push_str(&format!("  {:<7}{}\n", f.decision.label(), f.title));
    }
    let headline = match r.decision {
        Decision::Pass => "DEPLOYMENT ALLOWED",
        Decision::Warn => "DEPLOYMENT ALLOWED WITH WARNINGS",
        Decision::Unknown => "INSUFFICIENT EVIDENCE",
        Decision::Fail => "DEPLOYMENT BLOCKED",
    };
    let code = if r.decision == Decision::Fail || r.decision == Decision::Unknown {
        "1;31"
    } else {
        "1;32"
    };
    s.push_str(&format!("\n  {}\n", ui::style(color, code, headline)));
    s
}

fn next_steps(color: bool, suggest_html: bool) -> String {
    let dim = |t: &str| ui::style(color, "2", t);
    let mut s = format!("\n  {}\n", dim("Explore:"));
    if suggest_html {
        s.push_str(&format!(
            "  {}\n",
            dim("ballast demo --html report.html        the full report, offline")
        ));
    }
    s.push_str(&format!(
        "  {}\n  {}\n  {}\n\n",
        dim("ballast demo --output-dir demo         traces, results, SARIF, JUnit, Markdown"),
        dim("ballast demo --verbose                 every policy, with evidence and remediation"),
        dim("ballast init                           start with your own agent")
    ));
    s
}

fn write_artefacts(ctx: &Ctx, dir: &std::path::Path, o: &DemoOutcome) -> Result<()> {
    std::fs::create_dir_all(dir).map_err(|source| ballast_core::Error::Io {
        path: dir.to_path_buf(),
        action: "cannot create directory",
        source,
    })?;
    io::write_trace(&dir.join("baseline.json"), &o.baseline)?;
    io::write_trace(&dir.join("candidate.json"), &o.candidate)?;
    io::write_trace(&dir.join("candidate-fixed.json"), &o.fixed)?;
    io::write_file(
        &dir.join("results.json"),
        io::to_json_pretty(&o.regression)?.as_bytes(),
    )?;
    io::write_file(
        &dir.join("results-fixed.json"),
        io::to_json_pretty(&o.corrected)?.as_bytes(),
    )?;
    let plain = RenderOptions::default();
    for (name, format) in [
        ("report.html", Format::Html),
        ("report.md", Format::Markdown),
        ("results.sarif", Format::Sarif),
        ("junit.xml", Format::Junit),
    ] {
        let text = ballast_report::render_check(&o.regression, format, &plain)?;
        io::write_file(&dir.join(name), text.as_bytes())?;
    }
    for (name, body) in [
        ("ballast.yaml", POLICY),
        ("baseline.yaml", BASELINE),
        ("candidate.yaml", CANDIDATE),
        ("candidate-fixed.yaml", CANDIDATE_FIXED),
    ] {
        io::write_file(&dir.join(name), body.as_bytes())?;
    }
    ctx.note(format!(
        "wrote traces, results and reports to {}\n  try: ballast check --baseline {d}/baseline.json --candidate {d}/candidate-fixed.json --policy {d}/ballast.yaml",
        dir.display(),
        d = dir.display()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regression_fails_and_fix_passes() {
        let o = execute().expect("demo runs");
        assert_eq!(o.regression.decision, Decision::Fail);
        assert_eq!(o.corrected.decision, Decision::Pass);
        let m = &o.regression.comparison;
        assert_eq!(
            m.baseline.metrics.success_rate,
            m.candidate.metrics.success_rate
        );
    }
}
