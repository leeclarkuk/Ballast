//! The replay engine: re-executes a recorded trace.
//!
//! Replay is a pure function over the recorded trace. It never contacts a
//! model or a tool. Each recorded *logical call* (a first attempt and the
//! retries that followed it) is re-executed on a rebuilt deterministic clock,
//! answered from the recorded durations, statuses and response digests.
//!
//! With no faults and no overrides the replayed events equal the recorded
//! ones, apart from the basis (always `simulated`), which proves the replay
//! is deterministic. Injected faults change what happens: the retry policy
//! then decides whether new attempts are issued, and each place where the
//! replay departs from the recording is reported as a [`Divergence`].
//!
//! Limitations, stated in the outcome's notes: calls are replayed one after
//! another, so recorded concurrency is flattened, and event sequence numbers
//! are renumbered contiguously.

use std::collections::BTreeMap;

use ballast_core::evidence::{Basis, Provenance};
use ballast_core::trace::{
    CallStatus, Event, ModelCall, Origin, Outcome, Run, RunStatus, ToolCall, Trace,
};
use ballast_core::{Error, Result, VERSION, generator};
use serde::{Deserialize, Serialize};

use crate::scenario::{Fault, MAX_ATTEMPTS, RetryPolicy, Timeouts};
use crate::simulate::compute_trace_id;

/// The sentence every replay outcome carries.
const REPLAY_CAVEAT: &str = "A replay reproduces recorded actions against recorded responses. It is not evidence of how a different model or agent version would behave.";

/// What to change when replaying.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplayOptions {
    /// Faults to inject. Run numbers count from 0; occurrences count every
    /// attempt of the tool in the run from 1. In a replay, `afterStep`
    /// counts recorded model calls and logical tool calls from 0.
    pub faults: Vec<Fault>,
    /// The retry policy for attempts the recording does not contain. When
    /// absent, a policy is inferred from the recorded retries.
    pub retry: Option<RetryPolicy>,
    /// Extra latency added to every call, in milliseconds.
    pub latency_ms_override: Option<u64>,
}

/// A place where the replay departed from the recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Divergence {
    /// The run, counted from 0.
    pub run: u32,
    /// The replayed event concerned, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<u64>,
    pub description: String,
}

/// The result of a replay.
#[derive(Debug, Clone, PartialEq)]
pub struct ReplayOutcome {
    pub trace: Trace,
    pub divergences: Vec<Divergence>,
    pub notes: Vec<String>,
}

/// A recorded logical call.
enum Item<'a> {
    Model(&'a ModelCall),
    /// A first attempt followed by its recorded retries, in order.
    Tool(Vec<&'a ToolCall>),
}

impl Item<'_> {
    fn first_start(&self) -> u64 {
        match self {
            Item::Model(m) => m.start_ms,
            Item::Tool(c) => c.first().map_or(0, |t| t.start_ms),
        }
    }

    fn last_end(&self) -> u64 {
        match self {
            Item::Model(m) => m.start_ms.saturating_add(m.duration_ms),
            Item::Tool(c) => c
                .iter()
                .map(|t| t.start_ms.saturating_add(t.duration_ms))
                .max()
                .unwrap_or(0),
        }
    }
}

/// Replays `trace` under `options`.
pub fn replay(trace: &Trace, options: &ReplayOptions) -> Result<ReplayOutcome> {
    trace.validate("replay input")?;

    let mut known: Vec<&str> = trace.tools.iter().map(|t| t.name.as_str()).collect();
    for run in &trace.runs {
        for ev in &run.events {
            if let Event::ToolCall(t) = ev {
                known.push(t.tool.as_str());
            }
        }
    }
    known.sort_unstable();
    known.dedup();
    for (i, fault) in options.faults.iter().enumerate() {
        let ctx = format!("replay fault {i}");
        fault.validate_shape(&ctx)?;
        if let Some(tool) = &fault.tool
            && known.binary_search(&tool.as_str()).is_err()
        {
            return Err(Error::invalid(
                ctx,
                format!("tool {tool:?} does not appear in the trace"),
                format!("fault one of the recorded tools: {}", known.join(", ")),
            ));
        }
    }
    if let Some(p) = &options.retry
        && !(1..=MAX_ATTEMPTS).contains(&p.max_attempts)
    {
        return Err(Error::invalid(
            "replay retry policy",
            format!(
                "maxAttempts is {}, but must be 1 to {MAX_ATTEMPTS}",
                p.max_attempts
            ),
            "maxAttempts counts the first attempt, so 1 means no retries",
        ));
    }

    let engine = Engine {
        options,
        inferred: infer_policy(trace),
        timeouts: infer_timeouts(trace),
        default_timeout: infer_default_timeout(trace),
    };
    let mut divergences = Vec::new();
    let mut runs = Vec::with_capacity(trace.runs.len());
    for run in &trace.runs {
        runs.push(engine.run(run, &mut divergences));
    }

    let mut out = trace.clone();
    out.runs = runs;
    out.metadata.origin = Origin::Replayed;
    out.metadata.producer = generator();
    out.metadata.created_at = None;
    out.metadata.sources.push(Provenance {
        source: "ballast replay".into(),
        version: Some(VERSION.into()),
        reference: Some(trace.metadata.trace_id.clone()),
        limitations: vec![REPLAY_CAVEAT.into()],
    });
    out.completeness
        .notes
        .push(format!("Replayed from trace {}.", trace.metadata.trace_id));
    out.metadata.trace_id = compute_trace_id(&out);

    let mut notes = vec![
        REPLAY_CAVEAT.to_string(),
        "No model, tool or network was contacted; every response comes from the recording.".to_string(),
        "Calls are replayed one after another, so recorded concurrency is flattened, and event sequence numbers are renumbered from the first recorded one.".to_string(),
    ];
    if !options.faults.is_empty() {
        notes.push(format!(
            "{} fault(s) were injected. Replay cannot know how the agent handles a failed call: a run with new failures is marked partial, never failed.",
            options.faults.len()
        ));
    }
    if let Some(ms) = options.latency_ms_override {
        notes.push(format!("{ms} ms of latency was added to every call."));
    }
    if options.retry.is_none() && !options.faults.is_empty() {
        notes.push(format!(
            "The retry policy was inferred from the recording: up to {} attempt(s), {} ms linear backoff, retrying succeeded calls: {}.",
            engine.inferred.max_attempts, engine.inferred.backoff_ms, engine.inferred.retry_succeeded
        ));
    }
    Ok(ReplayOutcome {
        trace: out,
        divergences,
        notes,
    })
}

/// Infers the retry policy the recorded agent appears to have used.
fn infer_policy(trace: &Trace) -> RetryPolicy {
    let mut policy = RetryPolicy::default();
    let mut backoff: Option<u64> = None;
    for run in &trace.runs {
        let calls: BTreeMap<u64, &ToolCall> = run
            .events
            .iter()
            .filter_map(|e| match e {
                Event::ToolCall(t) => Some((t.seq, t)),
                Event::ModelCall(_) => None,
            })
            .collect();
        for t in calls.values() {
            policy.max_attempts = policy.max_attempts.max(t.attempt);
            let Some(parent) = t.retry_of.and_then(|p| calls.get(&p)) else {
                continue;
            };
            if parent.status == CallStatus::Success {
                policy.retry_succeeded = true;
            } else if backoff.is_none() && t.attempt == 2 {
                backoff = Some(
                    t.start_ms
                        .saturating_sub(parent.start_ms.saturating_add(parent.duration_ms)),
                );
            }
        }
    }
    policy.max_attempts = policy.max_attempts.min(MAX_ATTEMPTS);
    policy.backoff_ms = backoff.unwrap_or(0);
    policy
}

/// The longest recorded timeout of each tool.
fn infer_timeouts(trace: &Trace) -> BTreeMap<String, u64> {
    let mut map: BTreeMap<String, u64> = BTreeMap::new();
    for run in &trace.runs {
        for ev in &run.events {
            if let Event::ToolCall(t) = ev
                && t.status == CallStatus::Timeout
            {
                let e = map.entry(t.tool.clone()).or_insert(0);
                *e = (*e).max(t.duration_ms);
            }
        }
    }
    map
}

/// The longest recorded timeout of any tool, else the scenario default.
fn infer_default_timeout(trace: &Trace) -> u64 {
    infer_timeouts(trace)
        .values()
        .copied()
        .max()
        .unwrap_or(Timeouts::default().tool_ms)
}

struct Engine<'a> {
    options: &'a ReplayOptions,
    inferred: RetryPolicy,
    timeouts: BTreeMap<String, u64>,
    default_timeout: u64,
}

/// The mutable state of one replayed run.
struct RunState {
    index: u32,
    clock: u64,
    next_seq: u64,
    /// The end of the previous recorded item, on the recorded clock.
    recorded_end: u64,
    /// Recorded seq to replayed seq.
    seq_map: BTreeMap<u64, u64>,
    occurrences: BTreeMap<String, u32>,
    events: Vec<Event>,
    recorded_failed: u64,
    replayed_failed: u64,
}

impl RunState {
    fn take_seq(&mut self) -> u64 {
        let s = self.next_seq;
        self.next_seq += 1;
        s
    }
}

fn group(run: &Run) -> Vec<Item<'_>> {
    let mut items: Vec<Item<'_>> = Vec::new();
    let mut owner: BTreeMap<u64, usize> = BTreeMap::new();
    for ev in &run.events {
        match ev {
            Event::ModelCall(m) => items.push(Item::Model(m)),
            Event::ToolCall(t) => {
                let parent = t.retry_of.and_then(|p| owner.get(&p).copied());
                if let Some(ix) = parent
                    && let Some(Item::Tool(chain)) = items.get_mut(ix)
                {
                    chain.push(t);
                    owner.insert(t.seq, ix);
                } else {
                    owner.insert(t.seq, items.len());
                    items.push(Item::Tool(vec![t]));
                }
            }
        }
    }
    items
}

impl Engine<'_> {
    fn policy(&self) -> &RetryPolicy {
        self.options.retry.as_ref().unwrap_or(&self.inferred)
    }

    fn extra(&self) -> u64 {
        self.options.latency_ms_override.unwrap_or(0)
    }

    fn run(&self, run: &Run, divergences: &mut Vec<Divergence>) -> Run {
        let items = group(run);
        let mut st = RunState {
            index: run.index,
            clock: 0,
            next_seq: run.events.first().map_or(0, Event::seq),
            recorded_end: 0,
            seq_map: BTreeMap::new(),
            occurrences: BTreeMap::new(),
            events: Vec::with_capacity(run.events.len()),
            recorded_failed: 0,
            replayed_failed: 0,
        };

        let mut terminated_at: Option<usize> = None;
        for (i, item) in items.iter().enumerate() {
            st.clock = st
                .clock
                .saturating_add(item.first_start().saturating_sub(st.recorded_end));
            match item {
                Item::Model(m) => self.replay_model(&mut st, m),
                Item::Tool(chain) => self.replay_tool(&mut st, chain, divergences),
            }
            st.recorded_end = item.last_end().max(st.recorded_end);
            if self
                .options
                .faults
                .iter()
                .any(|f| f.terminates_after(run.index, i as u64))
            {
                terminated_at = Some(i);
                break;
            }
        }

        let outcome = if let Some(i) = terminated_at {
            let skipped = items.len() - i - 1;
            divergences.push(Divergence {
                run: run.index,
                seq: st.events.last().map(Event::seq),
                description: format!(
                    "run terminated by injected fault after step {i}; {skipped} recorded step(s) were not replayed (recorded status: {})",
                    run.outcome.status.label()
                ),
            });
            Outcome {
                status: RunStatus::Terminated,
                task_completed: false,
                reason: Some(format!("terminated by injected fault after step {i}")),
                answer_hash: None,
            }
        } else {
            let mut outcome = run.outcome.clone();
            if st.replayed_failed > st.recorded_failed && outcome.status == RunStatus::Completed {
                outcome.status = RunStatus::Partial;
                outcome.reason = Some(format!(
                    "{} tool call(s) failed under the replay and the run continued",
                    st.replayed_failed
                ));
                divergences.push(Divergence {
                    run: run.index,
                    seq: None,
                    description: format!(
                        "run outcome changed from completed to partial: {} tool call(s) now fail (recorded: {})",
                        st.replayed_failed, st.recorded_failed
                    ),
                });
            }
            // Keep any idle time the recording had after its last event.
            let tail = run.duration_ms.saturating_sub(st.recorded_end);
            st.clock = st.clock.saturating_add(tail);
            outcome
        };

        Run {
            index: run.index,
            seed: run.seed,
            duration_ms: st.clock,
            outcome,
            events: st.events,
            measured_costs: run.measured_costs.clone(),
        }
    }

    fn replay_model(&self, st: &mut RunState, m: &ModelCall) {
        let mut ev = m.clone();
        ev.seq = st.take_seq();
        ev.start_ms = st.clock;
        ev.duration_ms = m.duration_ms.saturating_add(self.extra());
        ev.retry_of = m.retry_of.and_then(|r| st.seq_map.get(&r).copied());
        ev.basis = Basis::Simulated;
        st.seq_map.insert(m.seq, ev.seq);
        st.clock = st.clock.saturating_add(ev.duration_ms);
        st.events.push(Event::ModelCall(ev));
    }

    fn timeout_for(&self, tool: &str) -> u64 {
        self.timeouts
            .get(tool)
            .copied()
            .unwrap_or(self.default_timeout)
    }

    fn replay_tool(
        &self,
        st: &mut RunState,
        chain: &[&ToolCall],
        divergences: &mut Vec<Divergence>,
    ) {
        let Some(&first) = chain.first() else { return };
        let tool = first.tool.as_str();
        let recorded_final = chain.last().map_or(first.status, |t| t.status);
        let policy = self.policy();

        let mut attempt = 1u32;
        let mut prev_out: Option<u64> = None;
        let mut diverged = false;
        let mut had_success = false;
        let mut policy_mode = false;
        let mut last_status;
        let mut last_seq;
        loop {
            let index = (attempt - 1) as usize;
            let recorded = chain.get(index).copied();
            if attempt > 1 {
                let gap = match (policy_mode, recorded, chain.get(index - 1)) {
                    (false, Some(r), Some(p)) => r
                        .start_ms
                        .saturating_sub(p.start_ms.saturating_add(p.duration_ms)),
                    _ => policy.backoff_before(attempt),
                };
                st.clock = st.clock.saturating_add(gap);
            }
            let occurrence = {
                let n = st.occurrences.entry(tool.to_string()).or_insert(0);
                *n += 1;
                *n
            };
            let fault = self
                .options
                .faults
                .iter()
                .find_map(|f| f.forced_status(tool, st.index, occurrence));
            diverged |= fault.is_some();

            // Choose the recorded event that answers this attempt.
            let fallback = || {
                chain
                    .iter()
                    .rev()
                    .find(|t| t.status == CallStatus::Success)
                    .or(chain.last())
                    .copied()
                    .unwrap_or(first)
            };
            let source =
                recorded.unwrap_or_else(|| if fault.is_some() { first } else { fallback() });
            let mut ev = source.clone();
            ev.seq = st.take_seq();
            ev.start_ms = st.clock;
            ev.attempt = attempt;
            ev.retry_of = prev_out;
            ev.basis = Basis::Simulated;
            for e in &mut ev.effects {
                e.basis = Basis::Simulated;
            }
            if recorded.is_none() {
                ev.call_id = format!("{}-a{attempt}", first.call_id);
            }
            if let Some(status) = fault {
                ev.status = status;
                ev.duration_ms = match status {
                    CallStatus::Denied => 0,
                    CallStatus::Timeout => self.timeout_for(tool),
                    CallStatus::Error | CallStatus::Success => source.duration_ms,
                };
                ev.response_hash = None;
                ev.response_bytes = None;
                if status == CallStatus::Denied {
                    ev.effects.clear();
                }
                if recorded.map(|r| r.status) != Some(status) {
                    divergences.push(Divergence {
                        run: st.index,
                        seq: Some(ev.seq),
                        description: format!(
                            "injected {} fault on attempt {attempt} of {tool} (recorded: {})",
                            status.label(),
                            recorded.map_or("no such attempt", |r| r.status.label())
                        ),
                    });
                }
            } else if recorded.is_none() {
                divergences.push(Divergence {
                    run: st.index,
                    seq: Some(ev.seq),
                    description: format!(
                        "attempt {attempt} of {tool} is not in the recording; it was issued by the retry policy and answered with the recorded {} response",
                        ev.status.label()
                    ),
                });
            }
            if let Some(r) = recorded {
                st.seq_map.insert(r.seq, ev.seq);
            }
            ev.duration_ms = ev.duration_ms.saturating_add(self.extra());

            let status = ev.status;
            last_status = status;
            last_seq = ev.seq;
            prev_out = Some(ev.seq);
            st.clock = st.clock.saturating_add(ev.duration_ms);
            st.events.push(Event::ToolCall(ev));

            // Follow the recording until a fault or an explicit policy takes over.
            policy_mode = self.options.retry.is_some() || diverged;
            let again = if policy_mode {
                if status == CallStatus::Success {
                    policy.retry_succeeded && !had_success
                } else {
                    policy.retries_failure(status, attempt)
                }
            } else {
                chain.len() > attempt as usize
            };
            had_success |= status == CallStatus::Success;
            if !again {
                break;
            }
            attempt += 1;
        }

        if chain.len() > attempt as usize {
            divergences.push(Divergence {
                run: st.index,
                seq: Some(last_seq),
                description: format!(
                    "recorded attempts {} to {} of {tool} were not replayed under the retry policy",
                    attempt + 1,
                    chain.len()
                ),
            });
        }
        if last_status != recorded_final {
            divergences.push(Divergence {
                run: st.index,
                seq: Some(last_seq),
                description: format!(
                    "the call to {tool} now ends {} (recorded: {})",
                    last_status.label(),
                    recorded_final.label()
                ),
            });
        }
        st.recorded_failed += u64::from(recorded_final != CallStatus::Success);
        st.replayed_failed += u64::from(last_status != CallStatus::Success);
    }
}
