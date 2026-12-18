//! Command implementations.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ballast_core::compare::Comparison;
use ballast_core::finding::{CheckResult, Decision};
use ballast_core::io::{self, Format as FileFormat};
use ballast_core::trace::Trace;
use ballast_core::{API_VERSION, Error, ExitStatus, Result};
use ballast_cost::Catalogue;
use ballast_policy::Policy;
use ballast_replay::{Fault, FaultKind, ReplayOptions, RetryOn, RetryPolicy, Scenario};
use ballast_report::{Format, RenderOptions};
use clap::Args;

use crate::{Ctx, demo, emit, ui};

// ----------------------------------------------------------------------------
// Shared helpers

fn load_trace(ctx: &Ctx, path: &Path) -> Result<Trace> {
    io::read_trace(path, &ctx.limits)
}

fn load_catalogue(ctx: &Ctx, path: Option<&PathBuf>) -> Result<Catalogue> {
    match path {
        Some(p) => Catalogue::load(p, &ctx.limits),
        None => Ok(Catalogue::synthetic()),
    }
}

fn render_opts(ctx: &Ctx) -> RenderOptions {
    RenderOptions {
        color: ctx.color,
        verbose: ctx.verbose,
        title: None,
    }
}

fn parse_format(s: &str) -> Result<Format> {
    s.parse::<Format>().map_err(|e: Error| {
        Error::invalid("--format", e.to_string(), "see `ballast report --help`")
    })
}

fn pairs(values: &[String], flag: &str) -> Result<Vec<(String, String)>> {
    values
        .iter()
        .map(|v| {
            v.split_once('=')
                .map(|(k, val)| (k.trim().to_string(), val.trim().to_string()))
                .filter(|(k, val)| !k.is_empty() && !val.is_empty())
                .ok_or_else(|| {
                    Error::invalid(
                        flag,
                        format!("{v:?} is not KEY=VALUE"),
                        format!("write it as {flag} KEY=VALUE"),
                    )
                })
        })
        .collect()
}

/// Notes the use of the synthetic catalogue, once, on stderr.
fn note_pricing(ctx: &Ctx, path: Option<&PathBuf>) {
    if path.is_none() {
        ctx.note(
            "note: no --pricing catalogue given; using Ballast's built-in synthetic prices, which are not real prices",
        );
    }
}

// ----------------------------------------------------------------------------
// init

#[derive(Debug, Args)]
pub struct InitArgs {
    /// The directory to write into.
    #[arg(long, default_value = ".")]
    dir: PathBuf,
    /// Overwrite files that already exist.
    #[arg(long)]
    force: bool,
}

pub fn init(ctx: &Ctx, a: InitArgs) -> Result<ExitStatus> {
    let files: [(&str, &str); 5] = [
        ("ballast.yaml", demo::POLICY),
        ("scenarios/baseline.yaml", demo::BASELINE),
        ("scenarios/candidate.yaml", demo::CANDIDATE),
        ("scenarios/candidate-fixed.yaml", demo::CANDIDATE_FIXED),
        ("pricing.yaml", demo::PRICING),
    ];
    if !a.force {
        for (name, _) in &files {
            let p = a.dir.join(name);
            if p.exists() {
                return Err(Error::invalid(
                    p.display().to_string(),
                    "already exists",
                    "pass --force to overwrite, or choose another --dir",
                ));
            }
        }
    }
    for (name, body) in &files {
        let p = a.dir.join(name);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|source| Error::Io {
                path: parent.to_path_buf(),
                action: "cannot create directory",
                source,
            })?;
        }
        io::write_file(&p, body.as_bytes())?;
        ctx.note(format!("wrote {}", p.display()));
    }
    ctx.note(
        "\nNext:\n  ballast record --scenario scenarios/baseline.yaml --output baseline.json\n  ballast record --scenario scenarios/candidate.yaml --output candidate.json\n  ballast check --baseline baseline.json --candidate candidate.json --policy ballast.yaml --pricing pricing.yaml",
    );
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// validate

#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// Files to validate: scenarios, policies and pricing catalogues (YAML),
    /// traces (JSON or JSON Lines) and check results (JSON).
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

fn kind_of(value: &serde_json::Value) -> Option<&str> {
    value.get("kind").and_then(|k| k.as_str())
}

fn validate_one(ctx: &Ctx, path: &Path) -> Result<String> {
    let ctx_s = path.display().to_string();
    match FileFormat::from_path(path) {
        Some(FileFormat::JsonLines) => {
            let t = load_trace(ctx, path)?;
            Ok(format!(
                "trace, {} run(s), {} event(s)",
                t.runs.len(),
                t.event_count()
            ))
        }
        Some(FileFormat::Json) => {
            let text = io::read_limited(path, ctx.limits.max_document_bytes)?;
            let v: serde_json::Value = io::parse_json(&text, &ctx_s)?;
            match kind_of(&v) {
                Some("ExecutionTrace") => {
                    let t = load_trace(ctx, path)?;
                    Ok(format!(
                        "trace, {} run(s), {} event(s)",
                        t.runs.len(),
                        t.event_count()
                    ))
                }
                Some("CheckResult") => {
                    let r: CheckResult = io::parse_json(&text, &ctx_s)?;
                    Ok(format!("check result, decision {}", r.decision.label()))
                }
                Some("Comparison") => {
                    let _: Comparison = io::parse_json(&text, &ctx_s)?;
                    Ok("comparison".into())
                }
                other => Err(unknown_kind(&ctx_s, other)),
            }
        }
        Some(FileFormat::Yaml) => {
            let text = io::read_limited(path, ctx.limits.max_document_bytes)?;
            let v: serde_json::Value = io::parse_yaml(&text, &ctx_s)?;
            match kind_of(&v) {
                Some("Scenario") => {
                    let s = Scenario::parse(&text, &ctx_s)?;
                    Ok(format!(
                        "scenario {}, agent {} {}",
                        s.metadata.name, s.agent.name, s.agent.version
                    ))
                }
                Some("RegressionPolicy") => {
                    let p = Policy::parse(&text, &ctx_s)?;
                    Ok(format!("policy {}", p.metadata.name))
                }
                Some("PricingCatalogue") => {
                    let c = Catalogue::parse(&text, &ctx_s)?;
                    Ok(format!(
                        "pricing catalogue {} {} ({}{})",
                        c.metadata.name,
                        c.metadata.version,
                        c.currency,
                        if c.metadata.synthetic {
                            ", synthetic"
                        } else {
                            ""
                        }
                    ))
                }
                other => Err(unknown_kind(&ctx_s, other)),
            }
        }
        None => Err(Error::invalid(
            ctx_s,
            "unrecognised file extension",
            "use .yaml or .yml for scenarios, policies and catalogues; .json or .jsonl for traces and results",
        )),
    }
}

fn unknown_kind(ctx: &str, kind: Option<&str>) -> Error {
    Error::invalid(
        ctx,
        match kind {
            Some(k) => format!("unknown kind {k:?}"),
            None => "the document has no `kind`".into(),
        },
        "Ballast reads Scenario, RegressionPolicy, PricingCatalogue, ExecutionTrace, Comparison and CheckResult documents",
    )
}

pub fn validate(ctx: &Ctx, a: ValidateArgs) -> Result<ExitStatus> {
    let mut first_err: Option<Error> = None;
    for f in &a.files {
        match validate_one(ctx, f) {
            Ok(what) => {
                if !ctx.quiet {
                    println!(
                        "{} {}: {what}",
                        ui::style(ctx.color, "32", "valid"),
                        f.display()
                    );
                }
            }
            Err(e) => {
                ui::print_error(ctx, &e);
                if first_err.is_none() {
                    first_err = Some(e);
                }
            }
        }
    }
    match first_err {
        None => Ok(ExitStatus::Passed),
        Some(e) => Ok(e.exit_status()),
    }
}

// ----------------------------------------------------------------------------
// record

#[derive(Debug, Args)]
pub struct RecordArgs {
    /// A scenario to simulate.
    #[arg(long, conflicts_with = "otel", required_unless_present = "otel")]
    scenario: Option<PathBuf>,
    /// OpenTelemetry GenAI spans to import, as OTLP/JSON.
    #[arg(long)]
    otel: Option<PathBuf>,
    /// Where to write the trace: .json for one document, .jsonl for JSON Lines.
    #[arg(short, long)]
    output: PathBuf,
    /// For --otel: the agent's name, if the spans do not carry gen_ai.agent.name.
    #[arg(long, requires = "otel")]
    agent_name: Option<String>,
    /// For --otel: the agent's version, if the spans do not carry gen_ai.agent.version.
    #[arg(long, requires = "otel")]
    agent_version: Option<String>,
    /// For --otel: the scenario the spans record, such as
    /// incident-investigation. Required, so that traces of different tasks
    /// are never compared as if they were the same.
    #[arg(long, requires = "otel")]
    scenario_id: Option<String>,
    /// For --otel: the most spans to read.
    #[arg(long, requires = "otel", value_name = "N")]
    max_spans: Option<usize>,
    /// For --otel: the region of a host, as HOST=CC (repeatable).
    #[arg(long, requires = "otel", value_name = "HOST=CC")]
    region_map: Vec<String>,
    /// Attach potential reach from `plimsoll check -o json`.
    #[arg(long, requires = "plimsoll_agent")]
    plimsoll: Option<PathBuf>,
    /// The Plimsoll Agent to read, such as payments/triage.
    #[arg(long)]
    plimsoll_agent: Option<String>,
    /// Attach potential data flows from `bonded check -o json`.
    #[arg(long)]
    bonded: Option<PathBuf>,
    /// The Bonded DataBoundary to read, when the report has more than one.
    #[arg(long)]
    bonded_boundary: Option<String>,
    /// Attach effective-permission findings from `lift scan -o json`.
    #[arg(long, requires = "lift_subject")]
    lift: Option<PathBuf>,
    /// The Lift subject to read, such as ServiceAccount/mcp-tools/ops-tools.
    #[arg(long)]
    lift_subject: Option<String>,
    /// A label to store in the trace, as KEY=VALUE (repeatable).
    #[arg(long, value_name = "KEY=VALUE")]
    label: Vec<String>,
}

/// Refuses a scenario whose worst case would exceed the event limits,
/// before any memory is spent simulating it.
pub(crate) fn check_scenario_size(ctx: &Ctx, scenario: &Scenario, path: &Path) -> Result<()> {
    let (per_run, total) = scenario.event_upper_bound();
    if per_run > ctx.limits.max_events_per_run as u64 {
        return Err(Error::LimitExceeded {
            what: format!("{}: up to {per_run} events per run", path.display()),
            limit: format!("{} events per run", ctx.limits.max_events_per_run),
            hint:
                "reduce repeat or retry.maxAttempts, or raise the limit with --max-events-per-run"
                    .into(),
        });
    }
    if total > ctx.limits.max_total_events {
        return Err(Error::LimitExceeded {
            what: format!("{}: up to {total} events in total", path.display()),
            limit: format!("{} events", ctx.limits.max_total_events),
            hint: "reduce execution.runs, or raise the limit with --max-total-events".into(),
        });
    }
    Ok(())
}

fn read_text(ctx: &Ctx, p: &Path) -> Result<String> {
    io::read_limited(p, ctx.limits.max_document_bytes)
}

pub fn record(ctx: &Ctx, a: RecordArgs) -> Result<ExitStatus> {
    if a.scenario.is_some() {
        let otel_only = [
            ("--agent-name", a.agent_name.is_some()),
            ("--agent-version", a.agent_version.is_some()),
            ("--region-map", !a.region_map.is_empty()),
            ("--scenario-id", a.scenario_id.is_some()),
            ("--max-spans", a.max_spans.is_some()),
        ];
        if let Some((flag, _)) = otel_only.iter().find(|(_, set)| *set) {
            return Err(Error::invalid(
                flag.to_string(),
                "applies only to --otel imports",
                "remove it, or record from --otel instead of --scenario",
            ));
        }
    }
    let mut trace = if let Some(s) = &a.scenario {
        let scenario = Scenario::load(s, &ctx.limits)?;
        check_scenario_size(ctx, &scenario, s)?;
        ballast_replay::simulate(&scenario)?
    } else if let Some(o) = &a.otel {
        let json = read_text(ctx, o)?;
        let options = ballast_integrations::otel::OtelOptions {
            agent_name: a.agent_name.clone(),
            agent_version: a.agent_version.clone(),
            scenario: a.scenario_id.clone().ok_or_else(|| {
                Error::invalid(
                    "--otel",
                    "no --scenario-id given",
                    "name the task the spans record, such as --scenario-id incident-investigation; baseline and candidate must use the same one",
                )
            })?,
            region_map: pairs(&a.region_map, "--region-map")?
                .into_iter()
                .collect::<BTreeMap<_, _>>(),
            reference: o.display().to_string(),
            ..Default::default()
        };
        let options = ballast_integrations::otel::OtelOptions {
            max_spans: a.max_spans.unwrap_or(options.max_spans),
            ..options
        };
        ballast_integrations::otel::import(&json, &options)?
    } else {
        return Err(Error::invalid(
            "record",
            "nothing to record",
            "pass --scenario FILE or --otel FILE",
        ));
    };

    if let (Some(p), Some(agent)) = (&a.plimsoll, &a.plimsoll_agent) {
        let imp = ballast_integrations::plimsoll::import(
            &read_text(ctx, p)?,
            agent,
            &p.display().to_string(),
        )?;
        ballast_integrations::plimsoll::apply(&mut trace, &imp);
        ctx.note(format!(
            "attached {} potential grant(s) from Plimsoll for {agent}",
            imp.grants.len()
        ));
    }
    if let Some(p) = &a.bonded {
        let imp = ballast_integrations::bonded::import(
            &read_text(ctx, p)?,
            a.bonded_boundary.as_deref(),
            &p.display().to_string(),
        )?;
        ballast_integrations::bonded::apply(&mut trace, &imp);
        ctx.note(format!(
            "attached {} potential data flow(s) from Bonded",
            imp.flows.len()
        ));
    }
    if let (Some(p), Some(subject)) = (&a.lift, &a.lift_subject) {
        let imp = ballast_integrations::lift::import(
            &read_text(ctx, p)?,
            subject,
            &p.display().to_string(),
        )?;
        ballast_integrations::lift::apply(&mut trace, &imp);
        ctx.note(format!(
            "attached {} effective-permission finding(s) from Lift for {subject}",
            imp.grants.len()
        ));
    }
    for (k, v) in pairs(&a.label, "--label")? {
        trace.metadata.labels.insert(k, v);
    }
    trace.metadata.trace_id = trace.content_id();
    trace.validate("recorded trace")?;
    io::write_trace(&a.output, &trace)?;
    ctx.note(format!(
        "recorded {} {} run(s) ({} events) of {} {} to {}",
        trace.runs.len(),
        trace.metadata.origin.label(),
        trace.event_count(),
        trace.agent.name,
        trace.agent.version,
        a.output.display()
    ));
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// replay

#[derive(Debug, Args)]
pub struct ReplayArgs {
    /// The recorded trace to replay.
    #[arg(long)]
    trace: PathBuf,
    /// Where to write the replayed trace.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Inject a fault, as comma-separated KEY=VALUE: kind=error|timeout|denied
    /// with tool=NAME, or kind=terminate with afterStep=N; optionally run=N
    /// (from 0) and occurrence=N (from 1). Repeatable.
    #[arg(long, value_name = "SPEC")]
    fault: Vec<String>,
    /// Attempts per call when a fault is retried, including the first.
    #[arg(long, value_name = "N")]
    retry_attempts: Option<u32>,
    /// Linear backoff between retries.
    #[arg(long, value_name = "MS", default_value_t = 250)]
    backoff_ms: u64,
    /// Extra latency added to every call.
    #[arg(long, value_name = "MS")]
    extra_latency_ms: Option<u64>,
    /// Exit with status 3 if the replay diverges from the recording.
    #[arg(long)]
    expect_identical: bool,
}

fn parse_fault(spec: &str) -> Result<Fault> {
    let bad = |m: String| {
        Error::invalid(
            "--fault",
            m,
            "write faults like `kind=error,tool=read_logs,run=0,occurrence=1` or `kind=terminate,afterStep=3`",
        )
    };
    let mut f = Fault {
        kind: FaultKind::Error,
        tool: None,
        run: None,
        occurrence: None,
        after_step: None,
    };
    let mut kind_seen = false;
    for part in spec.split(',').filter(|p| !p.trim().is_empty()) {
        let (k, v) = part
            .split_once('=')
            .ok_or_else(|| bad(format!("{part:?} is not KEY=VALUE")))?;
        let num = |v: &str| {
            v.trim()
                .parse::<u32>()
                .map_err(|_| bad(format!("{k}={v} is not a whole number")))
        };
        match k.trim() {
            "kind" => {
                kind_seen = true;
                f.kind = match v.trim() {
                    "error" => FaultKind::Error,
                    "timeout" => FaultKind::Timeout,
                    "denied" => FaultKind::Denied,
                    "terminate" => FaultKind::Terminate,
                    other => return Err(bad(format!("unknown kind {other:?}"))),
                }
            }
            "tool" => f.tool = Some(v.trim().to_string()),
            "run" => f.run = Some(num(v)?),
            "occurrence" => f.occurrence = Some(num(v)?),
            "afterStep" | "after_step" => f.after_step = Some(num(v)?),
            other => return Err(bad(format!("unknown key {other:?}"))),
        }
    }
    if !kind_seen {
        return Err(bad("a fault needs kind=…".into()));
    }
    Ok(f)
}

pub fn replay(ctx: &Ctx, a: ReplayArgs) -> Result<ExitStatus> {
    let trace = load_trace(ctx, &a.trace)?;
    let faults = a
        .fault
        .iter()
        .map(|s| parse_fault(s))
        .collect::<Result<Vec<_>>>()?;
    let options = ReplayOptions {
        faults,
        retry: a.retry_attempts.map(|n| RetryPolicy {
            max_attempts: n,
            backoff_ms: a.backoff_ms,
            on: vec![RetryOn::Error, RetryOn::Timeout],
            retry_succeeded: false,
        }),
        latency_ms_override: a.extra_latency_ms,
    };
    let outcome = ballast_replay::replay(&trace, &options)?;
    if let Some(out) = &a.output {
        io::write_trace(out, &outcome.trace)?;
        ctx.note(format!(
            "wrote replayed trace ({} runs, {} events) to {}",
            outcome.trace.runs.len(),
            outcome.trace.event_count(),
            out.display()
        ));
    }
    if outcome.divergences.is_empty() {
        ctx.note("the replay reproduced the recording exactly");
    } else {
        ctx.note(format!(
            "{} divergence(s) from the recording:",
            outcome.divergences.len()
        ));
        for d in &outcome.divergences {
            let at = d.seq.map(|s| format!(", event {s}")).unwrap_or_default();
            ctx.note(format!("  run {}{at}: {}", d.run, d.description));
        }
    }
    for n in &outcome.notes {
        ctx.note(format!("note: {n}"));
    }
    if a.expect_identical && !outcome.divergences.is_empty() {
        return Ok(ExitStatus::ExecutionFailure);
    }
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// compare

#[derive(Debug, Args)]
pub struct CompareArgs {
    /// The baseline trace.
    baseline: PathBuf,
    /// The candidate trace.
    candidate: PathBuf,
    /// A pricing catalogue. Defaults to the built-in synthetic catalogue.
    #[arg(long)]
    pricing: Option<PathBuf>,
    /// terminal, json or markdown.
    #[arg(short, long, default_value = "terminal")]
    format: String,
    /// Write to a file instead of standard output.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

pub fn compare(ctx: &Ctx, a: CompareArgs) -> Result<ExitStatus> {
    let format = parse_format(&a.format)?;
    let b = load_trace(ctx, &a.baseline)?;
    let c = load_trace(ctx, &a.candidate)?;
    let cat = load_catalogue(ctx, a.pricing.as_ref())?;
    note_pricing(ctx, a.pricing.as_ref());
    let cmp = ballast_diff::compare(&b, &c, &cat)?;
    let text = ballast_report::render_comparison(&cmp, format, &render_opts(ctx))?;
    emit(a.output.as_ref(), &text)?;
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// check

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// The baseline trace.
    #[arg(long)]
    baseline: PathBuf,
    /// The candidate trace.
    #[arg(long)]
    candidate: PathBuf,
    /// The regression policy.
    #[arg(long, default_value = "ballast.yaml")]
    policy: PathBuf,
    /// A pricing catalogue. Defaults to the built-in synthetic catalogue.
    #[arg(long)]
    pricing: Option<PathBuf>,
    /// Output format: terminal, json, markdown, sarif, junit or html.
    #[arg(short, long, default_value = "terminal")]
    format: String,
    /// Write the main output to a file instead of standard output.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Also write a report, as FORMAT=PATH (repeatable), such as html=report.html.
    #[arg(long, value_name = "FORMAT=PATH")]
    report: Vec<String>,
    /// Exit with status 1 when the decision is warn.
    #[arg(long)]
    fail_on_warn: bool,
}

pub fn check(ctx: &Ctx, a: CheckArgs) -> Result<ExitStatus> {
    let format = parse_format(&a.format)?;
    let extra = pairs(&a.report, "--report")?
        .into_iter()
        .map(|(f, p)| Ok((parse_format(&f)?, PathBuf::from(p))))
        .collect::<Result<Vec<_>>>()?;
    let policy = Policy::load(&a.policy, &ctx.limits)?;
    let b = load_trace(ctx, &a.baseline)?;
    let c = load_trace(ctx, &a.candidate)?;
    let cat = load_catalogue(ctx, a.pricing.as_ref())?;
    note_pricing(ctx, a.pricing.as_ref());
    let cmp = ballast_diff::compare(&b, &c, &cat)?;
    let result = ballast_policy::check(&policy, Some(&a.policy.display().to_string()), cmp)?;
    let opts = render_opts(ctx);
    for (f, p) in &extra {
        let o = RenderOptions {
            color: false,
            ..opts.clone()
        };
        let text = ballast_report::render_check(&result, *f, &o)?;
        io::write_file(p, text.as_bytes())?;
        ctx.note(format!("wrote {} report to {}", f.name(), p.display()));
    }
    let o = if a.output.is_some() {
        RenderOptions {
            color: false,
            ..opts
        }
    } else {
        opts
    };
    let text = ballast_report::render_check(&result, format, &o)?;
    emit(a.output.as_ref(), &text)?;
    Ok(result.decision.exit_status(a.fail_on_warn))
}

// ----------------------------------------------------------------------------
// explain

#[derive(Debug, Args)]
pub struct ExplainArgs {
    /// A rule identifier such as BAL-CST-002, or a check result written by
    /// `ballast check --format json`. Lists every rule when omitted.
    target: Option<String>,
    /// Only this finding (a rule identifier) from the check result.
    #[arg(long)]
    finding: Option<String>,
    /// Include passing policies.
    #[arg(long)]
    all: bool,
}

pub fn explain(ctx: &Ctx, a: ExplainArgs) -> Result<ExitStatus> {
    let c = ctx.color;
    let Some(target) = a.target else {
        let mut out = String::from("Rules (enable each in the policy field shown):\n\n");
        for r in ballast_policy::RULES {
            out.push_str(&format!(
                "  {}  {:<28} {}\n",
                ui::style(c, "1", r.id),
                r.title,
                ui::style(c, "2", r.field)
            ));
        }
        out.push_str("\nRun `ballast explain RULE-ID` for details.\n");
        emit(None, &out)?;
        return Ok(ExitStatus::Passed);
    };
    if let Some(r) = ballast_policy::rule(&target) {
        let out = format!(
            "{}  {}\n\n  Category     {}\n  Policy field {}\n  Fails as     {}\n\n  {}\n\n  Remediation: {}\n",
            ui::style(c, "1", r.id),
            r.title,
            r.category.label(),
            r.field,
            r.severity.label(),
            r.description,
            r.remediation
        );
        emit(None, &out)?;
        return Ok(ExitStatus::Passed);
    }
    let path = PathBuf::from(&target);
    if !path.exists() {
        return Err(Error::invalid(
            target,
            "is neither a rule identifier nor a file",
            "run `ballast explain` to list rules, or pass a check result written by `ballast check --format json`",
        ));
    }
    let result: CheckResult = io::load_json(&path, &ctx.limits)?;
    let result = ballast_report::sanitize_for_terminal(&result);
    let mut out = String::new();
    out.push_str(&format!(
        "{}  {}\n\n",
        ui::style(c, "1", result.decision.label()),
        result.summary.headline
    ));
    let mut shown = 0;
    for f in &result.findings {
        if !a.all && f.decision == Decision::Pass {
            continue;
        }
        if let Some(id) = &a.finding
            && !f.id.eq_ignore_ascii_case(id)
        {
            continue;
        }
        shown += 1;
        let label = match f.decision {
            Decision::Fail => ui::style(c, "1;31", "FAIL"),
            Decision::Warn => ui::style(c, "1;33", "WARN"),
            Decision::Unknown => ui::style(c, "1;35", "UNKNOWN"),
            Decision::Pass => ui::style(c, "1;32", "PASS"),
        };
        out.push_str(&format!(
            "{label}  {}  {}\n",
            f.title,
            ui::style(
                c,
                "2",
                &format!("{} · {} · {}", f.id, f.category.label(), f.severity.label())
            )
        ));
        out.push_str(&format!("  {}\n", f.explanation));
        let row = |k: &str, v: &Option<String>| {
            v.as_ref()
                .map(|v| format!("  {k:<11}{v}\n"))
                .unwrap_or_default()
        };
        out.push_str(&row("Baseline", &f.baseline));
        out.push_str(&row("Candidate", &f.candidate));
        out.push_str(&row("Change", &f.absolute_difference));
        out.push_str(&row("Percent", &f.percent_difference));
        out.push_str(&row("Threshold", &f.threshold));
        out.push_str(&format!(
            "  Evidence   {} (weakest basis)\n",
            f.evidence_quality.label()
        ));
        for e in &f.evidence {
            let loc = match (e.run, e.seq) {
                (Some(r), Some(s)) => format!(" run {r} event {s}"),
                (Some(r), None) => format!(" run {r}"),
                _ => String::new(),
            };
            out.push_str(&format!(
                "    - {}{loc}: {} [{}]\n",
                e.side.label(),
                e.summary,
                e.basis.label()
            ));
        }
        out.push_str(&format!("  Remediation: {}\n\n", f.remediation));
    }
    if shown == 0 {
        out.push_str("No findings to explain. Use --all to include passing policies.\n");
    }
    emit(None, &out)?;
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// report

#[derive(Debug, Args)]
pub struct ReportArgs {
    /// A check result (or comparison) written with `--format json`.
    #[arg(short, long)]
    input: PathBuf,
    /// terminal, json, markdown, sarif, junit or html.
    #[arg(short, long, default_value = "html")]
    format: String,
    /// Write to a file instead of standard output.
    #[arg(short, long)]
    output: Option<PathBuf>,
}

pub fn report(ctx: &Ctx, a: ReportArgs) -> Result<ExitStatus> {
    let format = parse_format(&a.format)?;
    let text = io::read_limited(&a.input, ctx.limits.max_document_bytes)?;
    let ctx_s = a.input.display().to_string();
    let v: serde_json::Value = io::parse_json(&text, &ctx_s)?;
    let opts = RenderOptions {
        color: ctx.color && a.output.is_none(),
        ..render_opts(ctx)
    };
    let rendered = match kind_of(&v) {
        Some("CheckResult") => {
            let r: CheckResult = io::parse_json(&text, &ctx_s)?;
            ballast_report::render_check(&r, format, &opts)?
        }
        Some("Comparison") => {
            let c: Comparison = io::parse_json(&text, &ctx_s)?;
            ballast_report::render_comparison(&c, format, &opts)?
        }
        other => {
            return Err(Error::invalid(
                ctx_s,
                format!("expected a CheckResult or Comparison, found kind {other:?}"),
                "write one with `ballast check --format json --output results.json`",
            ));
        }
    };
    emit(a.output.as_ref(), &rendered)?;
    if let Some(p) = &a.output {
        ctx.note(format!("wrote {} report to {}", format.name(), p.display()));
    }
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// schema

#[derive(Debug, Args)]
pub struct SchemaArgs {
    /// The directory to write the schemas into.
    #[arg(long, default_value = "schemas")]
    dir: PathBuf,
}

/// Every published schema, by file name.
pub fn schemas() -> Vec<(&'static str, serde_json::Value)> {
    fn of<T: schemars::JsonSchema>() -> serde_json::Value {
        serde_json::to_value(schemars::schema_for!(T)).unwrap_or_default()
    }
    let mut out = vec![
        ("trace.schema.json", of::<Trace>()),
        ("scenario.schema.json", ballast_replay::scenario_schema()),
        ("policy.schema.json", ballast_policy::policy_schema()),
        ("pricing.schema.json", ballast_cost::catalogue_schema()),
        ("comparison.schema.json", of::<Comparison>()),
        ("check-result.schema.json", of::<CheckResult>()),
    ];
    for (name, v) in &mut out {
        if let Some(o) = v.as_object_mut() {
            o.insert(
                "$comment".into(),
                serde_json::Value::String(format!(
                    "Ballast {API_VERSION} {name}, generated by `ballast schema` from ballast {}.",
                    ballast_core::VERSION
                )),
            );
        }
    }
    out
}

pub fn schema(ctx: &Ctx, a: SchemaArgs) -> Result<ExitStatus> {
    std::fs::create_dir_all(&a.dir).map_err(|source| Error::Io {
        path: a.dir.clone(),
        action: "cannot create directory",
        source,
    })?;
    for (name, v) in schemas() {
        let p = a.dir.join(name);
        io::write_file(&p, io::to_json_pretty(&v)?.as_bytes())?;
        ctx.note(format!("wrote {}", p.display()));
    }
    Ok(ExitStatus::Passed)
}

// ----------------------------------------------------------------------------
// version

#[derive(Debug, Args)]
pub struct VersionArgs {
    /// Print as JSON.
    #[arg(long)]
    json: bool,
}

pub fn version(_ctx: &Ctx, a: VersionArgs) -> Result<ExitStatus> {
    let target = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
    let text = if a.json {
        io::to_json_pretty(&serde_json::json!({
            "version": ballast_core::VERSION,
            "apiVersion": API_VERSION,
            "target": target,
            "network": "never used",
        }))?
    } else {
        format!(
            "ballast {}\ndocuments {API_VERSION}\ntarget {target}\n",
            ballast_core::VERSION
        )
    };
    emit(None, &text)?;
    Ok(ExitStatus::Passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fault_specs() {
        let f = parse_fault("kind=error,tool=read_logs,run=0,occurrence=2").expect("valid");
        assert_eq!(f.kind, FaultKind::Error);
        assert_eq!(f.tool.as_deref(), Some("read_logs"));
        assert_eq!(f.occurrence, Some(2));
        let f = parse_fault("kind=terminate,afterStep=3").expect("valid");
        assert_eq!(f.after_step, Some(3));
        assert!(parse_fault("tool=x").is_err());
        assert!(parse_fault("kind=explode").is_err());
        assert!(parse_fault("kind=error,run=minus").is_err());
    }

    #[test]
    fn key_value_pairs() {
        assert!(pairs(&["a=b".into()], "--x").is_ok());
        assert!(pairs(&["a".into()], "--x").is_err());
        assert!(pairs(&["=b".into()], "--x").is_err());
    }
}
