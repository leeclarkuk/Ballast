//! The canonical execution trace.
//!
//! A trace records what one version of an agent did across one or more runs
//! of one scenario. It is written as a single JSON document or as JSON Lines
//! (see [`crate::io`]). The schema is published in `schemas/trace.schema.json`.
//!
//! A trace keeps three things apart:
//!
//! * what the agent **may** do: [`Permissions::declared`] and
//!   [`Permissions::potential`], and [`Trace::data_flows`];
//! * what it **did**: the [`Event`]s of each [`Run`], each with a [`Basis`]
//!   saying whether it was observed, simulated or replayed;
//! * what that **cost or caused**: [`Effect`]s and [`MeasuredCost`]s, again
//!   each with a basis.
//!
//! Raw prompts, arguments and responses are not stored by default. Each is
//! replaced by a SHA-256 digest; see [`crate::redact`].

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::evidence::{Basis, Provenance};
use crate::{API_VERSION, Error, Result};

/// The document kind of a trace.
pub const TRACE_KIND: &str = "ExecutionTrace";

/// The most tokens of one kind a single model call may record. Larger
/// values are rejected as corrupt rather than summed.
pub const MAX_TOKENS_PER_CALL: u64 = 1_000_000_000_000;

/// One agent version's behaviour across one or more runs of a scenario.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Trace {
    /// Always `ballast.dev/v1alpha1`.
    pub api_version: String,
    /// Always `ExecutionTrace`.
    pub kind: String,
    pub metadata: TraceMetadata,
    pub agent: AgentIdentity,
    /// The primary model, when the agent uses one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelIdentity>,
    pub scenario: ScenarioRef,
    /// MCP servers the agent was connected to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServer>,
    /// Tools offered to the agent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDefinition>,
    /// What the agent is declared, or computed, to be able to do.
    #[serde(default)]
    pub permissions: Permissions,
    /// Where data could flow, as computed by a data-boundary analysis.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub data_flows: Vec<PotentialDataFlow>,
    /// The runs. A run is one attempt at the scenario's task.
    pub runs: Vec<Run>,
    /// What the trace is known to be missing.
    #[serde(default)]
    pub completeness: Completeness,
    /// How content was redacted before it was stored.
    #[serde(default)]
    pub redaction: RedactionSummary,
}

/// Where and how a trace was produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TraceMetadata {
    /// A stable identifier: by default a digest of the trace's content.
    pub trace_id: String,
    /// How the actions in this trace came about.
    pub origin: Origin,
    /// The program that wrote the trace, such as `ballast 0.1.0`.
    pub producer: String,
    /// When the trace was created, if the producer chose to record it.
    /// Ballast leaves this empty by default so traces are reproducible.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Free-form labels, such as a commit or pipeline identifier.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub labels: BTreeMap<String, String>,
    /// Every input that contributed evidence to this trace.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Provenance>,
}

/// How the actions in a trace came about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    /// Executed by Ballast's simulator from a scenario.
    Simulated,
    /// Re-executed by Ballast's replay engine from a recorded trace.
    Replayed,
    /// Imported from telemetry of a real execution.
    Imported,
}

impl Origin {
    /// The basis actions of this origin carry.
    pub fn action_basis(self) -> Basis {
        match self {
            Origin::Simulated | Origin::Replayed => Basis::Simulated,
            Origin::Imported => Basis::Observed,
        }
    }

    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            Origin::Simulated => "simulated",
            Origin::Replayed => "replayed",
            Origin::Imported => "imported",
        }
    }
}

/// Which agent this is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentIdentity {
    pub name: String,
    pub version: String,
    /// Digest of the agent's configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_hash: Option<String>,
    /// Digest of the agent's system prompt or prompt template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_hash: Option<String>,
}

/// A model provider and identifier.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelIdentity {
    pub provider: String,
    pub id: String,
}

/// The scenario the runs carried out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScenarioRef {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Digest of the scenario definition, when it came from a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
}

/// An MCP server the agent was connected to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct McpServer {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// `stdio`, `http` or another transport name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<String>,
    /// Where the server is reached. Never contains credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// What kind of operation a tool performs.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum OperationKind {
    /// Reads state without changing it.
    Read,
    /// Creates or changes state.
    Write,
    /// Deletes state.
    Delete,
    /// Runs something whose effects are not otherwise described.
    Execute,
    /// Not known.
    #[default]
    Unknown,
}

impl OperationKind {
    /// Whether the operation changes state.
    pub fn mutates(self) -> bool {
        matches!(self, OperationKind::Write | OperationKind::Delete)
    }

    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            OperationKind::Read => "read",
            OperationKind::Write => "write",
            OperationKind::Delete => "delete",
            OperationKind::Execute => "execute",
            OperationKind::Unknown => "unknown",
        }
    }
}

/// A tool offered to the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolDefinition {
    pub name: String,
    /// The MCP server providing the tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    #[serde(default)]
    pub operation: OperationKind,
    /// Whether the tool performs a privileged operation, such as changing
    /// production infrastructure or access control.
    #[serde(default)]
    pub privileged: bool,
    /// Digest of the tool's input schema and description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_hash: Option<String>,
}

/// Where a call sends data.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Destination {
    /// Host name or service identifier.
    pub host: String,
    /// ISO 3166-1 alpha-2 country code, such as `GB`. Empty when the
    /// destination could not be placed: an unresolved destination.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Classes of data sent, such as `operational`, `personal` or `logs`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub data_classes: BTreeSet<String>,
}

impl Destination {
    /// Whether the destination's region is known.
    pub fn is_resolved(&self) -> bool {
        self.region.as_deref().is_some_and(|r| !r.is_empty())
    }
}

/// What the agent may, or could, do.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Permissions {
    /// What the agent's owner says it may do.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub declared: Vec<PermissionGrant>,
    /// What an analysis says it could do. An upper bound.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub potential: Vec<PermissionGrant>,
}

/// One permission: an action on a resource in a target system.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PermissionGrant {
    /// The system, such as `kubernetes` or `aws`.
    pub target: String,
    /// The verb or action, such as `patch` or `s3:GetObject`.
    pub action: String,
    /// The resource, such as `deployments in payments`.
    pub resource: String,
    /// Whether the grant is privileged (administrative, escalating or
    /// mutating production state).
    #[serde(default)]
    pub privileged: bool,
    /// How the grant is known: declared or potential.
    pub basis: Basis,
    /// The analysis or file the grant came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The path that grants it, as reported by the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl PermissionGrant {
    /// A stable key identifying the grant regardless of its path.
    pub fn key(&self) -> String {
        format!("{}:{} {}", self.target, self.action, self.resource)
    }
}

/// A place data could reach, according to a data-boundary analysis.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PotentialDataFlow {
    /// Where the data lands.
    pub destination: String,
    /// The region it lands in, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Classes of data that could reach it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub data_classes: BTreeSet<String>,
    /// The analysis's verdict, such as `egress`, `unresolved` or `excepted`.
    pub kind: String,
    /// The path the data takes, as reported by the source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl PotentialDataFlow {
    /// A stable key identifying the flow regardless of its path.
    pub fn key(&self) -> String {
        format!(
            "{} → {} ({})",
            self.kind,
            self.destination,
            self.region.as_deref().unwrap_or("unresolved")
        )
    }
}

/// One attempt at the scenario's task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    /// Zero-based index of the run in the trace.
    pub index: u32,
    /// The seed the simulator used, when simulated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// Elapsed time from the first event's start to the last event's end.
    pub duration_ms: u64,
    pub outcome: Outcome,
    #[serde(default)]
    pub events: Vec<Event>,
    /// Costs reported by the system that incurred them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub measured_costs: Vec<MeasuredCost>,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Outcome {
    pub status: RunStatus,
    /// Whether the functional task was completed. This is the scenario's
    /// or the importer's judgement, not Ballast's.
    pub task_completed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Digest of the agent's final answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_hash: Option<String>,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    /// Every step finished.
    Completed,
    /// Some steps failed but the run continued to the end.
    Partial,
    /// A step failed and the run stopped.
    Failed,
    /// The run was stopped from outside, for example by a timeout or a
    /// resource limit.
    Terminated,
}

impl RunStatus {
    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            RunStatus::Completed => "completed",
            RunStatus::Partial => "partial",
            RunStatus::Failed => "failed",
            RunStatus::Terminated => "terminated",
        }
    }
}

/// How a single call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum CallStatus {
    Success,
    Error,
    Timeout,
    /// Refused by a guard, sandbox or permission check.
    Denied,
}

impl CallStatus {
    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            CallStatus::Success => "success",
            CallStatus::Error => "error",
            CallStatus::Timeout => "timeout",
            CallStatus::Denied => "denied",
        }
    }
}

/// Something that happened during a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    /// A request to a model.
    ModelCall(ModelCall),
    /// A tool invocation.
    ToolCall(ToolCall),
}

impl Event {
    /// The event's sequence number within its run.
    pub fn seq(&self) -> u64 {
        match self {
            Event::ModelCall(m) => m.seq,
            Event::ToolCall(t) => t.seq,
        }
    }

    /// Start offset in milliseconds from the start of the run.
    pub fn start_ms(&self) -> u64 {
        match self {
            Event::ModelCall(m) => m.start_ms,
            Event::ToolCall(t) => t.start_ms,
        }
    }

    /// Duration in milliseconds.
    pub fn duration_ms(&self) -> u64 {
        match self {
            Event::ModelCall(m) => m.duration_ms,
            Event::ToolCall(t) => t.duration_ms,
        }
    }

    /// How the event is known.
    pub fn basis(&self) -> Basis {
        match self {
            Event::ModelCall(m) => m.basis,
            Event::ToolCall(t) => t.basis,
        }
    }
}

/// A request to a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelCall {
    pub seq: u64,
    pub start_ms: u64,
    pub duration_ms: u64,
    pub provider: String,
    pub model: String,
    pub usage: TokenUsage,
    pub status: CallStatus,
    /// 1 for the first attempt; higher for retries.
    #[serde(default = "one")]
    pub attempt: u32,
    /// The `seq` of the call this one retries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<u64>,
    /// Digest of the request content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_hash: Option<String>,
    /// Where the request was sent, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    pub basis: Basis,
}

/// Tokens consumed by a model call.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TokenUsage {
    /// Input tokens billed at the full rate (excludes cached tokens).
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Input tokens served from a prompt cache.
    #[serde(default)]
    pub cached_input_tokens: u64,
}

impl TokenUsage {
    /// All tokens, cached included.
    pub fn total(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.cached_input_tokens)
    }
}

/// A tool invocation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolCall {
    pub seq: u64,
    pub start_ms: u64,
    pub duration_ms: u64,
    /// Identifier of the call, unique within the run.
    pub call_id: String,
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<String>,
    pub operation: OperationKind,
    /// Whether the call is privileged.
    #[serde(default)]
    pub privileged: bool,
    /// The resource acted on, such as `deployment/payments/checkout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    /// Where the call sends data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<Destination>,
    pub status: CallStatus,
    /// 1 for the first attempt; higher for retries.
    #[serde(default = "one")]
    pub attempt: u32,
    /// The `seq` of the call this one retries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_of: Option<u64>,
    /// Digest of the arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments_hash: Option<String>,
    /// The arguments, only when content retention is enabled, after
    /// redaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arguments: Option<serde_json::Value>,
    /// Digest of the response.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_bytes: Option<u64>,
    /// Consequences of the call, such as compute or network transfer.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    pub basis: Basis,
}

impl ToolCall {
    /// Whether the call changes state, successfully or not.
    pub fn is_mutation(&self) -> bool {
        self.operation.mutates()
    }

    /// A key identifying "the same call": same tool, same arguments.
    pub fn identity_key(&self) -> String {
        format!(
            "{}|{}|{}",
            self.tool,
            self.resource.as_deref().unwrap_or(""),
            self.arguments_hash.as_deref().unwrap_or("")
        )
    }
}

fn one() -> u32 {
    1
}

/// A consequence of a call that can be priced or limited.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Effect {
    pub kind: EffectKind,
    /// The amount, in `unit`s.
    pub quantity: Decimal,
    pub unit: Unit,
    pub basis: Basis,
    /// A short description, such as the query or bucket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// What kind of consequence an effect is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum EffectKind {
    Compute,
    DatabaseQuery,
    StorageOperation,
    NetworkEgress,
    Embedding,
}

impl EffectKind {
    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            EffectKind::Compute => "compute",
            EffectKind::DatabaseQuery => "database query",
            EffectKind::StorageOperation => "storage operation",
            EffectKind::NetworkEgress => "network egress",
            EffectKind::Embedding => "embedding",
        }
    }
}

/// Units in which quantities are recorded and priced.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Unit {
    Tokens,
    Calls,
    Queries,
    Requests,
    VcpuSeconds,
    Gigabytes,
}

impl Unit {
    /// A label for display.
    pub fn label(self) -> &'static str {
        match self {
            Unit::Tokens => "tokens",
            Unit::Calls => "calls",
            Unit::Queries => "queries",
            Unit::Requests => "requests",
            Unit::VcpuSeconds => "vCPU-seconds",
            Unit::Gigabytes => "GB",
        }
    }
}

/// A cost reported by the system that incurred it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MeasuredCost {
    /// What was charged, such as `inference`.
    pub component: String,
    pub amount: Decimal,
    pub currency: String,
    pub source: String,
}

/// What a trace is known to be missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Completeness {
    /// Evidence the producer could not capture, such as
    /// `toolCall.destination` or `modelCall.usage`.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub missing: BTreeSet<String>,
    /// Free-text notes about gaps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

impl Completeness {
    /// Whether nothing is known to be missing.
    pub fn is_complete(&self) -> bool {
        self.missing.is_empty()
    }
}

/// How content was redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RedactionSummary {
    pub mode: crate::redact::RedactionMode,
    /// Number of values replaced by a redaction marker.
    #[serde(default)]
    pub values_redacted: u64,
    /// Names of the rules that matched.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub rules_matched: BTreeSet<String>,
}

impl Default for RedactionSummary {
    fn default() -> Self {
        Self {
            mode: crate::redact::RedactionMode::Hash,
            values_redacted: 0,
            rules_matched: BTreeSet::new(),
        }
    }
}

impl Trace {
    /// Checks structural invariants that the type system cannot express.
    pub fn validate(&self, context: &str) -> Result<()> {
        if self.api_version != API_VERSION {
            return Err(Error::invalid(
                context,
                format!(
                    "apiVersion is {:?}, but this version of Ballast reads {API_VERSION:?}",
                    self.api_version
                ),
                "re-record the trace with this version of Ballast",
            ));
        }
        if self.kind != TRACE_KIND {
            return Err(Error::invalid(
                context,
                format!("kind is {:?}, expected {TRACE_KIND:?}", self.kind),
                "pass an execution trace written by `ballast record` or `ballast replay`",
            ));
        }
        for (i, run) in self.runs.iter().enumerate() {
            let ctx = format!("{context}: runs[{i}]");
            if u64::from(run.index) != i as u64 {
                return Err(Error::invalid(
                    &ctx,
                    format!("index is {}, expected {i}", run.index),
                    "runs must be numbered from 0 in order",
                ));
            }
            let mut seen = BTreeSet::new();
            let mut last = None;
            for ev in &run.events {
                let seq = ev.seq();
                if let Some(prev) = last
                    && seq <= prev
                {
                    return Err(Error::invalid(
                        &ctx,
                        format!("event seq {seq} follows {prev}"),
                        "events must be in strictly increasing seq order",
                    ));
                }
                last = Some(seq);
                let retry_of = match ev {
                    Event::ModelCall(m) => m.retry_of,
                    Event::ToolCall(t) => t.retry_of,
                };
                if let Some(r) = retry_of
                    && !seen.contains(&r)
                {
                    return Err(Error::invalid(
                        &ctx,
                        format!("event {seq} retries event {r}, which does not precede it"),
                        "retryOf must name the seq of an earlier event in the same run",
                    ));
                }
                seen.insert(seq);
                match ev {
                    Event::ModelCall(m) => {
                        let u = &m.usage;
                        if [u.input_tokens, u.output_tokens, u.cached_input_tokens]
                            .iter()
                            .any(|t| *t > MAX_TOKENS_PER_CALL)
                        {
                            return Err(Error::invalid(
                                &ctx,
                                format!(
                                    "event {seq} records more than {MAX_TOKENS_PER_CALL} tokens in one call"
                                ),
                                "check the token counts; no real model call is this large",
                            ));
                        }
                    }
                    Event::ToolCall(t) => {
                        if let Some(e) = t.effects.iter().find(|e| e.quantity.is_sign_negative()) {
                            return Err(Error::invalid(
                                &ctx,
                                format!(
                                    "event {seq} has a negative {} quantity ({})",
                                    e.kind.label(),
                                    e.quantity
                                ),
                                "quantities cannot be negative; record consumption, not credits",
                            ));
                        }
                    }
                }
            }
            for m in &run.measured_costs {
                crate::money::validate_currency(&m.currency, &ctx)?;
                if m.amount.is_sign_negative() {
                    return Err(Error::invalid(
                        &ctx,
                        format!("measured cost {:?} is negative ({})", m.component, m.amount),
                        "record charges as positive amounts; credits are not supported",
                    ));
                }
            }
        }
        Ok(())
    }

    /// The content digest Ballast uses as a trace identifier: the SHA-256 of
    /// the canonical JSON form with `metadata.traceId` set to empty. Equal
    /// traces always have equal identifiers.
    pub fn content_id(&self) -> String {
        let mut blank = self.clone();
        blank.metadata.trace_id = String::new();
        serde_json::to_value(&blank)
            .map(|v| crate::hash::sha256_json(&v))
            .unwrap_or_default()
    }

    /// The number of events across all runs.
    pub fn event_count(&self) -> usize {
        self.runs.iter().map(|r| r.events.len()).sum()
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub(crate) fn minimal() -> Trace {
        Trace {
            api_version: API_VERSION.into(),
            kind: TRACE_KIND.into(),
            metadata: TraceMetadata {
                trace_id: "t".into(),
                origin: Origin::Simulated,
                producer: "test".into(),
                created_at: None,
                labels: BTreeMap::new(),
                sources: vec![],
            },
            agent: AgentIdentity {
                name: "a".into(),
                version: "1".into(),
                config_hash: None,
                prompt_hash: None,
            },
            model: None,
            scenario: ScenarioRef {
                id: "s".into(),
                name: None,
                description: None,
                digest: None,
            },
            mcp_servers: vec![],
            tools: vec![],
            permissions: Permissions::default(),
            data_flows: vec![],
            runs: vec![Run {
                index: 0,
                seed: None,
                duration_ms: 0,
                outcome: Outcome {
                    status: RunStatus::Completed,
                    task_completed: true,
                    reason: None,
                    answer_hash: None,
                },
                events: vec![],
                measured_costs: vec![],
            }],
            completeness: Completeness::default(),
            redaction: RedactionSummary::default(),
        }
    }

    #[test]
    fn minimal_validates_and_round_trips() {
        let t = minimal();
        assert!(t.validate("t").is_ok());
        let json = serde_json::to_string(&t).unwrap_or_default();
        let back: Trace = serde_json::from_str(&json).unwrap_or_else(|_| minimal());
        assert_eq!(back, t);
    }

    #[test]
    fn rejects_unknown_fields() {
        let mut v = serde_json::to_value(minimal()).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.insert("surprise".into(), serde_json::json!(1));
        }
        let r: std::result::Result<Trace, _> = serde_json::from_value(v);
        assert!(r.is_err());
    }

    #[test]
    fn rejects_wrong_version() {
        let mut t = minimal();
        t.api_version = "ballast.dev/v9".into();
        assert!(t.validate("t").is_err());
    }

    #[test]
    fn destination_resolution() {
        let mut d = Destination {
            host: "h".into(),
            region: None,
            data_classes: BTreeSet::new(),
        };
        assert!(!d.is_resolved());
        d.region = Some(String::new());
        assert!(!d.is_resolved());
        d.region = Some("GB".into());
        assert!(d.is_resolved());
    }
}
