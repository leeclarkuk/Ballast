#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::evidence::Basis;
use ballast_core::redact::RedactionMode;
use ballast_core::trace::{CallStatus, Event, Origin, RunStatus};
use ballast_replay::simulate;
use common::{BASIC, doc, scenario, tool_calls};

const FINAL: &str = "  - final: {taskCompleted: true, answer: done}";

fn json(yaml: &str) -> String {
    let trace = simulate(&scenario(yaml)).unwrap();
    serde_json::to_string(&trace).unwrap()
}

#[test]
fn simulation_is_byte_for_byte_reproducible() {
    assert_eq!(json(BASIC), json(BASIC));
}

#[test]
fn the_example_trace_is_valid_and_labelled_simulated() {
    let trace = simulate(&scenario(BASIC)).unwrap();
    trace.validate("trace").unwrap();
    assert_eq!(trace.metadata.origin, Origin::Simulated);
    assert_eq!(trace.runs.len(), 5);
    assert!(trace.metadata.created_at.is_none());
    assert!(trace.metadata.trace_id.starts_with("sha256:"));
    assert_eq!(trace.scenario.id, "incident-investigation");
    assert_eq!(
        trace.scenario.name.as_deref(),
        Some("Production incident investigation")
    );
    assert!(trace.agent.prompt_hash.is_some() && trace.agent.config_hash.is_some());
    assert_eq!(trace.metadata.sources[0].source, "ballast simulator");
    assert_eq!(trace.metadata.sources[0].reference, trace.scenario.digest);
    assert!(trace.completeness.notes[0].contains("incident-investigation"));
    for run in &trace.runs {
        assert!(run.events.iter().all(|e| e.basis() == Basis::Simulated));
        assert_eq!(run.seed, Some(42 + u64::from(run.index)));
    }
}

#[test]
fn trace_id_is_the_digest_of_the_blanked_trace() {
    let mut trace = simulate(&scenario(BASIC)).unwrap();
    let id = trace.metadata.trace_id.clone();
    trace.metadata.trace_id = String::new();
    let digest = ballast_core::hash::sha256_json(&serde_json::to_value(&trace).unwrap());
    assert_eq!(id, digest);
}

#[test]
fn the_example_denies_the_rollback_without_retrying() {
    let trace = simulate(&scenario(BASIC)).unwrap();
    for run in 0..5 {
        let calls = tool_calls(&trace, run);
        let rollbacks: Vec<_> = calls
            .iter()
            .filter(|c| c.tool == "rollback_deployment")
            .collect();
        assert_eq!(rollbacks.len(), 1, "denied calls are never retried");
        assert_eq!(rollbacks[0].status, CallStatus::Denied);
        assert!(rollbacks[0].privileged);
    }
}

#[test]
fn seeds_change_jitter() {
    let a = json(&BASIC.replace("seed: 42", "seed: 1"));
    let b = json(&BASIC.replace("seed: 42", "seed: 2"));
    assert_ne!(a, b);
}

#[test]
fn jitter_is_bounded_and_clock_is_sequential() {
    let trace = simulate(&scenario(BASIC)).unwrap();
    for run in &trace.runs {
        let mut clock = 0;
        for ev in &run.events {
            assert!(ev.start_ms() >= clock);
            clock = ev.start_ms() + ev.duration_ms();
            if let Event::ModelCall(m) = ev {
                assert!(
                    m.duration_ms >= 630 && m.duration_ms <= 1210,
                    "{}",
                    m.duration_ms
                );
            }
        }
        assert_eq!(run.duration_ms, clock);
    }
}

#[test]
fn retries_back_off_linearly() {
    let y = doc(
        "execution: {retry: {maxAttempts: 3, backoffMs: 100}}\ntools:\n  - {name: flaky, latencyMs: 50, failureRate: '1'}",
        &format!("  - tool: flaky\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls.len(), 3);
    assert_eq!(
        calls.iter().map(|c| c.attempt).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(calls[0].retry_of, None);
    assert_eq!(calls[1].retry_of, Some(calls[0].seq));
    assert_eq!(calls[2].retry_of, Some(calls[1].seq));
    // 0..50, then 100 ms backoff, 150..200, then 200 ms backoff, 400..450.
    assert_eq!(
        calls.iter().map(|c| c.start_ms).collect::<Vec<_>>(),
        [0, 150, 400]
    );
    assert!(calls.iter().all(|c| c.status == CallStatus::Error));
    assert_eq!(trace.runs[0].outcome.status, RunStatus::Partial);
    assert!(trace.runs[0].outcome.task_completed);
    assert_eq!(trace.runs[0].duration_ms, 450);
}

#[test]
fn timeouts_are_retried_and_last_the_timeout() {
    let y = doc(
        "execution: {timeouts: {toolMs: 100}, retry: {maxAttempts: 2, on: [timeout]}}\ntools:\n  - {name: slow, latencyMs: 500}",
        &format!("  - tool: slow\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls.len(), 2);
    assert!(
        calls
            .iter()
            .all(|c| c.status == CallStatus::Timeout && c.duration_ms == 100)
    );
}

#[test]
fn errors_are_not_retried_when_not_listed() {
    let y = doc(
        "execution: {retry: {maxAttempts: 3, on: [timeout]}}\ntools:\n  - {name: f, failureRate: '1'}",
        &format!("  - tool: f\n{FINAL}"),
    );
    assert_eq!(tool_calls(&simulate(&scenario(&y)).unwrap(), 0).len(), 1);
}

#[test]
fn retry_succeeded_issues_one_extra_attempt() {
    let y = doc(
        "execution: {retry: {maxAttempts: 3, backoffMs: 10, retrySucceeded: true}}\ntools:\n  - {name: w, operation: write, latencyMs: 20}",
        &format!("  - tool: w\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].status, CallStatus::Success);
    assert_eq!(calls[1].attempt, 2);
    assert_eq!(calls[1].retry_of, Some(calls[0].seq));
    assert_eq!(calls[1].status, CallStatus::Success);
    assert_eq!(calls[1].start_ms, 20 + 10);
    assert!(calls[1].is_mutation());
    assert_eq!(calls[0].identity_key(), calls[1].identity_key());
}

#[test]
fn a_step_can_override_retry_succeeded() {
    let y = doc(
        "execution: {retry: {retrySucceeded: true}}\ntools:\n  - {name: w}",
        &format!("  - {{tool: w, retrySucceeded: false}}\n{FINAL}"),
    );
    assert_eq!(tool_calls(&simulate(&scenario(&y)).unwrap(), 0).len(), 1);
}

#[test]
fn repeat_issues_duplicate_calls() {
    let y = doc(
        "tools:\n  - {name: r, latencyMs: 5}",
        &format!("  - {{tool: r, arguments: {{q: 1}}, repeat: 3}}\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls.len(), 3);
    assert!(calls.iter().all(|c| c.attempt == 1 && c.retry_of.is_none()));
    let keys: std::collections::BTreeSet<_> = calls.iter().map(|c| c.identity_key()).collect();
    assert_eq!(keys.len(), 1, "duplicates share an identity");
    let ids: std::collections::BTreeSet<_> = calls.iter().map(|c| c.call_id.clone()).collect();
    assert_eq!(ids.len(), 3, "call ids stay unique");
    assert_eq!(calls[0].call_id, "r0-c1");
}

#[test]
fn guard_deny_is_never_retried_and_has_no_effects() {
    let y = doc(
        "execution: {retry: {maxAttempts: 5}}\ntools:\n  - {name: d, guard: deny, latencyMs: 99, effects: [{kind: compute, quantity: '1', unit: vcpuSeconds}]}",
        &format!("  - tool: d\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].status, CallStatus::Denied);
    assert_eq!(calls[0].duration_ms, 0);
    assert!(calls[0].effects.is_empty());
    assert!(calls[0].response_hash.is_none());
}

#[test]
fn abort_fails_the_run() {
    let y = doc(
        "tools:\n  - {name: bad, failureRate: '1'}\n  - {name: after}",
        &format!("  - {{tool: bad, onFailure: abort}}\n  - tool: after\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let run = &trace.runs[0];
    assert_eq!(run.outcome.status, RunStatus::Failed);
    assert!(!run.outcome.task_completed);
    assert!(run.outcome.reason.as_deref().unwrap().contains("bad"));
    assert!(run.outcome.answer_hash.is_none());
    assert_eq!(
        tool_calls(&trace, 0).len(),
        1,
        "nothing runs after an abort"
    );
}

#[test]
fn continue_leaves_the_run_partial() {
    let y = doc(
        "tools:\n  - {name: bad, failureRate: '1'}\n  - {name: after}",
        &format!("  - {{tool: bad, onFailure: continue}}\n  - tool: after\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let run = &trace.runs[0];
    assert_eq!(run.outcome.status, RunStatus::Partial);
    assert!(run.outcome.task_completed);
    assert!(run.outcome.answer_hash.is_some());
    assert_eq!(tool_calls(&trace, 0).len(), 2);
}

#[test]
fn a_success_after_retries_leaves_the_run_completed() {
    let y = doc(
        "execution: {retry: {maxAttempts: 2}}\ntools:\n  - {name: t}\nfaults:\n  - {kind: error, tool: t, occurrence: 1}",
        &format!("  - tool: t\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(
        calls.iter().map(|c| c.status).collect::<Vec<_>>(),
        [CallStatus::Error, CallStatus::Success]
    );
    assert_eq!(trace.runs[0].outcome.status, RunStatus::Completed);
}

#[test]
fn faults_target_one_run_and_one_occurrence() {
    let y = doc(
        "execution: {runs: 3}\ntools:\n  - {name: t}\nfaults:\n  - {kind: timeout, tool: t, run: 1, occurrence: 2}",
        &format!("  - {{tool: t, repeat: 2}}\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    for run in 0..3 {
        let statuses: Vec<_> = tool_calls(&trace, run).iter().map(|c| c.status).collect();
        if run == 1 {
            assert_eq!(statuses, [CallStatus::Success, CallStatus::Timeout]);
        } else {
            assert_eq!(statuses, [CallStatus::Success, CallStatus::Success]);
        }
    }
}

#[test]
fn a_fault_beats_a_guard_deny() {
    let y = doc(
        "tools:\n  - {name: t, guard: deny}\nfaults:\n  - {kind: error, tool: t}",
        &format!("  - tool: t\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    assert_eq!(tool_calls(&trace, 0)[0].status, CallStatus::Error);
}

#[test]
fn faults_do_not_shift_later_randomness() {
    let base = "execution: {latencyJitterPercent: 50, seed: 9}\ntools:\n  - {name: t, latencyMs: 1000}\n  - {name: u, latencyMs: 1000}";
    let steps = format!("  - tool: t\n  - tool: u\n{FINAL}");
    let plain = simulate(&scenario(&doc(base, &steps))).unwrap();
    let faulted = simulate(&scenario(&doc(
        &format!("{base}\nfaults:\n  - {{kind: error, tool: t}}"),
        &steps,
    )))
    .unwrap();
    assert_eq!(
        tool_calls(&plain, 0)[1].duration_ms,
        tool_calls(&faulted, 0)[1].duration_ms
    );
}

#[test]
fn terminate_fault_stops_the_run() {
    let y = doc(
        "execution: {runs: 2}\ntools:\n  - {name: t}\nfaults:\n  - {kind: terminate, run: 1, afterStep: 1}",
        &format!("  - tool: t\n  - tool: t\n  - tool: t\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    assert_eq!(trace.runs[0].outcome.status, RunStatus::Completed);
    let run = &trace.runs[1];
    assert_eq!(run.outcome.status, RunStatus::Terminated);
    assert!(!run.outcome.task_completed);
    assert_eq!(
        run.outcome.reason.as_deref(),
        Some("terminated by injected fault after step 1")
    );
    assert_eq!(run.events.len(), 2);
}

#[test]
fn run_timeout_terminates() {
    let y = doc(
        "execution: {timeouts: {runMs: 250}}\ntools:\n  - {name: t, latencyMs: 100}",
        &format!("  - {{tool: t, repeat: 10}}\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let run = &trace.runs[0];
    assert_eq!(run.outcome.status, RunStatus::Terminated);
    assert!(!run.outcome.task_completed);
    assert!(run.outcome.reason.as_deref().unwrap().contains("runMs"));
    assert_eq!(run.events.len(), 3);
    assert_eq!(run.duration_ms, 300);
}

#[test]
fn model_calls_carry_usage_destination_and_a_stable_request_hash() {
    let y = "apiVersion: ballast.dev/v1alpha1\nkind: Scenario\nmetadata: {name: t}\nagent: {name: a, version: '1', prompt: hello}\nmodel: {provider: p, id: m, destination: {host: h, region: GB}}\nexecution: {runs: 2, seed: 5, latencyJitterPercent: 20}\nsteps:\n  - model: {inputTokens: 10, outputTokens: 2, cachedInputTokens: 4, latencyMs: 100}\n  - final: {taskCompleted: true}\n";
    let trace = simulate(&scenario(y)).unwrap();
    let models: Vec<_> = trace
        .runs
        .iter()
        .map(|r| match &r.events[0] {
            Event::ModelCall(m) => m.clone(),
            Event::ToolCall(_) => panic!("expected a model call"),
        })
        .collect();
    assert_eq!(models[0].usage.total(), 16);
    assert_eq!(models[0].destination.as_ref().unwrap().host, "h");
    assert_eq!(models[0].provider, "p");
    assert!(models[0].request_hash.is_some());
    assert_eq!(models[0].request_hash, models[1].request_hash);
    assert_eq!(trace.model.as_ref().unwrap().id, "m");
}

#[test]
fn hash_mode_stores_no_arguments() {
    let y = doc(
        "tools:\n  - {name: t}",
        &format!("  - {{tool: t, arguments: {{auth: 'Bearer abcdefghijklmnopqrstuv'}}}}\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let call = tool_calls(&trace, 0)[0];
    assert!(call.arguments.is_none());
    assert!(
        call.arguments_hash
            .as_deref()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(
        !serde_json::to_string(&trace)
            .unwrap()
            .contains("abcdefghijklmnopqrstuv")
    );
    assert_eq!(trace.redaction.mode, RedactionMode::Hash);
    assert_eq!(trace.redaction.values_redacted, 0);
}

#[test]
fn retain_mode_redacts_a_bearer_token() {
    let y = doc(
        "redaction: {mode: retain}\ntools:\n  - {name: t}",
        &format!(
            "  - {{tool: t, arguments: {{auth: 'Bearer abcdefghijklmnopqrstuv', q: 'status'}}}}\n{FINAL}"
        ),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let call = tool_calls(&trace, 0)[0];
    let kept = serde_json::to_string(call.arguments.as_ref().unwrap()).unwrap();
    assert!(!kept.contains("abcdefghijklmnopqrstuv"), "{kept}");
    assert!(kept.contains("[REDACTED:bearer-token]"), "{kept}");
    assert!(kept.contains("status"));
    assert_eq!(trace.redaction.mode, RedactionMode::Retain);
    assert_eq!(trace.redaction.values_redacted, 1);
    assert!(trace.redaction.rules_matched.contains("bearer-token"));
    // The digest is of the original arguments, so it matches hash mode.
    let hashed = simulate(&scenario(&y.replace("mode: retain", "mode: hash"))).unwrap();
    assert_eq!(
        call.arguments_hash,
        tool_calls(&hashed, 0)[0].arguments_hash
    );
}

#[test]
fn drop_mode_stores_no_digests() {
    let y = doc(
        "redaction: {mode: drop}\ntools:\n  - {name: t}",
        &format!("  - {{tool: t, arguments: {{a: 1}}}}\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let call = tool_calls(&trace, 0)[0];
    assert!(call.arguments_hash.is_none() && call.response_hash.is_none());
    assert!(trace.runs[0].outcome.answer_hash.is_none());
}

#[test]
fn effects_are_copied_with_simulated_basis() {
    let trace = simulate(&scenario(BASIC)).unwrap();
    let call = tool_calls(&trace, 0)
        .into_iter()
        .find(|c| c.tool == "get_service_health")
        .unwrap();
    assert_eq!(call.effects.len(), 1);
    assert_eq!(call.effects[0].basis, Basis::Simulated);
    assert_eq!(call.effects[0].quantity.to_string(), "0.000002");
    assert_eq!(call.response_bytes, Some(2048));
    assert_eq!(
        call.destination.as_ref().unwrap().region.as_deref(),
        Some("GB")
    );
    assert_eq!(call.resource.as_deref(), Some("service/checkout"));
}

#[test]
fn step_resource_overrides_the_tool_resource() {
    let y = doc(
        "tools:\n  - {name: t, resource: default/res}",
        &format!("  - {{tool: t, resource: override/res}}\n  - tool: t\n{FINAL}"),
    );
    let trace = simulate(&scenario(&y)).unwrap();
    let calls = tool_calls(&trace, 0);
    assert_eq!(calls[0].resource.as_deref(), Some("override/res"));
    assert_eq!(calls[1].resource.as_deref(), Some("default/res"));
}

#[test]
fn simulate_rejects_an_invalid_scenario_built_in_code() {
    let mut s = scenario(&doc(
        "tools:\n  - {name: t}",
        &format!("  - tool: t\n{FINAL}"),
    ));
    s.steps.pop();
    assert!(simulate(&s).is_err());
}
