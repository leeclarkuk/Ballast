//! The `ballast` command.

mod commands;
mod demo;
mod ui;

use std::path::PathBuf;
use std::process::ExitCode;

use ballast_core::ExitStatus;
use clap::{Args, Parser, Subcommand, ValueEnum};

/// Ballast catches operational regressions in AI agents before they reach
/// production.
///
/// It compares a baseline and a candidate execution of an agent (what it
/// called, where data went, what it changed and what it cost) and applies a
/// deterministic policy to decide whether the candidate may be deployed.
#[derive(Debug, Parser)]
#[command(
    name = "ballast",
    version,
    propagate_version = true,
    disable_help_subcommand = true,
    after_help = "Start with `ballast demo`. Exit statuses: 0 passed, 1 policy violation, 2 invalid configuration, 3 execution failure, 4 insufficient evidence."
)]
struct Cli {
    #[command(flatten)]
    global: Global,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args, Clone)]
struct Global {
    /// Print only errors and the requested output.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,
    /// Print more detail, such as passing policies and evidence.
    #[arg(short, long, global = true)]
    verbose: bool,
    /// When to use colour. NO_COLOR is honoured in `auto`.
    #[arg(long, global = true, value_enum, default_value_t = ColorChoice::Auto)]
    color: ColorChoice,
    /// Shorthand for `--color never`.
    #[arg(long, global = true)]
    no_color: bool,
    /// Assert that nothing may use the network. Ballast never uses the
    /// network, so this only records intent in pipelines.
    #[arg(long, global = true)]
    offline: bool,
    /// Largest input file read, in bytes.
    #[arg(long, global = true, value_name = "BYTES")]
    max_input_bytes: Option<u64>,
    /// Most runs in one trace.
    #[arg(long, global = true, value_name = "N")]
    max_runs: Option<usize>,
    /// Most events in one run.
    #[arg(long, global = true, value_name = "N")]
    max_events_per_run: Option<usize>,
    /// Most events in one trace, across all runs.
    #[arg(long, global = true, value_name = "N")]
    max_total_events: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum ColorChoice {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Write a starter policy, scenarios and pricing catalogue.
    Init(commands::InitArgs),
    /// Check that scenarios, policies, pricing catalogues and traces are valid.
    Validate(commands::ValidateArgs),
    /// Record a trace by simulating a scenario or importing telemetry.
    Record(commands::RecordArgs),
    /// Re-execute a recorded trace in isolation, optionally injecting faults.
    Replay(commands::ReplayArgs),
    /// Show what changed between a baseline and a candidate trace.
    Compare(commands::CompareArgs),
    /// Apply a policy to a baseline and candidate and decide on deployment.
    Check(commands::CheckArgs),
    /// Explain a rule, or the findings in a check result.
    Explain(commands::ExplainArgs),
    /// Render a check result as terminal text, JSON, Markdown, SARIF, JUnit or HTML.
    Report(commands::ReportArgs),
    /// Run the offline demonstration.
    Demo(demo::DemoArgs),
    /// Write the JSON Schemas for every document Ballast reads.
    Schema(commands::SchemaArgs),
    /// Print version information.
    Version(commands::VersionArgs),
}

/// Settings derived from global flags.
#[derive(Debug, Clone)]
pub(crate) struct Ctx {
    pub quiet: bool,
    pub verbose: bool,
    pub color: bool,
    pub limits: ballast_core::io::Limits,
}

impl Ctx {
    fn from(g: &Global) -> Self {
        use std::io::IsTerminal;
        let no_color_env = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let color = if g.no_color {
            false
        } else {
            match g.color {
                ColorChoice::Always => true,
                ColorChoice::Never => false,
                ColorChoice::Auto => !no_color_env && std::io::stdout().is_terminal(),
            }
        };
        let mut limits = ballast_core::io::Limits::default();
        if let Some(b) = g.max_input_bytes {
            limits.max_document_bytes = b;
            limits.max_stream_bytes = b;
        }
        if let Some(n) = g.max_runs {
            limits.max_runs = n;
        }
        if let Some(n) = g.max_events_per_run {
            limits.max_events_per_run = n;
        }
        if let Some(n) = g.max_total_events {
            limits.max_total_events = n;
        }
        // `offline` needs no action: no code path opens a connection.
        let _ = g.offline;
        Ctx {
            quiet: g.quiet,
            verbose: g.verbose,
            color,
            limits,
        }
    }

    /// A status message on stderr, suppressed by `--quiet`.
    pub fn note(&self, msg: impl AsRef<str>) {
        if !self.quiet {
            eprintln!("{}", msg.as_ref());
        }
    }
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let code = if e.use_stderr() {
                ExitStatus::InvalidConfiguration.code()
            } else {
                0
            };
            let _ = e.print();
            return ExitCode::from(code);
        }
    };
    let ctx = Ctx::from(&cli.global);
    let result = match cli.command {
        Command::Init(a) => commands::init(&ctx, a),
        Command::Validate(a) => commands::validate(&ctx, a),
        Command::Record(a) => commands::record(&ctx, a),
        Command::Replay(a) => commands::replay(&ctx, a),
        Command::Compare(a) => commands::compare(&ctx, a),
        Command::Check(a) => commands::check(&ctx, a),
        Command::Explain(a) => commands::explain(&ctx, a),
        Command::Report(a) => commands::report(&ctx, a),
        Command::Demo(a) => demo::run(&ctx, a),
        Command::Schema(a) => commands::schema(&ctx, a),
        Command::Version(a) => commands::version(&ctx, a),
    };
    match result {
        Ok(status) => ExitCode::from(status.code()),
        Err(e) => {
            ui::print_error(&ctx, &e);
            ExitCode::from(e.exit_status().code())
        }
    }
}

/// Writes output to a file, or to standard output when the path is absent or `-`.
pub(crate) fn emit(path: Option<&PathBuf>, text: &str) -> ballast_core::Result<()> {
    match path {
        Some(p) if p.as_os_str() != "-" => ballast_core::io::write_file(p, text.as_bytes()),
        _ => {
            use std::io::Write;
            let mut out = std::io::stdout().lock();
            out.write_all(text.as_bytes())
                .and_then(|_| out.flush())
                .or_else(|e| {
                    // A closed pipe (for example `| head`) is not a failure.
                    if e.kind() == std::io::ErrorKind::BrokenPipe {
                        Ok(())
                    } else {
                        Err(e)
                    }
                })
                .map_err(|source| ballast_core::Error::Io {
                    path: PathBuf::from("<stdout>"),
                    action: "cannot write",
                    source,
                })
        }
    }
}
