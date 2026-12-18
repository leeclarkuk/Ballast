#![allow(clippy::panic)]
#![allow(dead_code)]

use ballast_core::trace::{Event, ToolCall, Trace};
use ballast_replay::Scenario;

/// Parses a scenario from inline YAML, failing the test with the full error.
pub fn scenario(yaml: &str) -> Scenario {
    match Scenario::parse(yaml, "test scenario") {
        Ok(s) => s,
        Err(e) => panic!("scenario should be valid: {e}"),
    }
}

/// The error message for a scenario that should be rejected.
pub fn rejection(yaml: &str) -> String {
    match Scenario::parse(yaml, "test scenario") {
        Ok(_) => panic!("scenario should have been rejected"),
        Err(e) => format!("{e} | {}", e.hint().unwrap_or_default()),
    }
}

/// A minimal scenario with the given extra top-level YAML and steps.
pub fn doc(head: &str, steps: &str) -> String {
    format!(
        "apiVersion: ballast.dev/v1alpha1\nkind: Scenario\nmetadata: {{name: t}}\nagent: {{name: a, version: '1'}}\nmodel: {{provider: p, id: m}}\n{head}\nsteps:\n{steps}\n"
    )
}

/// The tool calls of one run.
pub fn tool_calls(trace: &Trace, run: usize) -> Vec<&ToolCall> {
    trace.runs[run]
        .events
        .iter()
        .filter_map(|e| match e {
            Event::ToolCall(t) => Some(t),
            Event::ModelCall(_) => None,
        })
        .collect()
}

pub const BASIC: &str = include_str!("../data/basic.yaml");
