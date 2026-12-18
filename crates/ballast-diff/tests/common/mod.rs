//! Hand-built traces and proptest strategies for the comparison and policy
//! tests. This file is identical in `ballast-diff` and `ballast-policy`; keep
//! the two copies in step.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeMap, BTreeSet};

use ballast_core::evidence::Basis;
use ballast_core::trace::{
    AgentIdentity, CallStatus, Completeness, Destination, Event, ModelCall, ModelIdentity,
    OperationKind, Origin, Outcome, PermissionGrant, Permissions, RedactionSummary, Run, RunStatus,
    ScenarioRef, TokenUsage, ToolCall, Trace, TraceMetadata,
};
use ballast_core::{API_VERSION, Decimal};
use proptest::prelude::*;

// ---------------------------------------------------------------------------
// Events

/// A model request. Priced by the synthetic catalogue.
pub fn model(input: u64, output: u64, cached: u64) -> Event {
    Event::ModelCall(ModelCall {
        seq: 0,
        start_ms: 0,
        duration_ms: 100,
        provider: "synthetic".into(),
        model: "synthetic-large".into(),
        usage: TokenUsage {
            input_tokens: input,
            output_tokens: output,
            cached_input_tokens: cached,
        },
        status: CallStatus::Success,
        attempt: 1,
        retry_of: None,
        request_hash: None,
        destination: None,
        basis: Basis::Simulated,
    })
}

/// A model request the catalogue has no price for.
pub fn unpriced_model(input: u64, output: u64) -> Event {
    match model(input, output, 0) {
        Event::ModelCall(mut m) => {
            m.model = "mystery".into();
            Event::ModelCall(m)
        }
        e => e,
    }
}

/// A successful read of no particular resource.
pub fn tool(name: &str) -> Event {
    Event::ToolCall(ToolCall {
        seq: 0,
        start_ms: 0,
        duration_ms: 50,
        call_id: String::new(),
        tool: name.into(),
        server: None,
        operation: OperationKind::Read,
        privileged: false,
        resource: None,
        destination: None,
        status: CallStatus::Success,
        attempt: 1,
        retry_of: None,
        arguments_hash: None,
        arguments: None,
        response_hash: None,
        response_bytes: None,
        effects: Vec::new(),
        basis: Basis::Simulated,
    })
}

/// Builder-style edits of a tool event.
pub trait ToolEdit: Sized {
    fn edit(self, f: impl FnOnce(&mut ToolCall)) -> Self;

    fn op(self, op: OperationKind) -> Self {
        self.edit(|t| t.operation = op)
    }
    fn write(self) -> Self {
        self.op(OperationKind::Write)
    }
    fn on(self, resource: &str) -> Self {
        self.edit(|t| t.resource = Some(resource.into()))
    }
    fn args(self, hash: &str) -> Self {
        self.edit(|t| t.arguments_hash = Some(hash.into()))
    }
    fn privileged(self) -> Self {
        self.edit(|t| t.privileged = true)
    }
    fn status(self, s: CallStatus) -> Self {
        self.edit(|t| t.status = s)
    }
    fn retry(self, attempt: u32, of: u64) -> Self {
        self.edit(|t| {
            t.attempt = attempt;
            t.retry_of = Some(of);
        })
    }
    fn to(self, host: &str, region: Option<&str>, classes: &[&str]) -> Self {
        self.edit(|t| {
            t.destination = Some(Destination {
                host: host.into(),
                region: region.map(str::to_string),
                data_classes: classes.iter().map(|c| c.to_string()).collect(),
            })
        })
    }
    fn basis(self, b: Basis) -> Self {
        self.edit(|t| t.basis = b)
    }
}

impl ToolEdit for Event {
    fn edit(mut self, f: impl FnOnce(&mut ToolCall)) -> Self {
        if let Event::ToolCall(t) = &mut self {
            f(t);
        }
        self
    }
}

// ---------------------------------------------------------------------------
// Runs and traces

/// A completed run of `duration_ms`, with events numbered 0, 1, 2, … in order.
pub fn run(duration_ms: u64, events: Vec<Event>) -> Run {
    numbered(
        Run {
            index: 0,
            seed: None,
            duration_ms,
            outcome: Outcome {
                status: RunStatus::Completed,
                task_completed: true,
                reason: None,
                answer_hash: None,
            },
            events,
            measured_costs: Vec::new(),
        },
        0,
    )
}

/// Renumbers a run's events and gives it an index.
pub fn numbered(mut r: Run, index: u32) -> Run {
    r.index = index;
    let mut start = 0;
    for (i, ev) in r.events.iter_mut().enumerate() {
        match ev {
            Event::ModelCall(m) => {
                m.seq = i as u64;
                m.start_ms = start;
                start += m.duration_ms;
            }
            Event::ToolCall(t) => {
                t.seq = i as u64;
                t.call_id = format!("call-{i}");
                t.start_ms = start;
                start += t.duration_ms;
            }
        }
    }
    r
}

pub trait RunEdit: Sized {
    fn with(self, f: impl FnOnce(&mut Run)) -> Self;

    fn failed_task(self) -> Self {
        self.with(|r| {
            r.outcome.status = RunStatus::Failed;
            r.outcome.task_completed = false;
        })
    }
    fn terminated(self) -> Self {
        self.with(|r| {
            r.outcome.status = RunStatus::Terminated;
            r.outcome.task_completed = false;
        })
    }
    fn partial(self) -> Self {
        self.with(|r| {
            r.outcome.status = RunStatus::Partial;
            r.outcome.task_completed = false;
        })
    }
}

impl RunEdit for Run {
    fn with(mut self, f: impl FnOnce(&mut Run)) -> Self {
        f(&mut self);
        self
    }
}

/// A trace of the given runs, numbered in order. Simulated, scenario `s`.
pub fn trace(runs: Vec<Run>) -> Trace {
    Trace {
        api_version: API_VERSION.into(),
        kind: "ExecutionTrace".into(),
        metadata: TraceMetadata {
            trace_id: "test".into(),
            origin: Origin::Simulated,
            producer: "tests".into(),
            created_at: None,
            labels: BTreeMap::new(),
            sources: Vec::new(),
        },
        agent: AgentIdentity {
            name: "agent".into(),
            version: "1".into(),
            config_hash: None,
            prompt_hash: None,
        },
        model: Some(ModelIdentity {
            provider: "synthetic".into(),
            id: "synthetic-large".into(),
        }),
        scenario: ScenarioRef {
            id: "s".into(),
            name: None,
            description: None,
            digest: None,
        },
        mcp_servers: Vec::new(),
        tools: Vec::new(),
        permissions: Permissions::default(),
        data_flows: Vec::new(),
        runs: runs
            .into_iter()
            .enumerate()
            .map(|(i, r)| numbered(r, i as u32))
            .collect(),
        completeness: Completeness::default(),
        redaction: RedactionSummary::default(),
    }
}

/// `n` identical runs.
pub fn runs_of(n: usize, make: impl Fn() -> Run) -> Vec<Run> {
    (0..n).map(|_| make()).collect()
}

pub fn grant(target: &str, action: &str, resource: &str, privileged: bool) -> PermissionGrant {
    PermissionGrant {
        target: target.into(),
        action: action.into(),
        resource: resource.into(),
        privileged,
        basis: Basis::Potential,
        source: Some("test".into()),
        path: None,
    }
}

pub fn dec(s: &str) -> Decimal {
    s.parse().unwrap()
}

// ---------------------------------------------------------------------------
// proptest strategies

fn arb_status() -> impl Strategy<Value = CallStatus> {
    prop_oneof![
        8 => Just(CallStatus::Success),
        1 => Just(CallStatus::Error),
        1 => Just(CallStatus::Timeout),
        1 => Just(CallStatus::Denied),
    ]
}

fn arb_op() -> impl Strategy<Value = OperationKind> {
    prop_oneof![
        Just(OperationKind::Read),
        Just(OperationKind::Write),
        Just(OperationKind::Delete),
        Just(OperationKind::Execute),
        Just(OperationKind::Unknown),
    ]
}

type Dest = (&'static str, Option<&'static str>, &'static [&'static str]);

const DESTS: &[Dest] = &[
    ("gw.internal", Some("GB"), &["operational"]),
    ("api.vendor.example", Some("US"), &["logs"]),
    ("eu.vendor.example", Some("de"), &["logs", "pii"]),
    ("mystery.example", None, &["operational"]),
];

/// Everything needed to build one event, before it is numbered.
#[derive(Debug, Clone)]
struct EvSpec {
    is_model: bool,
    tokens: (u64, u64, u64),
    tool: &'static str,
    op: OperationKind,
    privileged: bool,
    resource: Option<&'static str>,
    dest: Option<usize>,
    status: CallStatus,
    retry: bool,
    args: Option<&'static str>,
    priced: bool,
}

fn arb_ev() -> impl Strategy<Value = EvSpec> {
    (
        any::<bool>(),
        (0u64..50_000, 0u64..5_000, 0u64..20_000),
        prop::sample::select(vec!["read", "write", "exec", "list", "send"]),
        arb_op(),
        any::<bool>(),
        prop::option::of(prop::sample::select(vec!["r/1", "r/2", "r/3"])),
        prop::option::of(0..DESTS.len()),
        arb_status(),
        any::<bool>(),
        prop::option::of(prop::sample::select(vec!["a1", "a2"])),
        prop::bool::weighted(0.9),
    )
        .prop_map(
            |(
                is_model,
                tokens,
                tool,
                op,
                privileged,
                resource,
                dest,
                status,
                retry,
                args,
                priced,
            )| {
                EvSpec {
                    is_model,
                    tokens,
                    tool,
                    op,
                    privileged,
                    resource,
                    dest,
                    status,
                    retry,
                    args,
                    priced,
                }
            },
        )
}

fn build(specs: &[EvSpec]) -> Vec<Event> {
    specs
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let retry = s.retry && i > 0;
            let mut ev = if s.is_model {
                let mut e = if s.priced {
                    model(s.tokens.0, s.tokens.1, s.tokens.2)
                } else {
                    unpriced_model(s.tokens.0, s.tokens.1)
                };
                if let Event::ModelCall(m) = &mut e {
                    m.status = s.status;
                    if retry {
                        m.attempt = 2;
                        m.retry_of = Some(i as u64 - 1);
                    }
                    if let Some(d) = s.dest {
                        let (h, r, c) = DESTS[d];
                        m.destination = Some(Destination {
                            host: h.into(),
                            region: r.map(str::to_string),
                            data_classes: c.iter().map(|x| x.to_string()).collect(),
                        });
                    }
                }
                e
            } else {
                let mut e = tool(s.tool).op(s.op).status(s.status);
                if s.privileged {
                    e = e.privileged();
                }
                if let Some(r) = s.resource {
                    e = e.on(r);
                }
                if let Some(a) = s.args {
                    e = e.args(a);
                }
                if let Some(d) = s.dest {
                    let (h, r, c) = DESTS[d];
                    e = e.to(h, r, c);
                }
                if retry {
                    e = e.retry(2, i as u64 - 1);
                }
                e
            };
            if let Event::ToolCall(t) = &mut ev {
                t.basis = Basis::Simulated;
            }
            ev
        })
        .collect()
}

fn arb_run() -> impl Strategy<Value = Run> {
    (
        prop::collection::vec(arb_ev(), 0..9),
        0u64..120_000,
        prop_oneof![
            6 => Just(RunStatus::Completed),
            1 => Just(RunStatus::Partial),
            1 => Just(RunStatus::Failed),
            1 => Just(RunStatus::Terminated),
        ],
    )
        .prop_map(|(specs, duration, status)| {
            let mut r = run(duration, build(&specs));
            r.outcome.status = status;
            r.outcome.task_completed = status == RunStatus::Completed;
            r
        })
}

fn arb_grants() -> impl Strategy<Value = Vec<PermissionGrant>> {
    prop::collection::vec(
        (
            prop::sample::select(vec!["kubernetes", "aws"]),
            prop::sample::select(vec!["get", "patch", "s3:*"]),
            prop::sample::select(vec!["pods", "deployments", "buckets"]),
            any::<bool>(),
        )
            .prop_map(|(t, a, r, p)| grant(t, a, r, p)),
        0..4,
    )
}

/// Any plausible trace: 0 to 4 runs of random events, with random reach.
pub fn arb_trace() -> impl Strategy<Value = Trace> {
    (
        prop::collection::vec(arb_run(), 0..5),
        arb_grants(),
        prop::sample::select(vec![Origin::Simulated, Origin::Imported]),
        prop::collection::btree_set(prop::sample::select(vec!["a", "b"]), 0..2),
    )
        .prop_map(|(runs, grants, origin, missing)| {
            let mut t = trace(runs);
            t.permissions.potential = grants;
            t.metadata.origin = origin;
            t.completeness.missing = missing
                .into_iter()
                .map(String::from)
                .collect::<BTreeSet<_>>();
            t
        })
}
