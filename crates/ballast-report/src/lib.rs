//! Terminal, JSON, Markdown, SARIF, JUnit and HTML reports for Ballast.
//!
//! Every renderer is a pure function of a [`CheckResult`] or a
//! [`Comparison`]: no clock, no network, no randomness. The same input always
//! produces the same bytes, and no value is ever invented; anything the data
//! does not contain is shown as "unknown".

mod facts;
mod html;
mod json;
mod junit;
mod markdown;
mod sarif;
mod terminal;

use std::str::FromStr;

use ballast_core::compare::Comparison;
use ballast_core::finding::CheckResult;
use ballast_core::{Error, Result};

/// A report format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// Human-readable text for a terminal.
    Terminal,
    /// The machine-readable document, pretty-printed.
    Json,
    /// GitHub-flavoured Markdown for pull request comments and job summaries.
    Markdown,
    /// SARIF 2.1.0 for code scanning.
    Sarif,
    /// JUnit XML for CI test dashboards.
    Junit,
    /// A single self-contained HTML document.
    Html,
}

impl Format {
    /// The accepted spellings, for help and error messages.
    pub const ACCEPTED: &'static str = "terminal, text, json, markdown, md, sarif, junit, html";

    /// The canonical lower-case name.
    pub fn name(self) -> &'static str {
        match self {
            Format::Terminal => "terminal",
            Format::Json => "json",
            Format::Markdown => "markdown",
            Format::Sarif => "sarif",
            Format::Junit => "junit",
            Format::Html => "html",
        }
    }
}

impl FromStr for Format {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "terminal" | "text" => Ok(Format::Terminal),
            "json" => Ok(Format::Json),
            "markdown" | "md" => Ok(Format::Markdown),
            "sarif" => Ok(Format::Sarif),
            "junit" => Ok(Format::Junit),
            "html" => Ok(Format::Html),
            _ => Err(Error::invalid(
                "output format",
                format!(
                    "{s:?} is not a report format; accepted values are {}",
                    Format::ACCEPTED
                ),
                format!("use one of: {}", Format::ACCEPTED),
            )),
        }
    }
}

/// Options shared by every renderer. Renderers ignore options that do not
/// apply to them.
#[derive(Debug, Clone, Default)]
pub struct RenderOptions {
    /// Use ANSI colour in terminal output. Colour is never the only signal.
    pub color: bool,
    /// Include passing findings and each finding's explanation, remediation
    /// and evidence.
    pub verbose: bool,
    /// A title for the report; defaults to the scenario's name.
    pub title: Option<String>,
}

/// Renders a policy check result.
/// Replaces control characters in every string of a document with U+FFFD
/// (newlines and tabs with a space), so text from a trace cannot drive the
/// terminal: no cursor movement, screen clearing, fake colours or hyperlinks.
pub fn sanitize_for_terminal<T>(value: &T) -> T
where
    T: serde::Serialize + serde::de::DeserializeOwned + Clone,
{
    fn walk(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::String(s) => {
                if s.chars().any(char::is_control) {
                    *s = s
                        .chars()
                        .map(|c| match c {
                            '\n' | '\t' | '\r' => ' ',
                            c if c.is_control() => '\u{fffd}',
                            c => c,
                        })
                        .collect();
                }
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(walk),
            serde_json::Value::Object(o) => o.values_mut().for_each(walk),
            _ => {}
        }
    }
    match serde_json::to_value(value) {
        Ok(mut v) => {
            walk(&mut v);
            serde_json::from_value(v).unwrap_or_else(|_| value.clone())
        }
        Err(_) => value.clone(),
    }
}

pub fn render_check(result: &CheckResult, format: Format, opts: &RenderOptions) -> Result<String> {
    match format {
        Format::Terminal => Ok(terminal::check(&sanitize_for_terminal(result), opts)),
        Format::Json => json::check(result),
        Format::Markdown => Ok(markdown::check(result, opts)),
        Format::Sarif => sarif::render(result),
        Format::Junit => Ok(junit::render(result)),
        Format::Html => Ok(html::render(result, opts)),
    }
}

/// Renders a comparison that has not been checked against a policy.
///
/// Only the terminal, JSON and Markdown formats are available: SARIF, JUnit
/// and HTML describe policy findings.
pub fn render_comparison(
    comparison: &Comparison,
    format: Format,
    opts: &RenderOptions,
) -> Result<String> {
    match format {
        Format::Terminal => Ok(terminal::comparison(
            &sanitize_for_terminal(comparison),
            opts,
        )),
        Format::Json => json::comparison(comparison),
        Format::Markdown => Ok(markdown::comparison(comparison, opts)),
        Format::Sarif | Format::Junit | Format::Html => Err(Error::invalid(
            "report format",
            format!(
                "{} reports describe policy findings, so they need a policy check result",
                format.name()
            ),
            "run `ballast check` to apply a policy, or choose terminal, json or markdown",
        )),
    }
}
