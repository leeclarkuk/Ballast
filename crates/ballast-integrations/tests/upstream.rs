//! Adapters against real upstream output.
//!
//! The files in `fixtures/integrations/upstream/` are the unedited JSON that
//! Plimsoll, Bonded and Lift print for their own demonstrations (see the
//! README there for commits and commands). These tests pin what Ballast reads
//! from them, so an upstream format change shows up here.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ballast_core::evidence::Basis;
use ballast_integrations::{bonded, lift, plimsoll};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/../../fixtures/integrations/upstream/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[test]
fn plimsoll_triage_exceeds_its_intent_four_ways() {
    let i = plimsoll::import(&fixture("plimsoll-demo.json"), "payments/triage", "demo").unwrap();
    assert!(!i.within_intent);
    assert_eq!(i.grants.len(), 4, "{:#?}", i.grants);
    assert!(i.unresolved.is_empty());
    // Plimsoll's README: one Denied path to cluster-admin, three Excess.
    let cluster_admin = i
        .grants
        .iter()
        .find(|g| g.action.contains("cluster-admin"))
        .expect("the cluster-admin path");
    assert!(cluster_admin.privileged);
    assert_eq!(cluster_admin.target, "kubernetes");
    assert!(cluster_admin.resource.starts_with("reached via "));
    assert!(i.grants.iter().any(|g| g.target == "aws"));
    assert!(i.grants.iter().all(|g| g.basis == Basis::Potential));
    // Paths are kept verbatim, escalation hops included.
    assert!(i.grants.iter().any(|g| {
        g.path
            .as_deref()
            .is_some_and(|p| p.contains("⇒[create-workload in ops]"))
    }));
}

#[test]
fn plimsoll_triage_safe_is_within_intent_with_no_grants() {
    let i = plimsoll::import(
        &fixture("plimsoll-demo.json"),
        "Agent/payments/triage-safe",
        "demo",
    )
    .unwrap();
    assert!(i.within_intent);
    assert!(i.grants.is_empty());
}

#[test]
fn bonded_leaky_stack_has_three_egress_paths_out_of_gb() {
    let i = bonded::import(
        &fixture("bonded-demo.json"),
        Some("rag-leaky/uk-only"),
        "demo",
    )
    .unwrap();
    assert_eq!(i.flows.len(), 3, "{:#?}", i.flows);
    assert_eq!(i.unresolved, 0);
    assert!(i.flows.iter().all(|f| f.kind == "egress"));
    let mut regions: Vec<&str> = i.flows.iter().filter_map(|f| f.region.as_deref()).collect();
    regions.sort_unstable();
    // Bonded's README: the US twice (backup bucket, trace exporter) and IE (MSK).
    assert_eq!(regions, vec!["IE", "US", "US"]);
    assert!(i.flows.iter().any(|f| f.destination == "api.honeycomb.io"));
}

#[test]
fn bonded_london_stack_stays_inside() {
    let i = bonded::import(
        &fixture("bonded-demo.json"),
        Some("DataBoundary/rag-london/uk-only"),
        "demo",
    )
    .unwrap();
    assert!(i.flows.is_empty());
}

#[test]
fn bonded_needs_a_boundary_when_the_report_has_several() {
    let e = bonded::import(&fixture("bonded-demo.json"), None, "demo").unwrap_err();
    assert!(e.to_string().contains("rag-leaky"), "{e}");
}

#[test]
fn lift_finds_the_developer_is_effectively_cluster_admin() {
    let i = lift::import(&fixture("lift-e2e.json"), "User/lift-e2e-dev", "demo").unwrap();
    assert_eq!(i.grants.len(), 1, "{:#?}", i.grants);
    let g = &i.grants[0];
    assert_eq!(g.target, "kubernetes");
    assert_eq!(g.action, "LIFT-001");
    assert!(g.privileged, "critical and escalated");
    assert!(g.path.as_deref().is_some_and(|p| p.contains("impersonate")));
}

#[test]
fn lift_deployer_finding_is_imported() {
    let i = lift::import(
        &fixture("lift-e2e.json"),
        "ServiceAccount/lift-e2e/deployer",
        "demo",
    )
    .unwrap();
    assert_eq!(i.grants.len(), 1);
    assert!(i.grants[0].privileged);
}

#[test]
fn real_openai_instrumentation_spans_import_as_observed_runs() {
    use ballast_core::trace::{CallStatus, Event, Origin, RunStatus};
    use ballast_integrations::otel::{self, OtelOptions};

    let t = otel::import(
        &fixture("otel-openai-v2.json"),
        &OtelOptions {
            scenario: "incident-investigation".into(),
            ..OtelOptions::default()
        },
    )
    .unwrap();
    t.validate("otel-openai-v2.json").unwrap();
    assert_eq!(t.metadata.origin, Origin::Imported);
    // Identity comes from the spans: gen_ai.agent.name and .version.
    assert_eq!(t.agent.name, "incident-investigator");
    assert_eq!(t.agent.version, "3.0.0");
    // The instrumentation sets the deprecated gen_ai.system; it is accepted.
    let model = t.model.as_ref().unwrap();
    assert_eq!(model.provider, "openai");
    assert_eq!(model.id, "gpt-test-2026-01-01");

    assert_eq!(t.runs.len(), 2);
    assert_eq!(t.runs[0].outcome.status, RunStatus::Completed);
    // The second run's tool call failed, so the run is partial.
    assert_eq!(t.runs[1].outcome.status, RunStatus::Partial);
    assert!(t.runs.iter().all(|r| r.outcome.task_completed));

    let calls: Vec<_> = t.runs[0]
        .events
        .iter()
        .filter_map(|e| match e {
            Event::ModelCall(m) => Some(m),
            Event::ToolCall(_) => None,
        })
        .collect();
    assert_eq!(calls.len(), 2);
    // No cache_read attribute is emitted, so nothing is taken off the input.
    assert_eq!(calls[1].usage.input_tokens, 1800);
    assert_eq!(calls[1].usage.cached_input_tokens, 0);
    assert!(calls.iter().all(|m| m.basis == Basis::Observed));
    assert!(t.runs[1].events.iter().any(|e| matches!(
        e,
        Event::ToolCall(tc) if tc.status == CallStatus::Error
    )));

    // What GenAI spans cannot say is listed, never guessed.
    for gap in [
        "call.attempt",
        "modelCall.destination",
        "toolCall.operation",
        "destination.region",
    ] {
        assert!(t.completeness.missing.contains(gap), "{gap}");
    }
    assert!(!t.completeness.missing.contains("modelCall.usage"));
}
