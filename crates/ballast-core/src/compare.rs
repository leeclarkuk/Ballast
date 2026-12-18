//! The result of comparing a baseline trace with a candidate trace.
//!
//! These types are produced by `ballast-diff` and `ballast-cost`, consumed by
//! `ballast-policy` and rendered by `ballast-report`. They are a stable,
//! machine-readable interface: `ballast compare --format json` writes a
//! [`Comparison`].

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::evidence::Basis;
use crate::trace::{AgentIdentity, Completeness, ModelIdentity, Origin, ScenarioRef};

/// Which side of a comparison something belongs to.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Baseline,
    Candidate,
}

impl Side {
    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            Side::Baseline => "baseline",
            Side::Candidate => "candidate",
        }
    }
}

/// The six dimensions Ballast compares, plus evidence itself.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    Behaviour,
    Infrastructure,
    DataGovernance,
    Financial,
    Performance,
    Reliability,
    Evidence,
}

impl Category {
    /// A title-case label.
    pub fn label(self) -> &'static str {
        match self {
            Category::Behaviour => "Behaviour",
            Category::Infrastructure => "Infrastructure",
            Category::DataGovernance => "Data governance",
            Category::Financial => "Financial",
            Category::Performance => "Performance",
            Category::Reliability => "Reliability",
            Category::Evidence => "Evidence",
        }
    }
}

/// A pointer to the evidence behind a change or finding.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceRef {
    pub side: Side,
    /// The run, when the evidence is a single event or run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<u32>,
    /// The event's `seq`, when the evidence is a single event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    /// What the evidence shows, in a sentence.
    pub summary: String,
    pub basis: Basis,
}

/// Aggregated measurements of one trace. Counts are totals across runs
/// unless named `per_run`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Metrics {
    pub runs: u64,
    pub completed_runs: u64,
    pub partial_runs: u64,
    pub failed_runs: u64,
    pub terminated_runs: u64,
    /// Runs whose task was completed.
    pub successful_tasks: u64,
    /// `successful_tasks / runs`; empty when there are no runs.
    pub success_rate: Option<Decimal>,

    pub tool_calls: u64,
    pub tool_calls_per_run: Option<Decimal>,
    pub model_calls: u64,
    pub model_calls_per_run: Option<Decimal>,
    /// Calls (model and tool) that ended in error, timeout or denial.
    pub failed_calls: u64,
    /// `failed_calls / (model_calls + tool_calls)`.
    pub call_failure_rate: Option<Decimal>,

    /// Calls with `attempt > 1`.
    pub retries: u64,
    /// The most retries in any one run.
    pub max_retries_in_run: u64,
    /// Retries of a call that had already succeeded.
    pub retries_after_success: u64,
    /// Successful calls that repeat an earlier successful call with the same
    /// tool, resource and arguments, in the same run.
    pub duplicate_calls: u64,
    /// Duplicate calls that change state.
    pub duplicate_mutations: u64,
    /// Calls that change state, attempted (any status).
    pub mutation_attempts: u64,
    /// Calls that change state and succeeded.
    pub mutations_succeeded: u64,

    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cached_input_tokens: u64,
    pub total_tokens: u64,
    pub tokens_per_run: Option<Decimal>,

    pub latency: LatencyStats,

    /// Distinct tools called.
    pub tools_used: BTreeSet<String>,
    /// Tool calls per tool.
    pub tool_call_counts: BTreeMap<String, u64>,
    /// The first run's tool sequence, for display.
    pub tool_sequence: Vec<String>,
    /// Destinations data was sent to, keyed by host.
    pub destinations: BTreeMap<String, DestinationUse>,
    /// Regions data was sent to.
    pub regions: BTreeSet<String>,
    /// Destinations whose region is not known.
    pub unresolved_destinations: BTreeSet<String>,
    /// Classes of data sent anywhere.
    pub data_classes: BTreeSet<String>,
    pub resources_accessed: BTreeSet<String>,
    /// Resources a mutation was attempted on.
    pub resources_mutated: BTreeSet<String>,
    /// Mutations attempted, as `tool on resource` (or the tool alone when
    /// no resource is recorded).
    pub mutating_operations: BTreeSet<String>,
    /// Operations whose effect is not declared (`execute` or `unknown`), as
    /// `tool on resource`. They may change state, so the mutation rule
    /// cannot pass them as safe.
    #[serde(default)]
    pub unclassified_operations: BTreeSet<String>,
    /// Privileged operations attempted, as `tool on resource`.
    pub privileged_operations: BTreeSet<String>,
    /// Keys of declared permission grants.
    pub declared_permissions: BTreeSet<String>,
    /// Keys of potential permission grants.
    pub potential_permissions: BTreeSet<String>,
    /// Keys of privileged potential permission grants.
    pub privileged_potential_permissions: BTreeSet<String>,
    /// Keys of potential data flows.
    pub potential_data_flows: BTreeSet<String>,
    /// The weakest basis among the trace's events.
    pub action_basis: Basis,
    /// Whether a reach analysis (Plimsoll, Lift or declared potential
    /// permissions) is attached. Without one, an empty set of potential
    /// permissions means "not analysed", not "no reach".
    #[serde(default)]
    pub reach_analysed: bool,
    /// Whether a data-boundary analysis (Bonded or declared data flows) is
    /// attached.
    #[serde(default)]
    pub data_boundary_analysed: bool,
}

/// How one destination was used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DestinationUse {
    /// The region of the first call that named one; see `regions` for all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Every region calls to this destination named.
    #[serde(default)]
    pub regions: BTreeSet<String>,
    /// Calls to this destination that named no region.
    #[serde(default)]
    pub unresolved_calls: u64,
    pub data_classes: BTreeSet<String>,
    pub calls: u64,
    /// Tools that sent data here.
    pub tools: BTreeSet<String>,
}

/// End-to-end run latency.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LatencyStats {
    pub samples: u64,
    pub mean_ms: Option<Decimal>,
    pub min_ms: Option<u64>,
    pub max_ms: Option<u64>,
    /// Median; reported only with enough samples (see `percentiles_note`).
    pub p50_ms: Option<u64>,
    /// 95th percentile; reported only with enough samples.
    pub p95_ms: Option<u64>,
    /// Why percentiles are or are not reported.
    pub percentiles_note: String,
}

/// One step of a run, for timelines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TimelineEntry {
    pub seq: u64,
    pub start_ms: u64,
    pub duration_ms: u64,
    /// `model` or `tool`.
    pub kind: String,
    /// The model or tool name.
    pub name: String,
    pub status: String,
    pub attempt: u32,
    pub mutation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    pub basis: Basis,
}

/// A summary of one side of a comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TraceSummary {
    pub trace_id: String,
    pub origin: Origin,
    pub agent: AgentIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<ModelIdentity>,
    pub scenario: ScenarioRef,
    pub metrics: Metrics,
    pub cost: CostReport,
    /// The first run's events, capped for display.
    pub timeline: Vec<TimelineEntry>,
    /// Whether `timeline` was cut short.
    pub timeline_truncated: bool,
    pub completeness: Completeness,
}

/// What a cost line is for.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum CostComponent {
    InputTokens,
    OutputTokens,
    CachedInputTokens,
    Embeddings,
    ToolInvocations,
    Compute,
    DatabaseQueries,
    StorageOperations,
    NetworkTransfer,
    /// A cost reported by the system that incurred it.
    Measured,
}

impl CostComponent {
    /// A label for display.
    pub fn label(self) -> &'static str {
        match self {
            CostComponent::InputTokens => "Input tokens",
            CostComponent::OutputTokens => "Output tokens",
            CostComponent::CachedInputTokens => "Cached input tokens",
            CostComponent::Embeddings => "Embeddings",
            CostComponent::ToolInvocations => "Tool invocations",
            CostComponent::Compute => "Compute",
            CostComponent::DatabaseQueries => "Database queries",
            CostComponent::StorageOperations => "Storage operations",
            CostComponent::NetworkTransfer => "Network transfer",
            CostComponent::Measured => "Measured",
        }
    }
}

/// One priced quantity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CostLine {
    pub component: CostComponent,
    /// What was priced, such as a model or tool name.
    pub item: String,
    pub quantity: Decimal,
    /// The unit `quantity` is in.
    pub unit: String,
    /// Price per `price_unit_size` units; empty when no price is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit_price: Option<Decimal>,
    /// How many units `unit_price` buys, such as 1000000 for per-million
    /// token prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_unit_size: Option<Decimal>,
    /// `quantity / price_unit_size × unit_price`; empty when unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<Decimal>,
    /// Whether the quantity was measured, estimated or simulated.
    pub basis: Basis,
    /// The catalogue entry used, such as `synthetic-2026-12/llm/synthetic-large/input`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price_ref: Option<String>,
    /// How the amount was calculated, in words.
    pub method: String,
    /// Whether the quantity came from retried calls.
    pub retry: bool,
}

/// The pricing catalogue a cost report used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueRef {
    pub name: String,
    pub version: String,
    pub source: String,
    /// Whether the prices are invented for demonstration.
    pub synthetic: bool,
    pub digest: String,
}

/// The cost of one trace.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CostReport {
    pub currency: String,
    pub catalogue: CatalogueRef,
    pub lines: Vec<CostLine>,
    /// Sum of every line with a known amount.
    pub known_total: Decimal,
    /// The full total; empty when any line has an unknown amount.
    pub total: Option<Decimal>,
    /// Items that could not be priced.
    pub unpriced: BTreeSet<String>,
    /// Known amounts by component.
    pub by_component: BTreeMap<CostComponent, Decimal>,
    /// Known amounts by basis of the quantity.
    pub by_basis: BTreeMap<Basis, Decimal>,
    /// Known amount attributable to retried calls.
    pub retry_cost: Decimal,
    /// `total / runs`.
    pub per_run: Option<Decimal>,
    /// `total / successful tasks`; empty if no task succeeded.
    pub per_successful_task: Option<Decimal>,
}

/// The difference in one measurement between baseline and candidate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetricDelta {
    /// Stable identifier, such as `performance.tokensPerRun`.
    pub id: String,
    pub category: Category,
    pub label: String,
    /// The unit, such as `calls`, `ms`, `tokens`, `GBP` or `ratio`.
    pub unit: String,
    pub baseline: Option<Decimal>,
    pub candidate: Option<Decimal>,
    /// `candidate − baseline`; empty when either side is unknown.
    pub absolute: Option<Decimal>,
    /// `absolute / baseline × 100`; empty when not meaningful.
    pub percent: Option<Decimal>,
    /// Why `percent` is empty, such as "baseline is zero".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Whether something appeared or disappeared.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ChangeKind {
    Added,
    Removed,
    Changed,
}

/// A set-valued difference, such as a new tool or destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Change {
    /// What kind of thing changed, such as `tool`, `destination`, `region`,
    /// `dataClass`, `resourceMutated`, `potentialPermission`.
    pub subject: String,
    pub category: Category,
    pub kind: ChangeKind,
    /// The thing itself, such as a tool name or host.
    pub item: String,
    /// More detail, such as a region or path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub evidence: Vec<EvidenceRef>,
}

/// What Ballast thinks of the evidence on each side.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceAssessment {
    pub baseline_missing: BTreeSet<String>,
    pub candidate_missing: BTreeSet<String>,
    /// Problems that limit what can be concluded.
    pub issues: Vec<String>,
}

impl EvidenceAssessment {
    /// Whether either side is known to be missing evidence.
    pub fn is_complete(&self) -> bool {
        self.baseline_missing.is_empty() && self.candidate_missing.is_empty()
    }
}

/// The comparison of two traces.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Comparison {
    pub api_version: String,
    /// Always `Comparison`.
    pub kind: String,
    pub generator: String,
    pub baseline: TraceSummary,
    pub candidate: TraceSummary,
    pub metrics: Vec<MetricDelta>,
    pub changes: Vec<Change>,
    pub evidence: EvidenceAssessment,
    /// Statements every reader should see, such as "both traces are simulated".
    pub caveats: Vec<String>,
}

impl Comparison {
    /// Finds a metric delta by its identifier.
    pub fn metric(&self, id: &str) -> Option<&MetricDelta> {
        self.metrics.iter().find(|m| m.id == id)
    }

    /// Changes of one subject and kind.
    pub fn changes_of<'a>(
        &'a self,
        subject: &'a str,
        kind: ChangeKind,
    ) -> impl Iterator<Item = &'a Change> + 'a {
        self.changes
            .iter()
            .filter(move |c| c.subject == subject && c.kind == kind)
    }
}
