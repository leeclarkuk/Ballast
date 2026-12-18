#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::evidence::Basis;
use ballast_core::trace::{CallStatus, Event, Origin, RunStatus, Trace};
use ballast_replay::{Fault, FaultKind, ReplayOptions, RetryPolicy, replay, simulate};
use common::{BASIC, doc, scenario, tool_calls};

const FINAL: &str = "  - final: {taskCompleted: true, answer: done}";

fn recorded(yaml: &str) -> Trace {
    simulate(&scenario(yaml)).unwrap()
}

fn call_fault(kind: FaultKind, tool: &str, run: Option<u32>, occurrence: Option<u32>) -> Fault {
    Fault {
        kind,
        tool: Some(tool.into()),
        run,
        occurrence,
        after_step: None,
    }
}

/// Events with the basis normalised, for comparing a replay to a recording.
fn events(trace: &Trace) -> Vec<Vec<Event>> {
    trace
        .runs
        .iter()
        .map(|r| {
            r.events
                .iter()
                .cloned()
                .map(|mut e| {
                    match &mut e {
                        Event::ModelCall(m) => m.basis = Basis::Simulated,
                        Event::ToolCall(t) => {
                            t.basis = Basis::Simulated;
                            t.effects
                                .iter_mut()
                                .for_each(|f| f.basis = Basis::Simulated);
                        }
                    }
                    e
                })
                .collect()
        })
        .collect()
}

#[test]
fn replay_without_faults_reproduces_the_events_exactly() {
    let original = recorded(BASIC);
    let out = replay(&original, &ReplayOptions::default()).unwrap();
    assert_eq!(out.trace.runs, original.runs);
    assert!(out.divergences.is_empty(), "{:?}", out.divergences);
    out.trace.validate("replayed").unwrap();
}

#[test]
fn replay_labels_itself_and_cites_the_original() {
    let original = recorded(BASIC);
    let out = replay(&original, &ReplayOptions::default()).unwrap();
    assert_eq!(out.trace.metadata.origin, Origin::Replayed);
    assert_ne!(out.trace.metadata.trace_id, original.metadata.trace_id);
    let src = out.trace.metadata.sources.last().unwrap();
    assert_eq!(src.source, "ballast replay");
    assert_eq!(
        src.reference.as_deref(),
        Some(original.metadata.trace_id.as_str())
    );
    assert!(out.notes.iter().any(|n| n.contains(
        "A replay reproduces recorded actions against recorded responses. It is not evidence of how a different model or agent version would behave."
    )));
    assert!(out.trace.metadata.created_at.is_none());
}

#[test]
fn replay_is_deterministic() {
    let original = recorded(BASIC);
    let options = ReplayOptions {
        faults: vec![call_fault(
            FaultKind::Error,
            "get_service_health",
            None,
            Some(1),
        )],
        ..ReplayOptions::default()
    };
    let a = serde_json::to_string(&replay(&original, &options).unwrap().trace).unwrap();
    let b = serde_json::to_string(&replay(&original, &options).unwrap().trace).unwrap();
    assert_eq!(a, b);
}

#[test]
fn replay_reproduces_recorded_retries_and_retry_succeeded() {
    let y = doc(
        "execution: {runs: 3, seed: 3, latencyJitterPercent: 30, retry: {maxAttempts: 4, backoffMs: 40, retrySucceeded: true}}\ntools:\n  - {name: f, latencyMs: 100, failureRate: '0.6', response: {bytes: 10}}\n  - {name: g, latencyMs: 30}",
        &format!("  - {{tool: f, repeat: 3}}\n  - tool: g\n{FINAL}"),
    );
    let original = recorded(&y);
    assert!(
        original.runs.iter().any(|r| r.events.len() > 4),
        "scenario should include retries"
    );
    let out = replay(&original, &ReplayOptions::default()).unwrap();
    assert_eq!(out.trace.runs, original.runs);
    assert!(out.divergences.is_empty());
}

#[test]
fn replaying_an_observed_trace_changes_only_the_basis() {
    let mut original = recorded(BASIC);
    for run in &mut original.runs {
        for ev in &mut run.events {
            match ev {
                Event::ModelCall(m) => m.basis = Basis::Observed,
                Event::ToolCall(t) => {
                    t.basis = Basis::Observed;
                    t.effects.iter_mut().for_each(|e| e.basis = Basis::Observed);
                }
            }
        }
    }
    original.metadata.origin = Origin::Imported;
    let out = replay(&original, &ReplayOptions::default()).unwrap();
    assert_eq!(events(&out.trace), events(&original));
    assert!(
        out.trace
            .runs
            .iter()
            .flat_map(|r| &r.events)
            .all(|e| e.basis() == Basis::Simulated)
    );
    assert_eq!(out.trace.runs[0].duration_ms, original.runs[0].duration_ms);
}

#[test]
fn an_injected_fault_produces_a_retry_and_divergences() {
    let y = doc(
        "execution: {retry: {maxAttempts: 3, backoffMs: 100}}\ntools:\n  - {name: r, latencyMs: 50, response: {bytes: 7}}",
        &format!("  - tool: r\n{FINAL}"),
    );
    let original = recorded(&y);
    assert_eq!(tool_calls(&original, 0).len(), 1);
    let options = ReplayOptions {
        faults: vec![call_fault(FaultKind::Error, "r", Some(0), Some(1))],
        retry: Some(RetryPolicy {
            max_attempts: 3,
            backoff_ms: 100,
            ..RetryPolicy::default()
        }),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    out.trace.validate("replayed").unwrap();
    let calls = tool_calls(&out.trace, 0);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].status, CallStatus::Error);
    assert!(calls[0].response_hash.is_none());
    assert_eq!(calls[1].attempt, 2);
    assert_eq!(calls[1].retry_of, Some(calls[0].seq));
    assert_eq!(calls[1].status, CallStatus::Success);
    assert_eq!(
        calls[1].response_hash,
        tool_calls(&original, 0)[0].response_hash
    );
    assert_eq!(
        calls[1].start_ms,
        50 + 100,
        "backoff comes from the inferred policy"
    );
    assert_eq!(out.trace.runs[0].outcome.status, RunStatus::Completed);
    assert!(out.divergences.len() >= 2);
    assert!(
        out.divergences
            .iter()
            .any(|d| d.description.contains("injected error fault") && d.seq == Some(calls[0].seq))
    );
    assert!(
        out.divergences
            .iter()
            .any(|d| d.description.contains("not in the recording") && d.seq == Some(calls[1].seq))
    );
}

#[test]
fn faults_can_exhaust_retries_and_make_a_run_partial() {
    let y = doc(
        "execution: {runs: 2, retry: {maxAttempts: 2}}\ntools:\n  - {name: r, latencyMs: 10}",
        &format!("  - tool: r\n{FINAL}"),
    );
    let original = recorded(&y);
    let options = ReplayOptions {
        faults: vec![call_fault(FaultKind::Timeout, "r", Some(1), None)],
        retry: Some(RetryPolicy {
            max_attempts: 2,
            ..RetryPolicy::default()
        }),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    assert_eq!(
        out.trace.runs[0], original.runs[0],
        "the unfaulted run is untouched"
    );
    let run = &out.trace.runs[1];
    assert_eq!(run.outcome.status, RunStatus::Partial);
    assert!(run.outcome.task_completed);
    let calls = tool_calls(&out.trace, 1);
    assert_eq!(calls.len(), 2);
    assert!(
        calls
            .iter()
            .all(|c| c.status == CallStatus::Timeout && c.duration_ms == 30_000)
    );
    assert!(out.divergences.iter().all(|d| d.run == 1));
    assert!(
        out.divergences
            .iter()
            .any(|d| d.description.contains("now ends timeout"))
    );
    assert!(
        out.divergences
            .iter()
            .any(|d| d.description.contains("completed to partial"))
    );
}

#[test]
fn denied_faults_are_not_retried() {
    let y = doc(
        "execution: {retry: {maxAttempts: 4}}\ntools:\n  - {name: r, latencyMs: 10}",
        &format!("  - tool: r\n{FINAL}"),
    );
    let out = replay(
        &recorded(&y),
        &ReplayOptions {
            faults: vec![call_fault(FaultKind::Denied, "r", None, None)],
            ..ReplayOptions::default()
        },
    )
    .unwrap();
    let calls = tool_calls(&out.trace, 0);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].status, CallStatus::Denied);
    assert_eq!(calls[0].duration_ms, 0);
}

#[test]
fn an_explicit_retry_policy_overrides_the_inferred_one() {
    let y = doc(
        "tools:\n  - {name: r, latencyMs: 10}",
        &format!("  - tool: r\n{FINAL}"),
    );
    let original = recorded(&y);
    let options = ReplayOptions {
        faults: vec![call_fault(FaultKind::Error, "r", None, None)],
        retry: Some(RetryPolicy {
            max_attempts: 3,
            backoff_ms: 5,
            ..RetryPolicy::default()
        }),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    let calls = tool_calls(&out.trace, 0);
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls.iter().map(|c| c.start_ms).collect::<Vec<_>>(),
        [0, 15, 35]
    );
    assert_eq!(out.trace.runs[0].outcome.status, RunStatus::Partial);
}

#[test]
fn an_explicit_policy_with_fewer_attempts_drops_recorded_retries() {
    let y = doc(
        "execution: {retry: {maxAttempts: 3}}\ntools:\n  - {name: r, failureRate: '1'}",
        &format!("  - tool: r\n{FINAL}"),
    );
    let original = recorded(&y);
    assert_eq!(tool_calls(&original, 0).len(), 3);
    let options = ReplayOptions {
        retry: Some(RetryPolicy::default()),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    assert_eq!(tool_calls(&out.trace, 0).len(), 1);
    assert!(
        out.divergences
            .iter()
            .any(|d| d.description.contains("were not replayed"))
    );
}

#[test]
fn a_terminate_fault_truncates_the_run() {
    let y = doc(
        "tools:\n  - {name: t, latencyMs: 10}",
        &format!("  - tool: t\n  - tool: t\n  - tool: t\n{FINAL}"),
    );
    let original = recorded(&y);
    let options = ReplayOptions {
        faults: vec![Fault {
            kind: FaultKind::Terminate,
            tool: None,
            run: None,
            occurrence: None,
            after_step: Some(1),
        }],
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    let run = &out.trace.runs[0];
    assert_eq!(run.events.len(), 2);
    assert_eq!(run.outcome.status, RunStatus::Terminated);
    assert!(!run.outcome.task_completed);
    assert_eq!(
        run.outcome.reason.as_deref(),
        Some("terminated by injected fault after step 1")
    );
    assert_eq!(run.duration_ms, 20);
    assert!(
        out.divergences[0]
            .description
            .contains("1 recorded step(s) were not replayed")
    );
    out.trace.validate("replayed").unwrap();
}

#[test]
fn latency_override_adds_to_every_call() {
    let original = recorded(BASIC);
    let options = ReplayOptions {
        latency_ms_override: Some(100),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    for (a, b) in original.runs.iter().zip(&out.trace.runs) {
        assert_eq!(a.events.len(), b.events.len());
        for (x, y) in a.events.iter().zip(&b.events) {
            assert_eq!(y.duration_ms(), x.duration_ms() + 100);
        }
        assert!(b.duration_ms > a.duration_ms);
    }
    assert!(out.notes.iter().any(|n| n.contains("100 ms")));
}

#[test]
fn faults_on_unknown_tools_or_bad_shapes_are_rejected() {
    let original = recorded(BASIC);
    let err = replay(
        &original,
        &ReplayOptions {
            faults: vec![call_fault(FaultKind::Error, "ghost", None, None)],
            ..ReplayOptions::default()
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("ghost"));
    assert!(err.hint().unwrap().contains("get_service_health"));

    let bad = Fault {
        kind: FaultKind::Terminate,
        tool: None,
        run: None,
        occurrence: None,
        after_step: None,
    };
    assert!(
        replay(
            &original,
            &ReplayOptions {
                faults: vec![bad],
                ..ReplayOptions::default()
            }
        )
        .is_err()
    );
    assert!(
        replay(
            &original,
            &ReplayOptions {
                retry: Some(RetryPolicy {
                    max_attempts: 0,
                    ..RetryPolicy::default()
                }),
                ..ReplayOptions::default()
            }
        )
        .is_err()
    );
}

#[test]
fn an_invalid_input_trace_is_rejected() {
    let mut original = recorded(BASIC);
    original.api_version = "ballast.dev/v9".into();
    assert!(replay(&original, &ReplayOptions::default()).is_err());
}

#[test]
fn the_example_scenario_fault_replays_into_a_partial_run() {
    let original = recorded(BASIC);
    let options = ReplayOptions {
        faults: vec![call_fault(
            FaultKind::Error,
            "get_service_health",
            Some(0),
            Some(1),
        )],
        retry: Some(RetryPolicy::default()),
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    assert_eq!(out.trace.runs[0].outcome.status, RunStatus::Partial);
    assert!(!out.divergences.is_empty());
}

#[test]
fn the_retry_policy_is_inferred_from_recorded_retries() {
    // Run 0 records a failed first attempt, a 70 ms backoff and a retry, so
    // the replay infers two attempts with a 70 ms backoff.
    let y = doc(
        "execution: {retry: {maxAttempts: 2, backoffMs: 70}}\ntools:\n  - {name: a, latencyMs: 10}\n  - {name: b, latencyMs: 20}\nfaults:\n  - {kind: error, tool: a, occurrence: 1}",
        &format!("  - tool: a\n  - tool: b\n{FINAL}"),
    );
    let original = recorded(&y);
    assert_eq!(tool_calls(&original, 0).len(), 3);
    let options = ReplayOptions {
        faults: vec![call_fault(FaultKind::Timeout, "b", None, Some(1))],
        ..ReplayOptions::default()
    };
    let out = replay(&original, &options).unwrap();
    let calls = tool_calls(&out.trace, 0);
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[2].status, CallStatus::Timeout);
    assert_eq!(calls[3].status, CallStatus::Success);
    assert_eq!(
        calls[3].start_ms,
        calls[2].start_ms + calls[2].duration_ms + 70
    );
    assert!(out.notes.iter().any(|n| n.contains("inferred")));
}
