//! Imports OpenTelemetry GenAI spans exported as OTLP/JSON.
//!
//! The input is the JSON encoding of an `ExportTraceServiceRequest`
//! (`resourceSpans[].scopeSpans[].spans[]`), as written by the OpenTelemetry
//! Collector's file exporter or an OTLP/HTTP JSON endpoint. A file holding
//! one request per line is also accepted. Identifiers are hex strings and
//! timestamps and 64-bit integers are decimal strings or numbers, as OTLP/JSON
//! allows.
//!
//! The attribute names follow the OpenTelemetry GenAI semantic conventions
//! (status: Development; `open-telemetry/semantic-conventions-genai` v0.1.0).
//!
//! # Mapping
//!
//! One [`Run`] is built per distinct `traceId`,
//! ordered by the earliest span start, then by `traceId`.
//!
//! | `gen_ai.operation.name` | Becomes |
//! |-------------------------|---------|
//! | `chat`, `text_completion`, `generate_content`, `embeddings` | a `ModelCall` |
//! | `execute_tool` | a `ToolCall` |
//! | `invoke_agent` | the run's outcome and the agent identity; not an event |
//! | anything else, or absent | ignored, and counted in a completeness note |
//!
//! Events are ordered by start time, then `spanId`, and numbered from 0.
//! `startMs` is relative to the run's earliest span of any kind. Every event
//! has [`Basis::Observed`] and the trace has [`Origin::Imported`].
//!
//! | Attribute | Becomes |
//! |-----------|---------|
//! | `gen_ai.provider.name` (else deprecated `gen_ai.system`) | `ModelCall.provider` |
//! | `gen_ai.response.model` (else `gen_ai.request.model`) | `ModelCall.model` |
//! | `gen_ai.usage.input_tokens` | `inputTokens`, less cached tokens (see below) |
//! | `gen_ai.usage.output_tokens` | `outputTokens` |
//! | `gen_ai.usage.cache_read.input_tokens` | `cachedInputTokens` |
//! | `gen_ai.tool.name` (else the span name after `execute_tool `) | `ToolCall.tool` |
//! | `gen_ai.tool.call.id` (else the span id) | `ToolCall.callId` |
//! | `server.address` | `Destination.host` (`server.port` is not kept) |
//! | `gen_ai.agent.name`, `gen_ai.agent.version` | agent identity, unless overridden by the options |
//! | span `status.code` 2 or `STATUS_CODE_ERROR` | `CallStatus::Error` |
//!
//! The conventions define `gen_ai.usage.input_tokens` as including cached
//! tokens: cache reads (`gen_ai.usage.cache_read.input_tokens`) and cache
//! writes (`gen_ai.usage.cache_write.input_tokens`) "SHOULD be included" in
//! it, and for Anthropic, whose API reports them separately, instrumentations
//! "MUST" add them (semantic-conventions-genai, `model/gen-ai/registry.yaml`
//! and `docs/anthropic/README.md`). Ballast's `inputTokens` excludes cache
//! reads, so the importer records `input_tokens - cache_read.input_tokens`.
//!
//! Two consequences are recorded rather than hidden:
//!
//! * Cache-write tokens stay in `inputTokens` and are priced at the normal
//!   input rate. Providers that charge a premium for cache writes are
//!   therefore under-estimated; the trace notes when cache writes occurred
//!   (also read from the pre-v0.1.0 name `gen_ai.usage.cache_creation.input_tokens`).
//! * If cache reads exceed `input_tokens`, the instrumentation evidently
//!   reported input tokens without the cache, against the conventions. The
//!   importer cannot tell the true figure, so it records `modelCall.usage` as
//!   missing, which makes the cost unknown.
//!
//! `gen_ai.conversation.id` is not used.
//!
//! # Ballast extension attributes
//!
//! GenAI spans say nothing about what a tool does or where it sends data.
//! These **Ballast-specific, optional** attributes fill that in. They are not
//! part of the OpenTelemetry conventions.
//!
//! | Attribute | On | Meaning |
//! |-----------|----|---------|
//! | `ballast.tool.operation` | `execute_tool` | `read`, `write`, `delete` or `execute` |
//! | `ballast.tool.privileged` | `execute_tool` | boolean |
//! | `ballast.resource` | `execute_tool` | the resource acted on |
//! | `ballast.destination.region` | any call with `server.address` | ISO 3166-1 alpha-2 country code |
//! | `ballast.data.classes` | any call with `server.address` | array, or comma-separated string |
//! | `ballast.task.completed` | `invoke_agent` | boolean |
//!
//! # Outcome
//!
//! A run is `Failed` when an `invoke_agent` span has an error status,
//! `Partial` when only a model or tool call failed, and `Completed`
//! otherwise. `taskCompleted` comes from `ballast.task.completed`; without it
//! it is `false` and `outcome.taskCompleted` is listed as missing.
//!
//! # Completeness
//!
//! Anything the spans do not state is recorded as unknown, never guessed,
//! and named in `completeness.missing`: `toolCall.operation`,
//! `toolCall.privileged`, `toolCall.resource`, `toolCall.destination`,
//! `modelCall.destination`, `destination.region`, `modelCall.usage`,
//! `modelCall.provider`, `modelCall.model` and `outcome.taskCompleted`.
//! GenAI spans cannot identify retries, so every call has `attempt` 1.

use std::collections::{BTreeMap, BTreeSet};

use ballast_core::evidence::{Basis, Provenance};
use ballast_core::hash::sha256_json;
use ballast_core::trace::TRACE_KIND;
use ballast_core::trace::{
    AgentIdentity, CallStatus, Completeness, Destination, Event, ModelCall, ModelIdentity,
    OperationKind, Origin, Outcome, Permissions, RedactionSummary, Run, RunStatus, ScenarioRef,
    TokenUsage, ToolCall, ToolDefinition, Trace, TraceMetadata,
};
use ballast_core::{API_VERSION, Error, Result, generator};
use serde::Deserialize;
use serde_json::Value;

use crate::common::nullable;

/// The producer name recorded in provenance.
pub const SOURCE: &str = "OpenTelemetry GenAI spans (OTLP/JSON)";

/// The default for [`OtelOptions::max_spans`].
pub const DEFAULT_MAX_SPANS: usize = 100_000;

const CONTEXT: &str = "OTLP/JSON trace export";
const HINT: &str = "pass an ExportTraceServiceRequest in OTLP/JSON encoding (resourceSpans[].scopeSpans[].spans[])";

const MODEL_OPERATIONS: [&str; 4] = ["chat", "text_completion", "generate_content", "embeddings"];

/// How to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtelOptions {
    /// Overrides `gen_ai.agent.name`.
    pub agent_name: Option<String>,
    /// Overrides `gen_ai.agent.version`.
    pub agent_version: Option<String>,
    /// The scenario id the runs are recorded under.
    pub scenario: String,
    /// Host name to ISO country code, for destinations whose spans carry no
    /// `ballast.destination.region`. Hosts are matched case-insensitively.
    pub region_map: BTreeMap<String, String>,
    /// A reference to the input, such as a file name, for provenance.
    pub reference: String,
    /// The most spans to accept.
    pub max_spans: usize,
}

impl Default for OtelOptions {
    fn default() -> Self {
        Self {
            agent_name: None,
            agent_version: None,
            scenario: String::new(),
            region_map: BTreeMap::new(),
            reference: String::new(),
            max_spans: DEFAULT_MAX_SPANS,
        }
    }
}

// ---- OTLP/JSON, as far as it is needed ----

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    #[serde(deserialize_with = "nullable")]
    resource_spans: Vec<ResourceSpans>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResourceSpans {
    #[serde(default, deserialize_with = "nullable")]
    scope_spans: Vec<ScopeSpans>,
}

#[derive(Debug, Deserialize)]
struct ScopeSpans {
    #[serde(default, deserialize_with = "nullable")]
    spans: Vec<RawSpan>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawSpan {
    trace_id: String,
    span_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    start_time_unix_nano: Value,
    #[serde(default)]
    end_time_unix_nano: Value,
    #[serde(default, deserialize_with = "nullable")]
    attributes: Vec<KeyValue>,
    #[serde(default)]
    status: Option<RawStatus>,
}

#[derive(Debug, Deserialize)]
struct RawStatus {
    #[serde(default)]
    code: Value,
    #[serde(default)]
    message: String,
}

#[derive(Debug, Deserialize)]
struct KeyValue {
    key: String,
    #[serde(default)]
    value: Option<AnyValue>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AnyValue {
    string_value: Option<String>,
    int_value: Option<Value>,
    double_value: Option<f64>,
    bool_value: Option<bool>,
    array_value: Option<ArrayValue>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct ArrayValue {
    #[serde(default, deserialize_with = "nullable")]
    values: Vec<AnyValue>,
}

impl AnyValue {
    fn string(&self) -> Option<String> {
        self.string_value.clone()
    }

    fn u64(&self) -> Option<u64> {
        if let Some(v) = &self.int_value {
            return value_u64(v);
        }
        if let Some(d) = self.double_value {
            return float_u64(d);
        }
        self.string_value
            .as_deref()
            .and_then(|s| s.trim().parse().ok())
    }

    fn bool(&self) -> Option<bool> {
        self.bool_value
            .or_else(|| match self.string_value.as_deref()?.trim() {
                "true" => Some(true),
                "false" => Some(false),
                _ => None,
            })
    }

    /// Strings of an array, or of a comma-separated string.
    fn list(&self) -> Vec<String> {
        let raw: Vec<String> = match &self.array_value {
            Some(a) => a.values.iter().filter_map(AnyValue::string).collect(),
            None => self
                .string_value
                .as_deref()
                .map(|s| s.split(',').map(str::to_string).collect())
                .unwrap_or_default(),
        };
        raw.into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

fn float_u64(d: f64) -> Option<u64> {
    (d.is_finite() && d >= 0.0 && d.fract() == 0.0 && d < 1.8e19).then_some(d as u64)
}

fn value_u64(v: &Value) -> Option<u64> {
    match v {
        Value::String(s) => s.trim().parse().ok(),
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().and_then(float_u64)),
        _ => None,
    }
}

// ---- Spans ----

#[derive(Debug)]
struct Span {
    trace_id: String,
    span_id: String,
    name: String,
    start_ns: u64,
    end_ns: u64,
    attrs: BTreeMap<String, AnyValue>,
    error: bool,
    message: String,
}

impl Span {
    fn str(&self, key: &str) -> Option<String> {
        self.attrs
            .get(key)
            .and_then(AnyValue::string)
            .filter(|s| !s.trim().is_empty())
    }

    fn u64(&self, key: &str) -> Option<u64> {
        self.attrs.get(key).and_then(AnyValue::u64)
    }

    fn bool(&self, key: &str) -> Option<bool> {
        self.attrs.get(key).and_then(AnyValue::bool)
    }

    fn op(&self) -> Option<String> {
        self.str("gen_ai.operation.name")
    }

    fn ctx(&self) -> String {
        format!(
            "{CONTEXT}: span {} in trace {}",
            self.span_id, self.trace_id
        )
    }
}

fn status_is_error(code: &Value, ctx: &str) -> Result<bool> {
    let bad = || {
        Error::invalid(
            ctx,
            format!("status.code {code} is not 0, 1, 2 or a STATUS_CODE_* name"),
            "OTLP status codes are STATUS_CODE_UNSET (0), STATUS_CODE_OK (1) and STATUS_CODE_ERROR (2)",
        )
    };
    match code {
        Value::Null => Ok(false),
        Value::Number(n) => match n.as_u64() {
            Some(0 | 1) => Ok(false),
            Some(2) => Ok(true),
            _ => Err(bad()),
        },
        Value::String(s) => match s.as_str() {
            "STATUS_CODE_UNSET" | "STATUS_CODE_OK" | "0" | "1" => Ok(false),
            "STATUS_CODE_ERROR" | "2" => Ok(true),
            _ => Err(bad()),
        },
        _ => Err(bad()),
    }
}

fn read_requests(json: &str) -> Result<Vec<Request>> {
    let parse_err = |e: serde_json::Error| Error::Parse {
        context: CONTEXT.into(),
        message: e.to_string(),
        hint: Some(HINT.into()),
    };
    match serde_json::from_str::<Request>(json) {
        Ok(r) => Ok(vec![r]),
        Err(first) => {
            // The Collector's file exporter writes one request per line.
            let lines: Vec<&str> = json.lines().filter(|l| !l.trim().is_empty()).collect();
            if lines.len() > 1
                && let Ok(all) = lines
                    .iter()
                    .map(|l| serde_json::from_str::<Request>(l))
                    .collect()
            {
                return Ok(all);
            }
            Err(parse_err(first))
        }
    }
}

fn collect_spans(requests: Vec<Request>, max_spans: usize) -> Result<(Vec<Span>, usize)> {
    let mut spans = Vec::new();
    let mut seen = BTreeSet::new();
    let mut duplicates = 0;
    let mut count = 0usize;
    for raw in requests
        .into_iter()
        .flat_map(|r| r.resource_spans)
        .flat_map(|r| r.scope_spans)
        .flat_map(|s| s.spans)
    {
        count += 1;
        if count > max_spans {
            return Err(Error::LimitExceeded {
                what: CONTEXT.into(),
                limit: format!("{max_spans} spans"),
                hint: "export fewer traces, or raise the limit with --max-spans".into(),
            });
        }
        let ctx = format!(
            "{CONTEXT}: span {:?} in trace {:?}",
            raw.span_id, raw.trace_id
        );
        if raw.trace_id.is_empty() || raw.span_id.is_empty() {
            return Err(Error::invalid(
                &ctx,
                "traceId and spanId are required",
                HINT,
            ));
        }
        let start_ns = value_u64(&raw.start_time_unix_nano).ok_or_else(|| {
            Error::invalid(
                &ctx,
                "startTimeUnixNano is missing or not an unsigned integer",
                HINT,
            )
        })?;
        let end_ns = match &raw.end_time_unix_nano {
            Value::Null => start_ns,
            v => value_u64(v).ok_or_else(|| {
                Error::invalid(&ctx, "endTimeUnixNano is not an unsigned integer", HINT)
            })?,
        };
        // OTLP uses 0 for "not set".
        let end_ns = if end_ns == 0 { start_ns } else { end_ns };
        let (error, message) = match &raw.status {
            Some(s) => (status_is_error(&s.code, &ctx)?, s.message.clone()),
            None => (false, String::new()),
        };
        if !seen.insert((raw.trace_id.clone(), raw.span_id.clone())) {
            duplicates += 1;
            continue;
        }
        let mut attrs = BTreeMap::new();
        for kv in raw.attributes {
            if let Some(v) = kv.value {
                attrs.entry(kv.key).or_insert(v);
            }
        }
        spans.push(Span {
            trace_id: raw.trace_id,
            span_id: raw.span_id,
            name: raw.name,
            start_ns,
            end_ns,
            attrs,
            error,
            message,
        });
    }
    Ok((spans, duplicates))
}

// ---- Import ----

/// What the spans did not state, gathered while importing.
#[derive(Default)]
struct Gaps {
    missing: BTreeSet<String>,
    notes: Vec<String>,
}

fn region_code(raw: &str) -> Option<String> {
    let r = raw.trim();
    (r.len() == 2 && r.bytes().all(|b| b.is_ascii_alphabetic())).then(|| r.to_ascii_uppercase())
}

fn destination(
    span: &Span,
    regions: &BTreeMap<String, String>,
    call: &str,
    gaps: &mut Gaps,
) -> Result<Option<Destination>> {
    let Some(host) = span.str("server.address") else {
        gaps.missing.insert(format!("{call}.destination"));
        return Ok(None);
    };
    let region = match span.str("ballast.destination.region") {
        Some(r) => Some(region_code(&r).ok_or_else(|| {
            Error::invalid(
                span.ctx(),
                format!(
                    "ballast.destination.region {r:?} is not an ISO 3166-1 alpha-2 country code"
                ),
                "use a two-letter code such as GB",
            )
        })?),
        None => regions.get(&host.trim().to_lowercase()).cloned(),
    };
    if region.is_none() {
        gaps.missing.insert("destination.region".into());
    }
    let data_classes = span
        .attrs
        .get("ballast.data.classes")
        .map(|v| v.list().into_iter().collect())
        .unwrap_or_default();
    Ok(Some(Destination {
        host: host.trim().to_string(),
        region,
        data_classes,
    }))
}

fn operation(span: &Span) -> Result<Option<OperationKind>> {
    let Some(raw) = span.str("ballast.tool.operation") else {
        return Ok(None);
    };
    match raw.trim().to_lowercase().as_str() {
        "read" => Ok(Some(OperationKind::Read)),
        "write" => Ok(Some(OperationKind::Write)),
        "delete" => Ok(Some(OperationKind::Delete)),
        "execute" => Ok(Some(OperationKind::Execute)),
        _ => Err(Error::invalid(
            span.ctx(),
            format!("ballast.tool.operation {raw:?} is not read, write, delete or execute"),
            "use one of read, write, delete or execute",
        )),
    }
}

fn call_status(span: &Span) -> CallStatus {
    if span.error {
        CallStatus::Error
    } else {
        CallStatus::Success
    }
}

fn ms(ns: u64) -> u64 {
    ns / 1_000_000
}

/// Tools seen, for `Trace::tools`.
#[derive(Default)]
struct ToolSummary {
    operations: BTreeSet<OperationKind>,
    privileged: bool,
}

struct Built {
    run: Run,
    models: Vec<(String, String)>,
}

fn build_run(
    index: u32,
    spans: &[&Span],
    options: &OtelOptions,
    tools: &mut BTreeMap<String, ToolSummary>,
    gaps: &mut Gaps,
) -> Result<Built> {
    let origin = spans.iter().map(|s| s.start_ns).min().unwrap_or(0);
    let mut events = Vec::new();
    let mut models = Vec::new();
    let mut agent_spans = Vec::new();

    for span in spans {
        let seq = events.len() as u64;
        let start_ms = ms(span.start_ns - origin);
        let duration_ms = ms(span.end_ns.saturating_sub(span.start_ns));
        match span.op().as_deref() {
            Some(op) if MODEL_OPERATIONS.contains(&op) => {
                let provider = span
                    .str("gen_ai.provider.name")
                    .or_else(|| span.str("gen_ai.system"));
                let model = span
                    .str("gen_ai.response.model")
                    .or_else(|| span.str("gen_ai.request.model"));
                if provider.is_none() {
                    gaps.missing.insert("modelCall.provider".into());
                }
                if model.is_none() {
                    gaps.missing.insert("modelCall.model".into());
                }
                let (input, output) = (
                    span.u64("gen_ai.usage.input_tokens"),
                    span.u64("gen_ai.usage.output_tokens"),
                );
                if input.is_none() || output.is_none() {
                    gaps.missing.insert("modelCall.usage".into());
                }
                let cached = span
                    .u64("gen_ai.usage.cache_read.input_tokens")
                    .unwrap_or(0);
                let cache_write = span
                    .u64("gen_ai.usage.cache_write.input_tokens")
                    .or_else(|| span.u64("gen_ai.usage.cache_creation.input_tokens"))
                    .unwrap_or(0);
                if cache_write > 0 {
                    note_once(
                        &mut gaps.notes,
                        "Some model calls wrote to a provider cache. Cache-write tokens are included in input tokens and priced at the normal input rate, so a provider that charges a premium for cache writes is under-estimated.",
                    );
                }
                if input.is_some_and(|i| cached > i) {
                    gaps.missing.insert("modelCall.usage".into());
                    note_once(
                        &mut gaps.notes,
                        "Some model calls report more cache-read tokens than input tokens, so their input tokens evidently exclude the cache, against the conventions; their token usage is treated as unknown.",
                    );
                }
                let provider = provider.unwrap_or_else(|| "unknown".into());
                let model = model.unwrap_or_else(|| "unknown".into());
                models.push((provider.clone(), model.clone()));
                events.push(Event::ModelCall(ModelCall {
                    seq,
                    start_ms,
                    duration_ms,
                    provider,
                    model,
                    usage: TokenUsage {
                        input_tokens: input.unwrap_or(0).saturating_sub(cached),
                        output_tokens: output.unwrap_or(0),
                        cached_input_tokens: cached,
                    },
                    status: call_status(span),
                    attempt: 1,
                    retry_of: None,
                    request_hash: None,
                    destination: destination(span, &options.region_map, "modelCall", gaps)?,
                    basis: Basis::Observed,
                }));
            }
            Some("execute_tool") => {
                let tool = span
                    .str("gen_ai.tool.name")
                    .or_else(|| {
                        span.name
                            .strip_prefix("execute_tool")
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                    })
                    .ok_or_else(|| {
                        Error::invalid(
                            span.ctx(),
                            "an execute_tool span has no gen_ai.tool.name",
                            "set gen_ai.tool.name, or name the span `execute_tool <tool>`",
                        )
                    })?;
                let kind = operation(span)?;
                if kind.is_none() {
                    gaps.missing.insert("toolCall.operation".into());
                }
                let privileged = span.bool("ballast.tool.privileged");
                if privileged.is_none() {
                    gaps.missing.insert("toolCall.privileged".into());
                }
                let resource = span.str("ballast.resource");
                if resource.is_none() {
                    gaps.missing.insert("toolCall.resource".into());
                }
                let summary = tools.entry(tool.clone()).or_default();
                summary.operations.extend(kind);
                summary.privileged |= privileged.unwrap_or(false);
                events.push(Event::ToolCall(ToolCall {
                    seq,
                    start_ms,
                    duration_ms,
                    call_id: span
                        .str("gen_ai.tool.call.id")
                        .unwrap_or_else(|| span.span_id.clone()),
                    tool,
                    server: None,
                    operation: kind.unwrap_or(OperationKind::Unknown),
                    privileged: privileged.unwrap_or(false),
                    resource,
                    destination: destination(span, &options.region_map, "toolCall", gaps)?,
                    status: call_status(span),
                    attempt: 1,
                    retry_of: None,
                    arguments_hash: None,
                    arguments: None,
                    response_hash: None,
                    response_bytes: None,
                    effects: vec![],
                    basis: Basis::Observed,
                }));
            }
            Some("invoke_agent") => agent_spans.push(*span),
            _ => {}
        }
    }

    let run_start = events.iter().map(Event::start_ms).min().unwrap_or(0);
    let run_end = events
        .iter()
        .map(|e| e.start_ms() + e.duration_ms())
        .max()
        .unwrap_or(0);

    let failed = agent_spans.iter().find(|s| s.error);
    let any_call_error = events.iter().any(|e| match e {
        Event::ModelCall(m) => m.status != CallStatus::Success,
        Event::ToolCall(t) => t.status != CallStatus::Success,
    });
    let completed_flags: Vec<bool> = agent_spans
        .iter()
        .filter_map(|s| s.bool("ballast.task.completed"))
        .collect();
    let task_completed = !completed_flags.is_empty() && completed_flags.iter().all(|c| *c);
    if completed_flags.is_empty() {
        gaps.missing.insert("outcome.taskCompleted".into());
    }
    let (status, reason) = match failed {
        Some(s) => (
            RunStatus::Failed,
            Some(if s.message.is_empty() {
                "the invoke_agent span reported an error".to_string()
            } else {
                format!("the invoke_agent span reported an error: {}", s.message)
            }),
        ),
        None if any_call_error => (
            RunStatus::Partial,
            Some("a model or tool call reported an error".to_string()),
        ),
        None => (RunStatus::Completed, None),
    };

    Ok(Built {
        run: Run {
            index,
            seed: None,
            duration_ms: run_end.saturating_sub(run_start),
            outcome: Outcome {
                status,
                task_completed,
                reason,
                answer_hash: None,
            },
            events,
            measured_costs: vec![],
        },
        models,
    })
}

/// Imports OTLP/JSON GenAI spans as a trace with one run per `traceId`.
///
/// # Errors
///
/// Fails when the JSON is not an OTLP trace export, a required field is
/// missing, there are more than [`OtelOptions::max_spans`] spans, no span
/// carries `gen_ai.operation.name`, an extension attribute has an invalid
/// value, or the agent's name or version is neither in the options nor in the
/// spans.
pub fn import(json: &str, options: &OtelOptions) -> Result<Trace> {
    if options.scenario.trim().is_empty() {
        return Err(Error::invalid(
            CONTEXT,
            "the scenario id is empty",
            "pass a scenario id",
        ));
    }
    if options.max_spans == 0 {
        return Err(Error::invalid(
            CONTEXT,
            "max_spans is 0",
            "allow at least one span",
        ));
    }
    let mut regions = BTreeMap::new();
    for (host, code) in &options.region_map {
        let code = region_code(code).ok_or_else(|| {
            Error::invalid(
                CONTEXT,
                format!("region map entry {host:?} has {code:?}, which is not an ISO 3166-1 alpha-2 country code"),
                "use a two-letter code such as GB",
            )
        })?;
        regions.insert(host.trim().to_lowercase(), code);
    }
    let options = &OtelOptions {
        region_map: regions,
        ..options.clone()
    };

    let requests = read_requests(json)?;
    let (spans, duplicates) = collect_spans(requests, options.max_spans)?;
    if !spans.iter().any(|s| s.op().is_some()) {
        return Err(Error::invalid(
            CONTEXT,
            "no span has gen_ai.operation.name, so there are no GenAI spans to import",
            "instrument the agent with OpenTelemetry GenAI semantic conventions",
        ));
    }

    // Group by trace, spans in order.
    let mut by_trace: BTreeMap<&str, Vec<&Span>> = BTreeMap::new();
    for s in &spans {
        by_trace.entry(s.trace_id.as_str()).or_default().push(s);
    }
    for group in by_trace.values_mut() {
        group.sort_by(|a, b| (a.start_ns, &a.span_id).cmp(&(b.start_ns, &b.span_id)));
    }
    let mut groups: Vec<(&str, Vec<&Span>)> = by_trace.into_iter().collect();
    groups.sort_by_key(|(id, g)| (g.first().map_or(0, |s| s.start_ns), *id));

    let mut gaps = Gaps::default();
    let mut tools: BTreeMap<String, ToolSummary> = BTreeMap::new();
    let mut runs = Vec::new();
    let mut model_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (i, (_, group)) in groups.iter().enumerate() {
        let built = build_run(i as u32, group, options, &mut tools, &mut gaps)?;
        for m in built.models {
            *model_counts.entry(m).or_default() += 1;
        }
        runs.push(built.run);
    }

    // Agent identity: the options, else the earliest agent span that has it.
    let mut ordered: Vec<&Span> = spans.iter().collect();
    ordered.sort_by(|a, b| {
        let agent_first =
            |s: &Span| !matches!(s.op().as_deref(), Some("invoke_agent" | "create_agent"));
        (agent_first(a), a.start_ns, &a.span_id).cmp(&(agent_first(b), b.start_ns, &b.span_id))
    });
    let find = |key: &str| -> (Option<String>, BTreeSet<String>) {
        let all: BTreeSet<String> = ordered.iter().filter_map(|s| s.str(key)).collect();
        (ordered.iter().find_map(|s| s.str(key)), all)
    };
    let (name, version) = {
        let (name, names) = match &options.agent_name {
            Some(n) => (Some(n.clone()), BTreeSet::new()),
            None => find("gen_ai.agent.name"),
        };
        let (version, versions) = match &options.agent_version {
            Some(v) => (Some(v.clone()), BTreeSet::new()),
            None => find("gen_ai.agent.version"),
        };
        for (what, all, chosen) in [("name", &names, &name), ("version", &versions, &version)] {
            if all.len() > 1 {
                gaps.notes.push(format!(
                    "The spans carry several agent {what}s ({}); the earliest agent span's was used: {}.",
                    all.iter().cloned().collect::<Vec<_>>().join(", "),
                    chosen.as_deref().unwrap_or("none")
                ));
            }
        }
        let need = |v: Option<String>, what: &str, flag: &str| {
            v.filter(|s| !s.trim().is_empty()).ok_or_else(|| {
                Error::invalid(
                    CONTEXT,
                    format!("the spans carry no gen_ai.agent.{what}"),
                    format!("pass {flag}, or set gen_ai.agent.{what} on the agent spans"),
                )
            })
        };
        (
            need(name, "name", "--agent-name")?,
            need(version, "version", "--agent-version")?,
        )
    };

    // Notes.
    if duplicates > 0 {
        gaps.notes.push(format!(
            "{duplicates} duplicate span(s) (same traceId and spanId) were ignored."
        ));
    }
    let mut ignored: BTreeMap<String, usize> = BTreeMap::new();
    for s in &spans {
        match s.op().as_deref() {
            Some(op)
                if MODEL_OPERATIONS.contains(&op)
                    || op == "execute_tool"
                    || op == "invoke_agent" => {}
            Some(op) => *ignored.entry(op.to_string()).or_default() += 1,
            None => {
                *ignored
                    .entry("(no gen_ai.operation.name)".into())
                    .or_default() += 1
            }
        }
    }
    if !ignored.is_empty() {
        let list: Vec<String> = ignored.iter().map(|(k, n)| format!("{k} x{n}")).collect();
        gaps.notes.push(format!(
            "Spans that are not model calls, tool calls or agent invocations were ignored: {}.",
            list.join(", ")
        ));
    }
    gaps.notes.push(
        "OpenTelemetry GenAI spans do not identify retries, so every call is recorded as attempt 1.".into(),
    );
    // Recorded as a gap, so retry rules cannot pass on evidence that was never observed.
    gaps.missing.insert("call.attempt".into());

    // Tool definitions.
    let mut tool_defs = Vec::new();
    for (name, t) in tools {
        let operation = match t.operations.len() {
            0 => OperationKind::Unknown,
            1 => t.operations.iter().copied().next().unwrap_or_default(),
            _ => {
                gaps.notes.push(format!("Tool {name} was called with conflicting operations, so its operation is unknown."));
                OperationKind::Unknown
            }
        };
        tool_defs.push(ToolDefinition {
            name,
            server: None,
            operation,
            privileged: t.privileged,
            schema_hash: None,
        });
    }

    // The primary model is the most used; ties go to the smallest.
    let model = model_counts
        .iter()
        .filter(|((p, m), _)| p != "unknown" && m != "unknown")
        .max_by(|a, b| a.1.cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|((provider, id), _)| ModelIdentity {
            provider: provider.clone(),
            id: id.clone(),
        });

    let mut trace = Trace {
        api_version: API_VERSION.into(),
        kind: TRACE_KIND.into(),
        metadata: TraceMetadata {
            trace_id: String::new(),
            origin: Origin::Imported,
            producer: generator(),
            created_at: None,
            labels: BTreeMap::new(),
            sources: vec![Provenance {
                source: SOURCE.into(),
                version: None,
                reference: (!options.reference.is_empty()).then(|| options.reference.clone()),
                limitations: vec![
                    "OpenTelemetry GenAI semantic conventions are in Development status and may change.".into(),
                    "Only exported spans are seen: dropped, sampled-out or unexported spans are absent.".into(),
                    "GenAI spans do not identify retries, so every call is recorded as attempt 1.".into(),
                    "Tool operation, privilege and resource, destination regions and task completion are known only from the optional ballast.* attributes or the region map; otherwise they are unknown and listed in completeness.missing."
                        .into(),
                    "gen_ai.usage.input_tokens is read as including cached tokens, as the conventions require; tokens billed at the full input rate are input_tokens less cache_read.input_tokens. Cache-write tokens are priced at the normal input rate."
                        .into(),
                ],
            }],
        },
        agent: AgentIdentity { name, version, config_hash: None, prompt_hash: None },
        model,
        scenario: ScenarioRef { id: options.scenario.clone(), name: None, description: None, digest: None },
        mcp_servers: vec![],
        tools: tool_defs,
        permissions: Permissions::default(),
        data_flows: vec![],
        runs,
        completeness: Completeness { missing: gaps.missing, notes: gaps.notes },
        redaction: RedactionSummary::default(),
    };

    // The id is a digest of the trace with an empty id, as for simulated traces.
    let value = serde_json::to_value(&trace)
        .map_err(|e| Error::Execution(format!("cannot serialise the imported trace: {e}")))?;
    trace.metadata.trace_id = sha256_json(&value);
    trace.validate(CONTEXT)?;
    Ok(trace)
}

/// Adds a note unless it is already present.
fn note_once(notes: &mut Vec<String>, note: &str) {
    if !notes.iter().any(|n| n == note) {
        notes.push(note.to_string());
    }
}
