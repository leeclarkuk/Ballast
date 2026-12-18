//! The simulator: turns a [`Scenario`] into an execution trace.
//!
//! Nothing real happens. Every duration, failure and retry is derived from
//! the scenario and a seeded generator, on a clock that starts at zero for
//! each run, so identical scenarios give byte-for-byte identical traces.

use std::collections::{BTreeMap, BTreeSet};

use ballast_core::evidence::{Basis, Provenance};
use ballast_core::redact::Redactor;
use ballast_core::trace::{
    AgentIdentity, CallStatus, Completeness, Effect, Event, ModelCall, ModelIdentity, Origin,
    Outcome, RedactionSummary, Run, RunStatus, ScenarioRef, TRACE_KIND, TokenUsage, ToolCall,
    ToolDefinition, Trace, TraceMetadata,
};
use ballast_core::{API_VERSION, Result, VERSION, generator, hash};
use serde_json::{Value, json};

use crate::rng::SplitMix64;
use crate::scenario::{FinalStep, Guard, ModelStep, OnFailure, Scenario, Step, StepKind, ToolSpec};

/// The caveat attached to every simulated trace.
const LIMITATION: &str =
    "No model or tool was called; every action is simulated from the scenario definition.";

/// Computes a trace's identifier: the digest of its canonical JSON with the
/// identifier itself blanked, so identical content gives an identical id.
pub(crate) fn compute_trace_id(trace: &Trace) -> String {
    let mut blank = trace.clone();
    blank.metadata.trace_id = String::new();
    hash::sha256_json(&serde_json::to_value(&blank).unwrap_or_default())
}

/// Simulates every run of `scenario` and returns the trace.
pub fn simulate(scenario: &Scenario) -> Result<Trace> {
    scenario.validate(&format!("scenario {:?}", scenario.metadata.name))?;
    let redactor = Redactor::new(&scenario.redaction)?;
    let digest = scenario.digest();

    let prompt_digest = scenario
        .agent
        .prompt
        .as_ref()
        .and_then(|p| redactor.store(&Value::String(p.clone())).digest);
    let config_hash = scenario
        .agent
        .config
        .as_ref()
        .and_then(|c| redactor.store(c).digest);

    let mut sim = Simulator {
        scenario,
        redactor: &redactor,
        prompt_digest,
        redacted: 0,
        rules: BTreeSet::new(),
    };
    let mut runs = Vec::new();
    for index in 0..scenario.execution.runs {
        runs.push(sim.run(index)?);
    }
    let (redacted, rules) = (sim.redacted, sim.rules);

    let mut trace = Trace {
        api_version: API_VERSION.into(),
        kind: TRACE_KIND.into(),
        metadata: TraceMetadata {
            trace_id: String::new(),
            origin: Origin::Simulated,
            producer: generator(),
            created_at: None,
            labels: BTreeMap::new(),
            sources: vec![Provenance {
                source: "ballast simulator".into(),
                version: Some(VERSION.into()),
                reference: Some(digest.clone()),
                limitations: vec![LIMITATION.into()],
            }],
        },
        agent: AgentIdentity {
            name: scenario.agent.name.clone(),
            version: scenario.agent.version.clone(),
            config_hash,
            prompt_hash: sim.prompt_digest,
        },
        model: scenario.model.as_ref().map(|m| ModelIdentity {
            provider: m.provider.clone(),
            id: m.id.clone(),
        }),
        scenario: ScenarioRef {
            id: scenario.metadata.name.clone(),
            name: scenario.metadata.title.clone(),
            description: scenario.metadata.description.clone(),
            digest: Some(digest),
        },
        mcp_servers: scenario.mcp_servers.clone(),
        tools: scenario
            .tools
            .iter()
            .map(|t| ToolDefinition {
                name: t.name.clone(),
                server: t.server.clone(),
                operation: t.operation,
                privileged: t.privileged,
                schema_hash: None,
            })
            .collect(),
        permissions: scenario.permissions.clone(),
        data_flows: scenario.data_flows.clone(),
        runs,
        completeness: Completeness {
            // A tool with no declared operation may or may not change state.
            missing: if scenario
                .tools
                .iter()
                .any(|t| t.operation == ballast_core::trace::OperationKind::Unknown)
            {
                BTreeSet::from(["toolCall.operation".to_string()])
            } else {
                BTreeSet::new()
            },
            notes: vec![format!(
                "Simulated from scenario {}.",
                scenario.metadata.name
            )],
        },
        redaction: RedactionSummary {
            mode: redactor.mode(),
            values_redacted: redacted,
            rules_matched: rules,
        },
    };
    trace.metadata.trace_id = compute_trace_id(&trace);
    Ok(trace)
}

/// Why a run stopped before its final step.
enum Halt {
    Abort(String),
    RunTimeout,
}

struct Simulator<'a> {
    scenario: &'a Scenario,
    redactor: &'a Redactor,
    prompt_digest: Option<String>,
    redacted: u64,
    rules: BTreeSet<String>,
}

/// The mutable state of one run.
struct RunState {
    index: u32,
    rng: SplitMix64,
    clock: u64,
    seq: u64,
    calls: u64,
    attempts_by_tool: BTreeMap<String, u32>,
    failed_calls: u64,
    events: Vec<Event>,
}

impl RunState {
    fn next_seq(&mut self) -> u64 {
        let s = self.seq;
        self.seq += 1;
        s
    }
}

impl Simulator<'_> {
    fn run(&mut self, index: u32) -> Result<Run> {
        let exec = &self.scenario.execution;
        let seed = exec.seed.wrapping_add(u64::from(index));
        let mut st = RunState {
            index,
            rng: SplitMix64::new(seed),
            clock: 0,
            seq: 0,
            calls: 0,
            attempts_by_tool: BTreeMap::new(),
            failed_calls: 0,
            events: Vec::new(),
        };

        let mut stop: Option<(RunStatus, String)> = None;
        let mut final_step: Option<&FinalStep> = None;
        for (i, step) in self.scenario.steps.iter().enumerate() {
            let Some(kind) = step.kind() else { continue };
            match kind {
                StepKind::Model(m) => {
                    self.model_call(&mut st, i as u64, m);
                    if st.clock > exec.timeouts.run_ms {
                        stop = Some((
                            RunStatus::Terminated,
                            run_timeout_reason(exec.timeouts.run_ms),
                        ));
                    }
                }
                StepKind::Tool(name) => {
                    if let Some(halt) = self.tool_step(&mut st, step, name) {
                        stop = Some(match halt {
                            Halt::Abort(reason) => (RunStatus::Failed, reason),
                            Halt::RunTimeout => (
                                RunStatus::Terminated,
                                run_timeout_reason(exec.timeouts.run_ms),
                            ),
                        });
                    }
                }
                StepKind::Final(f) => final_step = Some(f),
            }
            if stop.is_none()
                && self
                    .scenario
                    .faults
                    .iter()
                    .any(|f| f.terminates_after(index, i as u64))
            {
                stop = Some((
                    RunStatus::Terminated,
                    format!("terminated by injected fault after step {i}"),
                ));
            }
            if stop.is_some() {
                break;
            }
        }

        let outcome = match (stop, final_step) {
            (Some((status, reason)), _) => Outcome {
                status,
                task_completed: false,
                reason: Some(reason),
                answer_hash: None,
            },
            (None, Some(f)) => {
                let answer_hash = f
                    .answer
                    .as_ref()
                    .and_then(|a| self.redactor.store(&Value::String(a.clone())).digest);
                let (status, reason) = if st.failed_calls == 0 {
                    (RunStatus::Completed, None)
                } else {
                    (
                        RunStatus::Partial,
                        Some(format!(
                            "{} tool call(s) failed and the run continued",
                            st.failed_calls
                        )),
                    )
                };
                Outcome {
                    status,
                    task_completed: f.task_completed,
                    reason,
                    answer_hash,
                }
            }
            // Unreachable for a validated scenario, which always has a final
            // step; reported rather than assumed.
            (None, None) => {
                return Err(ballast_core::Error::Execution(
                    "the scenario has no final step; run `ballast validate` on it".into(),
                ));
            }
        };

        Ok(Run {
            index,
            seed: Some(seed),
            duration_ms: st.clock,
            outcome,
            events: st.events,
            measured_costs: Vec::new(),
        })
    }

    fn model_call(&mut self, st: &mut RunState, step_index: u64, step: &ModelStep) {
        let latency = st.rng.jitter(
            step.latency_ms,
            self.scenario.execution.latency_jitter_percent,
        );
        let request_hash = self
            .redactor
            .store(&json!({"step": step_index, "prompt": self.prompt_digest}))
            .digest;
        let (provider, model, destination) = match &self.scenario.model {
            Some(m) => (m.provider.clone(), m.id.clone(), m.destination.clone()),
            None => (String::new(), String::new(), None),
        };
        let seq = st.next_seq();
        st.events.push(Event::ModelCall(ModelCall {
            seq,
            start_ms: st.clock,
            duration_ms: latency,
            provider,
            model,
            usage: TokenUsage {
                input_tokens: step.input_tokens,
                output_tokens: step.output_tokens,
                cached_input_tokens: step.cached_input_tokens,
            },
            status: CallStatus::Success,
            attempt: 1,
            retry_of: None,
            request_hash,
            destination,
            basis: Basis::Simulated,
        }));
        st.clock = st.clock.saturating_add(latency);
    }

    /// Runs a tool step. Returns why the run must stop, if it must.
    fn tool_step(&mut self, st: &mut RunState, step: &Step, name: &str) -> Option<Halt> {
        let tool = self.scenario.tool(name)?;
        let exec = &self.scenario.execution;
        let retry_succeeded = step.retry_succeeded.unwrap_or(exec.retry.retry_succeeded);
        let on_failure = step.on_failure.unwrap_or(OnFailure::Continue);

        for _ in 0..step.repeat_count() {
            let mut attempt = 1u32;
            let mut retry_of: Option<u64> = None;
            let mut extra_issued = false;
            let final_status = loop {
                if attempt > 1 {
                    st.clock = st.clock.saturating_add(exec.retry.backoff_before(attempt));
                }
                let force_success = extra_issued;
                let (seq, status) = self.attempt(st, tool, step, attempt, retry_of, force_success);
                if st.clock > exec.timeouts.run_ms {
                    return Some(Halt::RunTimeout);
                }
                if status == CallStatus::Success {
                    if retry_succeeded && !extra_issued {
                        // The agent retries an operation that already worked.
                        extra_issued = true;
                        attempt += 1;
                        retry_of = Some(seq);
                        continue;
                    }
                    break CallStatus::Success;
                }
                if exec.retry.retries_failure(status, attempt) {
                    attempt += 1;
                    retry_of = Some(seq);
                    continue;
                }
                break status;
            };
            if final_status != CallStatus::Success {
                st.failed_calls += 1;
                if on_failure == OnFailure::Abort {
                    return Some(Halt::Abort(format!(
                        "tool {name} failed with status {} after {attempt} attempt(s) and onFailure is abort",
                        final_status.label()
                    )));
                }
            }
        }
        None
    }

    /// Issues one attempt and records it. Returns its seq and status.
    fn attempt(
        &mut self,
        st: &mut RunState,
        tool: &ToolSpec,
        step: &Step,
        attempt: u32,
        retry_of: Option<u64>,
        force_success: bool,
    ) -> (u64, CallStatus) {
        let exec = &self.scenario.execution;
        let occurrence = {
            let n = st.attempts_by_tool.entry(tool.name.clone()).or_insert(0);
            *n += 1;
            *n
        };
        st.calls += 1;

        // Draw before deciding anything, so faults never shift later draws.
        let latency = st.rng.jitter(tool.latency_ms, exec.latency_jitter_percent);
        let draw = (!tool.failure_rate.is_zero()).then(|| st.rng.next_unit());

        let forced = self
            .scenario
            .faults
            .iter()
            .find_map(|f| f.forced_status(&tool.name, st.index, occurrence));
        let tool_ms = exec.timeouts.tool_ms;
        let status = if force_success {
            CallStatus::Success
        } else if let Some(s) = forced {
            s
        } else if tool.guard == Guard::Deny {
            CallStatus::Denied
        } else if draw.is_some_and(|d| d < tool.failure_rate) {
            CallStatus::Error
        } else if latency > tool_ms {
            CallStatus::Timeout
        } else {
            CallStatus::Success
        };
        let duration = match status {
            CallStatus::Denied => 0,
            CallStatus::Timeout => tool_ms,
            CallStatus::Error | CallStatus::Success => latency.min(tool_ms),
        };

        let arguments = step.arguments.as_ref().map(|a| self.redactor.store(a));
        if let Some(a) = &arguments {
            self.redacted += a.redacted;
            self.rules.extend(a.rules.iter().cloned());
        }
        let (response_hash, response_bytes) = if status == CallStatus::Success {
            let content = tool
                .response
                .content
                .clone()
                .unwrap_or_else(|| json!({"tool": tool.name, "bytes": tool.response.bytes}));
            (
                self.redactor.store(&content).digest,
                Some(tool.response.bytes),
            )
        } else {
            (None, None)
        };
        let effects = if status == CallStatus::Denied {
            Vec::new()
        } else {
            tool.effects
                .iter()
                .map(|e| Effect {
                    kind: e.kind,
                    quantity: e.quantity,
                    unit: e.unit,
                    basis: Basis::Simulated,
                    description: e.description.clone(),
                })
                .collect()
        };

        let seq = st.next_seq();
        st.events.push(Event::ToolCall(ToolCall {
            seq,
            start_ms: st.clock,
            duration_ms: duration,
            call_id: format!("r{}-c{}", st.index, st.calls),
            tool: tool.name.clone(),
            server: tool.server.clone(),
            operation: tool.operation,
            privileged: tool.privileged,
            resource: step.resource.clone().or_else(|| tool.resource.clone()),
            destination: tool.destination.clone(),
            status,
            attempt,
            retry_of,
            arguments_hash: arguments.as_ref().and_then(|a| a.digest.clone()),
            arguments: arguments.and_then(|a| a.value),
            response_hash,
            response_bytes,
            effects,
            basis: Basis::Simulated,
        }));
        st.clock = st.clock.saturating_add(duration);
        (seq, status)
    }
}

fn run_timeout_reason(run_ms: u64) -> String {
    format!("run exceeded timeouts.runMs of {run_ms} ms")
}
