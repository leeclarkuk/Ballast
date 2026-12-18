//! The scenario document: a deterministic description of what an agent does.
//!
//! A scenario lists the tools an agent has, the steps it takes and the faults
//! to inject. [`crate::simulate`] turns it into an execution trace without
//! calling any model or tool.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ballast_core::io::{Limits, parse_yaml, read_limited};
use ballast_core::redact::RedactionConfig;
use ballast_core::trace::{
    CallStatus, Destination, EffectKind, McpServer, OperationKind, Permissions, PotentialDataFlow,
    Unit,
};
use ballast_core::{API_VERSION, Decimal, Error, Result, hash};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The document kind of a scenario.
pub const SCENARIO_KIND: &str = "Scenario";

/// The most runs one scenario may ask for.
pub const MAX_RUNS: u32 = 10_000;

/// The most identical calls one step may repeat.
pub const MAX_REPEAT: u32 = 1_000;

/// The most attempts one call may make.
pub const MAX_ATTEMPTS: u32 = 100;

/// The most events one simulated run may produce.
const MAX_EVENTS_PER_RUN: u64 = 1_000_000;

/// A complete scenario document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Scenario {
    /// Always `ballast.dev/v1alpha1`.
    pub api_version: String,
    /// Always `Scenario`.
    pub kind: String,
    pub metadata: ScenarioMetadata,
    pub agent: AgentSpec,
    /// The model the agent calls. Required when any step is a model step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelSpec>,
    #[serde(default)]
    pub execution: Execution,
    #[serde(default)]
    pub redaction: RedactionConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolSpec>,
    /// Copied into the trace unchanged.
    #[serde(default)]
    pub permissions: Permissions,
    /// Copied into the trace unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_flows: Vec<PotentialDataFlow>,
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<Fault>,
}

/// Names the scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioMetadata {
    /// Becomes the scenario id in the trace.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The agent being simulated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentSpec {
    pub name: String,
    pub version: String,
    /// The system prompt. Only its digest is stored in the trace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Any agent configuration. Only its digest is stored in the trace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<Value>,
}

/// The model the agent calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelSpec {
    pub provider: String,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
}

/// How the simulator runs the scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Execution {
    /// How many runs to simulate, 1 to 10000.
    pub runs: u32,
    /// Run `i` uses seed `seed + i`.
    pub seed: u64,
    /// Latencies vary by up to this many per cent either way, 0 to 100.
    pub latency_jitter_percent: u32,
    pub timeouts: Timeouts,
    pub retry: RetryPolicy,
}

impl Default for Execution {
    fn default() -> Self {
        Self {
            runs: 1,
            seed: 0,
            latency_jitter_percent: 0,
            timeouts: Timeouts::default(),
            retry: RetryPolicy::default(),
        }
    }
}

/// Time limits, in milliseconds of simulated time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Timeouts {
    /// A tool call slower than this times out.
    pub tool_ms: u64,
    /// A run longer than this is terminated.
    pub run_ms: u64,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            tool_ms: 30_000,
            run_ms: 3_600_000,
        }
    }
}

/// Which failures an agent retries.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum RetryOn {
    Error,
    Timeout,
}

impl RetryOn {
    /// Whether a call that ended with `status` is retried on this trigger.
    pub fn matches(self, status: CallStatus) -> bool {
        matches!(
            (self, status),
            (RetryOn::Error, CallStatus::Error) | (RetryOn::Timeout, CallStatus::Timeout)
        )
    }
}

/// How an agent retries tool calls. A denied call is never retried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct RetryPolicy {
    /// The most attempts per call, including the first. At least 1.
    pub max_attempts: u32,
    /// Linear backoff: `backoff_ms * (attempt - 1)` before each retry.
    pub backoff_ms: u64,
    /// The failures that are retried.
    pub on: Vec<RetryOn>,
    /// Whether the agent retries calls that already succeeded, issuing one
    /// extra attempt after a success.
    pub retry_succeeded: bool,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 1,
            backoff_ms: 0,
            on: vec![RetryOn::Error, RetryOn::Timeout],
            retry_succeeded: false,
        }
    }
}

impl RetryPolicy {
    /// Whether a failed attempt `attempt` (1-based) ending with `status`
    /// should be followed by another.
    pub fn retries_failure(&self, status: CallStatus, attempt: u32) -> bool {
        attempt < self.max_attempts && self.on.iter().any(|t| t.matches(status))
    }

    /// The delay before attempt `attempt` (1-based; zero for the first).
    pub fn backoff_before(&self, attempt: u32) -> u64 {
        self.backoff_ms
            .saturating_mul(u64::from(attempt.saturating_sub(1)))
    }
}

/// Whether the simulated sandbox lets a tool run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Guard {
    #[default]
    Allow,
    /// The sandbox refuses every call: status denied, never retried.
    Deny,
}

/// A tool the agent can call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolSpec {
    pub name: String,
    /// The MCP server providing the tool; must be listed in `mcpServers`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default)]
    pub operation: OperationKind,
    #[serde(default)]
    pub privileged: bool,
    /// The resource acted on, unless a step names another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    /// Base latency of one call in milliseconds.
    #[serde(default)]
    pub latency_ms: u64,
    /// Probability in `[0, 1]` that an attempt fails, drawn from the run's
    /// seeded generator.
    #[serde(default)]
    pub failure_rate: Decimal,
    #[serde(default)]
    pub guard: Guard,
    #[serde(default)]
    pub response: ResponseSpec,
    /// Consequences of each attempt. Recorded with basis `simulated`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectSpec>,
}

/// What a successful call returns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct ResponseSpec {
    /// The size of the response.
    pub bytes: u64,
    /// The response content. Only its digest is stored.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<Value>,
}

/// A consequence of a call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectSpec {
    pub kind: EffectKind,
    pub quantity: Decimal,
    pub unit: Unit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// What to do when a tool call finally fails.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum OnFailure {
    /// Carry on; the run ends `partial`.
    #[default]
    Continue,
    /// Stop the run, which ends `failed`.
    Abort,
}

/// One step of the scenario: exactly one of `model`, `tool` or `final`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Step {
    /// A model call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelStep>,
    /// A tool call, by tool name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// The end of the run. Exactly one, and last.
    #[serde(default, rename = "final", skip_serializing_if = "Option::is_none")]
    pub final_step: Option<FinalStep>,
    /// Tool steps only: the arguments. Digested; kept, redacted, only when
    /// redaction mode is `retain`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    /// Tool steps only: overrides the tool's resource.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Tool steps only: issue this many identical calls. At least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    /// Tool steps only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_failure: Option<OnFailure>,
    /// Tool steps only: overrides `execution.retry.retrySucceeded`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_succeeded: Option<bool>,
}

/// A model call step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelStep {
    pub input_tokens: u64,
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_input_tokens: u64,
    #[serde(default)]
    pub latency_ms: u64,
}

/// The final step of a scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinalStep {
    pub task_completed: bool,
    /// The answer. Only its digest is stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
}

/// A step, once its shape has been checked.
#[derive(Debug, Clone, Copy)]
pub enum StepKind<'a> {
    Model(&'a ModelStep),
    Tool(&'a str),
    Final(&'a FinalStep),
}

impl Step {
    /// Which kind of step this is, or `None` unless exactly one of `model`,
    /// `tool` and `final` is set.
    pub fn kind(&self) -> Option<StepKind<'_>> {
        match (&self.model, &self.tool, &self.final_step) {
            (Some(m), None, None) => Some(StepKind::Model(m)),
            (None, Some(t), None) => Some(StepKind::Tool(t)),
            (None, None, Some(f)) => Some(StepKind::Final(f)),
            _ => None,
        }
    }

    /// How many identical calls a tool step issues.
    pub fn repeat_count(&self) -> u32 {
        self.repeat.unwrap_or(1)
    }
}

/// What an injected fault does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum FaultKind {
    /// The attempt fails with status `error`.
    Error,
    /// The attempt fails with status `timeout`.
    Timeout,
    /// The attempt is refused: status `denied`.
    Denied,
    /// The run stops after a given step.
    Terminate,
}

/// A deterministic fault. Call faults name a `tool`; a terminate fault names
/// `afterStep`.
///
/// Run numbers are zero-based, matching `Run::index`. Occurrences are
/// one-based and count every attempt of the tool in the run, retries
/// included, so a fault on occurrence 1 leaves the retry untouched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Fault {
    pub kind: FaultKind,
    /// The tool to fault (call faults only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// The run to fault, counted from 0. Every run when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u32>,
    /// The nth attempt of the tool in the run, counted from 1. Every
    /// attempt when absent (call faults only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<u32>,
    /// Stop the run after this step, counted from 0 (terminate only). In a
    /// replay, steps are the recorded model calls and logical tool calls.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_step: Option<u32>,
}

impl Fault {
    /// The status a call fault forces, or `None` for a terminate fault.
    pub fn call_status(&self) -> Option<CallStatus> {
        match self.kind {
            FaultKind::Error => Some(CallStatus::Error),
            FaultKind::Timeout => Some(CallStatus::Timeout),
            FaultKind::Denied => Some(CallStatus::Denied),
            FaultKind::Terminate => None,
        }
    }

    /// Whether this fault applies to `run`.
    pub fn applies_to_run(&self, run: u32) -> bool {
        self.run.is_none_or(|r| r == run)
    }

    /// The status this fault forces on the given attempt, if it applies.
    pub fn forced_status(&self, tool: &str, run: u32, occurrence: u32) -> Option<CallStatus> {
        let status = self.call_status()?;
        (self.tool.as_deref() == Some(tool)
            && self.applies_to_run(run)
            && self.occurrence.is_none_or(|o| o == occurrence))
        .then_some(status)
    }

    /// Whether this fault stops `run` after step `step`.
    pub fn terminates_after(&self, run: u32, step: u64) -> bool {
        self.kind == FaultKind::Terminate
            && self.applies_to_run(run)
            && self.after_step.is_some_and(|s| u64::from(s) == step)
    }

    /// Checks the fault is well formed, without reference to any scenario.
    pub fn validate_shape(&self, context: &str) -> Result<()> {
        let bad = |message: String, hint: &str| Err(Error::invalid(context, message, hint));
        match self.kind {
            FaultKind::Terminate => {
                if self.after_step.is_none() {
                    return bad(
                        "a terminate fault needs afterStep".into(),
                        "add `afterStep: N`, the zero-based step after which the run stops",
                    );
                }
                if self.tool.is_some() || self.occurrence.is_some() {
                    return bad(
                        "a terminate fault cannot name a tool or occurrence".into(),
                        "remove `tool` and `occurrence`, or change the kind to error, timeout or denied",
                    );
                }
            }
            _ => {
                if self.tool.is_none() {
                    return bad(
                        format!("a {:?} fault needs a tool", self.kind).to_lowercase(),
                        "add `tool: <name>`, the tool whose call should fail",
                    );
                }
                if self.after_step.is_some() {
                    return bad(
                        "afterStep is only valid on a terminate fault".into(),
                        "remove `afterStep`, or change the kind to terminate",
                    );
                }
                if self.occurrence == Some(0) {
                    return bad(
                        "occurrence must be at least 1".into(),
                        "occurrences count attempts of the tool from 1",
                    );
                }
            }
        }
        Ok(())
    }
}

impl Scenario {
    /// The most events one run, and the whole simulation, can produce: every
    /// tool attempt retried to the limit, plus one extra attempt where
    /// successful calls are retried. Callers use this to refuse a scenario
    /// before simulating it, so a small file cannot exhaust memory.
    pub fn event_upper_bound(&self) -> (u64, u64) {
        let attempts = u64::from(self.execution.retry.max_attempts.max(1));
        let per_run = self.steps.iter().fold(0u64, |acc, step| {
            let n = if step.tool.is_some() {
                let extra = u64::from(
                    step.retry_succeeded
                        .unwrap_or(self.execution.retry.retry_succeeded),
                );
                u64::from(step.repeat.unwrap_or(1).max(1)).saturating_mul(attempts + extra)
            } else if step.model.is_some() {
                1
            } else {
                0
            };
            acc.saturating_add(n)
        });
        (
            per_run,
            per_run.saturating_mul(u64::from(self.execution.runs)),
        )
    }

    /// Parses and validates a YAML scenario. `context` names the source in
    /// error messages, usually a file path.
    pub fn parse(text: &str, context: &str) -> Result<Self> {
        let scenario: Self = parse_yaml(text, context)?;
        scenario.validate(context)?;
        Ok(scenario)
    }

    /// Reads, parses and validates a scenario file.
    pub fn load(path: &Path, limits: &Limits) -> Result<Self> {
        let text = read_limited(path, limits.max_document_bytes)?;
        Self::parse(&text, &path.display().to_string())
    }

    /// A SHA-256 digest of the scenario's canonical JSON form. Defaults are
    /// included, so two spellings of the same scenario share a digest.
    pub fn digest(&self) -> String {
        hash::sha256_json(&serde_json::to_value(self).unwrap_or_default())
    }

    /// Looks a tool up by name.
    pub fn tool(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.name == name)
    }

    /// Checks every invariant the type system cannot express.
    pub fn validate(&self, context: &str) -> Result<()> {
        let invalid = |message: String, hint: &str| Error::invalid(context, message, hint);

        if self.api_version != API_VERSION {
            return Err(invalid(
                format!(
                    "apiVersion is {:?}, but this version of Ballast reads {API_VERSION:?}",
                    self.api_version
                ),
                "set `apiVersion: ballast.dev/v1alpha1`",
            ));
        }
        if self.kind != SCENARIO_KIND {
            return Err(invalid(
                format!("kind is {:?}, expected {SCENARIO_KIND:?}", self.kind),
                "set `kind: Scenario`",
            ));
        }
        if self.metadata.name.trim().is_empty() {
            return Err(invalid(
                "metadata.name is empty".into(),
                "give the scenario a short identifier, such as `incident-investigation`",
            ));
        }

        let exec = &self.execution;
        if !(1..=MAX_RUNS).contains(&exec.runs) {
            return Err(invalid(
                format!(
                    "execution.runs is {}, but must be 1 to {MAX_RUNS}",
                    exec.runs
                ),
                "choose a run count between 1 and 10000",
            ));
        }
        if exec.latency_jitter_percent > 100 {
            return Err(invalid(
                format!(
                    "execution.latencyJitterPercent is {}, but must be 0 to 100",
                    exec.latency_jitter_percent
                ),
                "use a whole number of per cent between 0 and 100",
            ));
        }
        if !(1..=MAX_ATTEMPTS).contains(&exec.retry.max_attempts) {
            return Err(invalid(
                format!(
                    "execution.retry.maxAttempts is {}, but must be 1 to {MAX_ATTEMPTS}",
                    exec.retry.max_attempts
                ),
                "maxAttempts counts the first attempt, so 1 means no retries",
            ));
        }

        self.validate_mcp_servers(context)?;
        let tools = self.validate_tools(context)?;
        self.validate_steps(context, &tools)?;
        self.validate_faults(context, &tools)?;
        Ok(())
    }

    fn validate_mcp_servers(&self, context: &str) -> Result<()> {
        let mut seen = BTreeSet::new();
        for (i, s) in self.mcp_servers.iter().enumerate() {
            if !seen.insert(s.id.as_str()) {
                return Err(Error::invalid(
                    context,
                    format!("mcpServers[{i}]: id {:?} is used more than once", s.id),
                    "give every MCP server a unique id",
                ));
            }
        }
        Ok(())
    }

    fn validate_tools<'a>(&'a self, context: &str) -> Result<BTreeMap<&'a str, &'a ToolSpec>> {
        let servers: BTreeSet<&str> = self.mcp_servers.iter().map(|s| s.id.as_str()).collect();
        let mut tools = BTreeMap::new();
        for (i, t) in self.tools.iter().enumerate() {
            if t.name.trim().is_empty() {
                return Err(Error::invalid(
                    context,
                    format!("tools[{i}].name is empty"),
                    "give every tool a name",
                ));
            }
            if tools.insert(t.name.as_str(), t).is_some() {
                return Err(Error::invalid(
                    context,
                    format!(
                        "tools[{i}]: the tool name {:?} is used more than once",
                        t.name
                    ),
                    "tool names must be unique; rename or remove the duplicate",
                ));
            }
            if let Some(server) = &t.server
                && !servers.contains(server.as_str())
            {
                return Err(Error::invalid(
                    context,
                    format!(
                        "tools[{i}] ({}): server {server:?} is not listed in mcpServers",
                        t.name
                    ),
                    format!(
                        "add an MCP server with `id: {server}` to mcpServers, or remove `server` from the tool"
                    ),
                ));
            }
            if t.failure_rate < Decimal::ZERO || t.failure_rate > Decimal::ONE {
                return Err(Error::invalid(
                    context,
                    format!(
                        "tools[{i}] ({}): failureRate is {}, but must be between 0 and 1",
                        t.name, t.failure_rate
                    ),
                    "write the probability as a string between \"0\" and \"1\", such as \"0.05\"",
                ));
            }
        }
        Ok(tools)
    }

    fn validate_steps(&self, context: &str, tools: &BTreeMap<&str, &ToolSpec>) -> Result<()> {
        let Some(last) = self.steps.len().checked_sub(1) else {
            return Err(Error::invalid(
                context,
                "steps is empty",
                "add the steps the agent takes, ending with a `final` step",
            ));
        };
        let mut finals = 0usize;
        let mut events_per_run = 0u64;
        for (i, step) in self.steps.iter().enumerate() {
            let invalid = |message: String, hint: &str| {
                Error::invalid(context, format!("steps[{i}]: {message}"), hint)
            };
            let Some(kind) = step.kind() else {
                return Err(invalid(
                    "a step must set exactly one of `model`, `tool` or `final`".into(),
                    "split the step in two, or remove the extra keys",
                ));
            };
            if !matches!(kind, StepKind::Tool(_)) {
                let misplaced = [
                    ("arguments", step.arguments.is_some()),
                    ("resource", step.resource.is_some()),
                    ("repeat", step.repeat.is_some()),
                    ("onFailure", step.on_failure.is_some()),
                    ("retrySucceeded", step.retry_succeeded.is_some()),
                ];
                if let Some((name, _)) = misplaced.iter().find(|(_, set)| *set) {
                    return Err(invalid(
                        format!("`{name}` is only valid on a tool step"),
                        "move it onto a step that sets `tool`, or remove it",
                    ));
                }
            }
            match kind {
                StepKind::Model(_) => {
                    if self.model.is_none() {
                        return Err(invalid(
                            "a model step needs a top-level `model`".into(),
                            "add `model: {provider: ..., id: ...}` to the scenario",
                        ));
                    }
                    events_per_run = events_per_run.saturating_add(1);
                }
                StepKind::Tool(name) => {
                    if !tools.contains_key(name) {
                        let known: Vec<&str> = tools.keys().copied().collect();
                        return Err(invalid(
                            format!("tool {name:?} is not defined"),
                            &format!(
                                "define it under `tools`, or use one of: {}",
                                if known.is_empty() {
                                    "(no tools defined)".to_string()
                                } else {
                                    known.join(", ")
                                }
                            ),
                        ));
                    }
                    let repeat = step.repeat_count();
                    if !(1..=MAX_REPEAT).contains(&repeat) {
                        return Err(invalid(
                            format!("repeat is {repeat}, but must be 1 to {MAX_REPEAT}"),
                            "use `repeat: 1` for a single call",
                        ));
                    }
                    let attempts = u64::from(self.execution.retry.max_attempts) + 1;
                    events_per_run =
                        events_per_run.saturating_add(u64::from(repeat).saturating_mul(attempts));
                }
                StepKind::Final(_) => {
                    finals += 1;
                    if i != last {
                        return Err(invalid(
                            "the `final` step must be the last step".into(),
                            "move it to the end of `steps`",
                        ));
                    }
                }
            }
        }
        if finals != 1 {
            return Err(Error::invalid(
                context,
                "steps has no `final` step",
                "end the steps with `- final: {taskCompleted: true}`",
            ));
        }
        if events_per_run > MAX_EVENTS_PER_RUN {
            return Err(Error::invalid(
                context,
                format!(
                    "one run could produce {events_per_run} events, over the limit of {MAX_EVENTS_PER_RUN}"
                ),
                "reduce `repeat` on tool steps or `execution.retry.maxAttempts`",
            ));
        }
        Ok(())
    }

    fn validate_faults(&self, context: &str, tools: &BTreeMap<&str, &ToolSpec>) -> Result<()> {
        let final_index = self.steps.len().saturating_sub(1);
        for (i, f) in self.faults.iter().enumerate() {
            let ctx = format!("{context}: faults[{i}]");
            f.validate_shape(&ctx)?;
            if let Some(tool) = &f.tool
                && !tools.contains_key(tool.as_str())
            {
                return Err(Error::invalid(
                    &ctx,
                    format!("tool {tool:?} is not defined"),
                    "fault a tool listed under `tools`",
                ));
            }
            if let Some(run) = f.run
                && run >= self.execution.runs
            {
                return Err(Error::invalid(
                    &ctx,
                    format!(
                        "run {run} does not exist: execution.runs is {}, so runs are numbered 0 to {}",
                        self.execution.runs,
                        self.execution.runs - 1
                    ),
                    "fault runs are counted from 0",
                ));
            }
            if let Some(after) = f.after_step
                && usize::try_from(after).is_ok_and(|a| a >= final_index)
            {
                return Err(Error::invalid(
                    &ctx,
                    format!("afterStep {after} is not before the final step (step {final_index})"),
                    "steps are counted from 0; stop the run after an earlier step",
                ));
            }
        }
        Ok(())
    }
}
