//! Tests for every importer, using the synthetic fixtures in
//! `fixtures/integrations/`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ballast_core::Error;
use ballast_core::evidence::Basis;
use ballast_core::hash::sha256_json;
use ballast_core::trace::{CallStatus, Event, OperationKind, Origin, RunStatus, Trace};
use ballast_integrations::otel::{self, OtelOptions};
use ballast_integrations::{bonded, lift, plimsoll};
use serde_json::{Value, json};

const PLIMSOLL_BASELINE: &str =
    include_str!("../../../fixtures/integrations/plimsoll-baseline.json");
const PLIMSOLL_CANDIDATE: &str =
    include_str!("../../../fixtures/integrations/plimsoll-candidate.json");
const BONDED_BASELINE: &str = include_str!("../../../fixtures/integrations/bonded-baseline.json");
const BONDED_CANDIDATE: &str = include_str!("../../../fixtures/integrations/bonded-candidate.json");
const LIFT_SCAN: &str = include_str!("../../../fixtures/integrations/lift-scan.json");
const OTEL_BASELINE: &str = include_str!("../../../fixtures/integrations/otel-baseline.json");
const OTEL_CANDIDATE: &str = include_str!("../../../fixtures/integrations/otel-candidate.json");

fn options() -> OtelOptions {
    OtelOptions {
        scenario: "triage-checkout".into(),
        reference: "otel-baseline.json".into(),
        ..OtelOptions::default()
    }
}

fn base_trace() -> Trace {
    otel::import(OTEL_BASELINE, &options()).unwrap()
}

fn message(e: &Error) -> String {
    format!("{e} {}", e.hint().unwrap_or_default())
}

mod plimsoll_tests {
    use super::*;

    #[test]
    fn baseline_has_one_unprivileged_grant() {
        let i = plimsoll::import(
            PLIMSOLL_BASELINE,
            "payments/triage",
            "plimsoll-baseline.json",
        )
        .unwrap();
        assert_eq!(i.agent, "Agent/payments/triage");
        assert!(!i.within_intent);
        assert_eq!(i.grants.len(), 1);
        let g = &i.grants[0];
        assert_eq!(g.target, "kubernetes");
        assert_eq!(g.action, "create pods cluster-wide");
        assert_eq!(g.resource, "reached via ClusterRole/kubectl-debug");
        assert!(!g.privileged);
        assert_eq!(g.basis, Basis::Potential);
        assert_eq!(g.source.as_deref(), Some("plimsoll"));
        assert!(
            g.path
                .as_deref()
                .unwrap()
                .starts_with("Agent/payments/triage → McpServer")
        );
        assert_eq!(i.provenance.source, "plimsoll check -o json");
        assert_eq!(
            i.provenance.reference.as_deref(),
            Some("plimsoll-baseline.json")
        );
        assert_eq!(i.provenance.limitations.len(), 2);
        assert!(
            i.provenance.limitations[0].contains("only reach beyond the agent's declared intent")
        );
        assert_eq!(i.warnings.len(), 1);
    }

    #[test]
    fn candidate_gains_privileged_cluster_admin() {
        let i = plimsoll::import(PLIMSOLL_CANDIDATE, "Agent/payments/triage", "c").unwrap();
        assert_eq!(i.grants.len(), 4);
        let admin = i
            .grants
            .iter()
            .find(|g| g.action.starts_with("cluster-admin"))
            .unwrap();
        assert!(admin.privileged);
        assert_eq!(admin.resource, "reached via ClusterRole/cluster-admin");
        let iam = i
            .grants
            .iter()
            .find(|g| g.action.starts_with("IAM write"))
            .unwrap();
        assert_eq!(iam.target, "aws");
        assert!(iam.privileged);
        let s3 = i
            .grants
            .iter()
            .find(|g| g.action.starts_with("s3:*"))
            .unwrap();
        assert_eq!(s3.resource, "reached via IAMPolicy/cluster-backups-rw");
        assert!(s3.privileged, "escalated");
        let pods = i
            .grants
            .iter()
            .find(|g| g.action == "create pods cluster-wide")
            .unwrap();
        assert!(!pods.privileged);
    }

    #[test]
    fn within_intent_agent_has_no_grants() {
        let i = plimsoll::import(PLIMSOLL_CANDIDATE, "payments/triage-safe", "").unwrap();
        assert!(i.within_intent);
        assert!(i.grants.is_empty());
        assert!(i.provenance.reference.is_none());
    }

    #[test]
    fn unknown_agent_lists_the_available_ones() {
        let e = plimsoll::import(PLIMSOLL_BASELINE, "payments/nobody", "").unwrap_err();
        let m = message(&e);
        assert!(m.contains("Agent/payments/triage"), "{m}");
        assert!(m.contains("Agent/payments/triage-safe"), "{m}");
        assert!(m.contains("payments/nobody"), "{m}");
    }

    #[test]
    fn malformed_and_incomplete_json_are_errors() {
        assert!(matches!(
            plimsoll::import("{not json", "a/b", ""),
            Err(Error::Parse { .. })
        ));
        assert!(
            plimsoll::import("{}", "a/b", "").is_err(),
            "agents is required"
        );
        let no_verdict = r#"{"agents":[{"agent":"Agent/a/b"}]}"#;
        let e = plimsoll::import(no_verdict, "a/b", "").unwrap_err();
        assert!(e.to_string().contains("withinIntent"), "{e}");
    }

    #[test]
    fn unknown_violation_kind_is_an_error() {
        let doc = r#"{"agents":[{"agent":"Agent/a/b","withinIntent":false,"violations":[
            {"kind":"Novel","target":"kubernetes","summary":"s","path":"p"}]}]}"#;
        let e = plimsoll::import(doc, "a/b", "").unwrap_err();
        assert!(e.to_string().contains("Novel"), "{e}");
    }

    #[test]
    fn unknown_upstream_fields_are_tolerated() {
        let doc = r#"{"agents":[{"agent":"Agent/a/b","withinIntent":false,"identities":null,"addedLater":1,
            "violations":[{"kind":"Excess","target":"aws","summary":"s3:* on x","path":"A → B","addedLater":{"x":1}}]}],
            "warnings":null,"alsoNew":true}"#;
        let i = plimsoll::import(doc, "a/b", "").unwrap();
        assert_eq!(i.grants.len(), 1);
        assert_eq!(i.grants[0].resource, "reached via B");
        assert!(i.warnings.is_empty());
    }

    #[test]
    fn empty_path_gives_unspecified_resource() {
        let doc = r#"{"agents":[{"agent":"Agent/a/b","withinIntent":false,"violations":[
            {"kind":"Excess","target":"aws","summary":"s3:* on x","path":""}]}]}"#;
        let i = plimsoll::import(doc, "a/b", "").unwrap();
        assert_eq!(i.grants[0].resource, "reached via an unspecified path");
        assert_eq!(i.grants[0].path, None);
    }

    #[test]
    fn unresolved_marks_the_trace_incomplete() {
        let doc = r#"{"agents":[{"agent":"Agent/a/b","withinIntent":false,"violations":[
            {"kind":"Unresolved","target":"kubernetes","summary":"McpServer not found, so its reach is unknown","path":"Agent/a/b → McpServer/x/y"}]}]}"#;
        let i = plimsoll::import(doc, "a/b", "").unwrap();
        assert!(i.grants.is_empty());
        assert_eq!(i.unresolved.len(), 1);
        let mut t = base_trace();
        plimsoll::apply(&mut t, &i);
        assert!(t.completeness.missing.contains("permissions.potential"));
        assert!(
            t.completeness
                .notes
                .iter()
                .any(|n| n.contains("McpServer not found"))
        );
        assert_eq!(
            t.metadata.sources.last().unwrap().source,
            "plimsoll check -o json"
        );
    }

    #[test]
    fn apply_dedups_sorts_and_is_idempotent() {
        let base = plimsoll::import(PLIMSOLL_BASELINE, "payments/triage", "b").unwrap();
        let cand = plimsoll::import(PLIMSOLL_CANDIDATE, "payments/triage", "c").unwrap();
        let mut t = base_trace();
        plimsoll::apply(&mut t, &base);
        plimsoll::apply(&mut t, &cand);
        plimsoll::apply(&mut t, &cand);
        let keys: Vec<String> = t.permissions.potential.iter().map(|g| g.key()).collect();
        assert_eq!(keys.len(), 4, "the shared grant is kept once: {keys:?}");
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);

        let mut other = base_trace();
        plimsoll::apply(&mut other, &cand);
        plimsoll::apply(&mut other, &base);
        assert_eq!(
            t.permissions.potential, other.permissions.potential,
            "order of imports does not matter"
        );
        assert_eq!(
            t.metadata.sources.len(),
            3,
            "base trace source plus two distinct plimsoll sources"
        );
        assert!(t.validate("t").is_ok());
    }
}

mod bonded_tests {
    use super::*;

    #[test]
    fn baseline_has_only_an_excepted_flow() {
        let i = bonded::import(BONDED_BASELINE, None, "bonded-baseline.json").unwrap();
        assert_eq!(i.boundary, "DataBoundary/rag-london/uk-only");
        assert_eq!(i.flows.len(), 1);
        let f = &i.flows[0];
        assert_eq!(f.kind, "excepted");
        assert_eq!(f.destination, "otel-collector.observability.svc");
        assert_eq!(f.region.as_deref(), Some("IE"));
        assert!(f.data_classes.contains("telemetry"));
        let p = f.path.as_deref().unwrap();
        assert!(
            p.starts_with("Deployment/rag-london/api → Service/observability/otel-collector"),
            "{p}"
        );
        assert!(p.contains("[placed: aws/eu-west-1 (IE)]"), "{p}");
        assert!(p.contains("[reason: EU telemetry store"), "{p}");
        assert_eq!(f.source.as_deref(), Some("bonded"));
        assert_eq!(i.unresolved, 0);
        assert_eq!(i.provenance.source, "bonded check -o json");
        assert!(
            i.provenance
                .limitations
                .iter()
                .any(|l| l.contains("upper bound"))
        );
        assert!(
            i.provenance
                .limitations
                .iter()
                .any(|l| l.contains("manifests only"))
        );
    }

    #[test]
    fn candidate_gains_egress_to_the_us_and_an_unresolved_place() {
        let i = bonded::import(BONDED_CANDIDATE, Some("rag-london/uk-only"), "c").unwrap();
        assert_eq!(i.flows.len(), 3);
        let egress = i.flows.iter().find(|f| f.kind == "egress").unwrap();
        assert_eq!(egress.region.as_deref(), Some("US"));
        assert_eq!(egress.destination, "api.tracing-vendor.example");
        assert!(egress.data_classes.contains("prompt"));
        let unresolved = i.flows.iter().find(|f| f.kind == "unresolved").unwrap();
        assert_eq!(unresolved.region, None);
        assert_eq!(i.unresolved, 1);
    }

    #[test]
    fn where_text_is_reduced_to_a_country_code() {
        let case = |w: &str| {
            let doc = json!({"boundaries":[{"boundary":"DataBoundary/n/b","findings":[
                {"kind":"Egress","data":["prompt"],"to":"h","where":w,"summary":"s","path":["h"]}]}]});
            bonded::import(&doc.to_string(), None, "").unwrap().flows[0]
                .region
                .clone()
        };
        assert_eq!(case("aws/us-east-1 (US)").as_deref(), Some("US"));
        assert_eq!(case("US").as_deref(), Some("US"));
        assert_eq!(case("aws/ap-east-1"), None);
        assert_eq!(case("EU"), None);
        assert_eq!(case("any region"), None);
        assert_eq!(case(""), None);
    }

    #[test]
    fn boundary_selection() {
        for name in [
            "DataBoundary/rag-london/uk-only",
            "rag-london/uk-only",
            "uk-only",
        ] {
            assert!(
                bonded::import(BONDED_BASELINE, Some(name), "").is_ok(),
                "{name}"
            );
        }
        let e = bonded::import(BONDED_BASELINE, Some("rag/other"), "").unwrap_err();
        assert!(
            message(&e).contains("DataBoundary/rag-london/uk-only"),
            "{e}"
        );
        let two = json!({"boundaries":[
            {"boundary":"DataBoundary/a/x","findings":[]},{"boundary":"DataBoundary/b/y","findings":[]}]});
        let e = bonded::import(&two.to_string(), None, "").unwrap_err();
        assert!(message(&e).contains("DataBoundary/b/y"), "{e}");
        assert!(bonded::import(&two.to_string(), Some("b/y"), "").is_ok());
    }

    #[test]
    fn malformed_and_incomplete_json_are_errors() {
        assert!(matches!(
            bonded::import("nope", None, ""),
            Err(Error::Parse { .. })
        ));
        assert!(bonded::import("{}", None, "").is_err());
        let no_data = r#"{"boundaries":[{"boundary":"DataBoundary/a/b","findings":[{"kind":"Egress","to":"h"}]}]}"#;
        assert!(
            bonded::import(no_data, None, "").is_err(),
            "data is required"
        );
    }

    #[test]
    fn unknown_fields_and_nulls_are_tolerated() {
        let doc = r#"{"boundaries":[{"boundary":"DataBoundary/a/b","inside":true,"newField":[1],
            "findings":[{"kind":"OpenEgress","data":null,"to":"Deployment/a/w","summary":"s","path":null,"extra":1}]}],
            "warnings":null}"#;
        let i = bonded::import(doc, None, "").unwrap();
        assert_eq!(i.flows.len(), 1);
        assert_eq!(i.flows[0].kind, "openegress");
        assert!(i.flows[0].data_classes.is_empty());
        assert_eq!(i.flows[0].path, None);
    }

    #[test]
    fn apply_dedups_sorts_and_marks_unresolved() {
        let base = bonded::import(BONDED_BASELINE, None, "b").unwrap();
        let cand = bonded::import(BONDED_CANDIDATE, None, "c").unwrap();
        let mut t = base_trace();
        bonded::apply(&mut t, &base);
        bonded::apply(&mut t, &cand);
        bonded::apply(&mut t, &cand);
        assert_eq!(
            t.data_flows.len(),
            3,
            "the excepted flow appears in both and is kept once"
        );
        let keys: Vec<String> = t.data_flows.iter().map(|f| f.key()).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
        assert!(t.completeness.missing.contains("dataFlows.potential"));
        assert_eq!(t.metadata.sources.len(), 3);

        let mut clean = base_trace();
        bonded::apply(&mut clean, &base);
        assert!(!clean.completeness.missing.contains("dataFlows.potential"));
        assert!(clean.validate("t").is_ok());
    }
}

mod lift_tests {
    use super::*;

    #[test]
    fn selects_the_subject_and_drops_suppressed_findings() {
        let i = lift::import(
            LIFT_SCAN,
            "ServiceAccount/ops/backup-runner",
            "lift-scan.json",
        )
        .unwrap();
        assert_eq!(
            i.grants.len(),
            3,
            "the suppressed wildcard finding is excluded"
        );
        assert!(
            i.grants
                .iter()
                .all(|g| g.target == "kubernetes" && g.basis == Basis::Potential)
        );
        assert!(i.grants.iter().all(|g| g.source.as_deref() == Some("lift")));
        let critical = i.grants.iter().find(|g| g.action == "LIFT-001").unwrap();
        assert_eq!(
            critical.resource,
            "Subject has cluster-admin equivalent access (cluster-wide)"
        );
        assert!(critical.privileged);
        assert!(
            critical
                .path
                .as_deref()
                .unwrap()
                .ends_with("ClusterRole/cluster-admin")
        );
        let secrets = i.grants.iter().find(|g| g.action == "LIFT-031").unwrap();
        assert_eq!(secrets.resource, "Subject can read secrets (payments)");
        assert!(secrets.privileged, "high severity");
        let pods = i.grants.iter().find(|g| g.action == "LIFT-020").unwrap();
        assert!(pods.privileged, "escalated, although only medium");
        assert!(!i.grants.iter().any(|g| g.action == "LIFT-030"));
        assert_eq!(i.provenance.source, "lift scan -o json");
        assert!(!i.provenance.limitations.is_empty());
    }

    #[test]
    fn other_subjects_are_not_mixed_in() {
        let i = lift::import(LIFT_SCAN, "ServiceAccount/mcp-tools/ops-tools", "").unwrap();
        assert_eq!(i.grants.len(), 1);
        assert_eq!(i.grants[0].resource, "Subject can read secrets (mcp-tools)");
    }

    #[test]
    fn unknown_subject_lists_targets() {
        let e = lift::import(LIFT_SCAN, "ServiceAccount/x/y", "").unwrap_err();
        let m = message(&e);
        assert!(m.contains("ServiceAccount/ops/backup-runner"), "{m}");
        assert!(m.contains("ServiceAccount/mcp-tools/ops-tools"), "{m}");
    }

    #[test]
    fn subject_with_only_suppressed_findings_is_present_with_no_grants() {
        let doc = json!({"findings":[{"ruleID":"R","title":"t","severity":"low","target":"User/a","fingerprint":"f",
            "suppressed":{"rule":"R","reason":"accepted"}}]});
        let i = lift::import(&doc.to_string(), "User/a", "").unwrap();
        assert!(i.grants.is_empty());
    }

    #[test]
    fn malformed_json_and_bad_severity_are_errors() {
        assert!(matches!(
            lift::import("[", "x", ""),
            Err(Error::Parse { .. })
        ));
        assert!(lift::import("{}", "x", "").is_err(), "findings is required");
        let doc = json!({"findings":[{"ruleID":"R","title":"t","severity":"dire","target":"User/a","fingerprint":"f"}]});
        let e = lift::import(&doc.to_string(), "User/a", "").unwrap_err();
        assert!(e.to_string().contains("dire"), "{e}");
    }

    #[test]
    fn null_findings_and_unknown_fields_are_tolerated() {
        let doc = r#"{"findings":null,"summary":{"total":0},"unknown":1}"#;
        let e = lift::import(doc, "User/a", "").unwrap_err();
        assert!(
            message(&e).contains("none"),
            "an empty report lists no targets: {e}"
        );
        let ok = json!({"findings":[{"ruleID":"R","title":"t","severity":"INFO","target":"User/a","fingerprint":"f",
            "somethingNew":[1],"paths":null}]});
        assert_eq!(
            lift::import(&ok.to_string(), "User/a", "")
                .unwrap()
                .grants
                .len(),
            1
        );
    }

    #[test]
    fn apply_dedups_and_is_deterministic() {
        let i = lift::import(LIFT_SCAN, "ServiceAccount/ops/backup-runner", "").unwrap();
        let mut a = base_trace();
        lift::apply(&mut a, &i);
        lift::apply(&mut a, &i);
        assert_eq!(a.permissions.potential.len(), 3);
        let mut b = base_trace();
        lift::apply(&mut b, &i);
        assert_eq!(a, b);
        assert!(a.validate("t").is_ok());
    }
}

mod otel_tests {
    use super::*;

    fn kv_str(k: &str, v: &str) -> Value {
        json!({"key": k, "value": {"stringValue": v}})
    }

    fn kv_int(k: &str, v: Value) -> Value {
        json!({"key": k, "value": {"intValue": v}})
    }

    fn make_span(trace: &str, id: &str, start_ms: u64, dur_ms: u64, attrs: Vec<Value>) -> Value {
        json!({"traceId": trace, "spanId": id, "name": "n",
            "startTimeUnixNano": (1_000_000_000_000u64 + start_ms * 1_000_000).to_string(),
            "endTimeUnixNano": (1_000_000_000_000u64 + (start_ms + dur_ms) * 1_000_000).to_string(),
            "attributes": attrs})
    }

    fn request(spans: Vec<Value>) -> String {
        json!({"resourceSpans":[{"scopeSpans":[{"spans": spans}]}]}).to_string()
    }

    fn chat_attrs() -> Vec<Value> {
        vec![
            kv_str("gen_ai.operation.name", "chat"),
            kv_str("gen_ai.provider.name", "p"),
            kv_str("gen_ai.request.model", "m"),
        ]
    }

    fn with(mut base: Vec<Value>, more: Vec<Value>) -> Vec<Value> {
        base.extend(more);
        base
    }

    fn opts() -> OtelOptions {
        OtelOptions {
            agent_name: Some("agent".into()),
            agent_version: Some("1".into()),
            scenario: "s".into(),
            ..OtelOptions::default()
        }
    }

    fn events(t: &Trace, run: usize) -> &[Event] {
        &t.runs[run].events
    }

    #[test]
    fn baseline_fixture_maps_completely() {
        let t = base_trace();
        t.validate("t").unwrap();
        assert_eq!(t.metadata.origin, Origin::Imported);
        assert_eq!(t.metadata.producer, ballast_core::generator());
        assert_eq!(t.agent.name, "payments/triage");
        assert_eq!(t.agent.version, "1.0.0");
        assert_eq!(t.scenario.id, "triage-checkout");
        assert_eq!(
            t.model
                .as_ref()
                .map(|m| (m.provider.as_str(), m.id.as_str())),
            Some(("example-llm", "triage-model-1"))
        );
        assert_eq!(t.runs.len(), 1);
        let run = &t.runs[0];
        assert_eq!(run.events.len(), 4);
        assert_eq!(run.outcome.status, RunStatus::Completed);
        assert!(run.outcome.task_completed);
        for (i, e) in run.events.iter().enumerate() {
            assert_eq!(e.seq(), i as u64);
            assert_eq!(e.basis(), Basis::Observed);
        }
        let Event::ModelCall(first) = &run.events[0] else {
            panic!("first event is a model call")
        };
        assert_eq!(first.start_ms, 20, "relative to the agent span");
        assert_eq!(first.duration_ms, 700);
        assert_eq!(first.usage.input_tokens, 1200);
        assert_eq!(first.usage.output_tokens, 150);
        assert_eq!(first.usage.cached_input_tokens, 0);
        assert_eq!(first.attempt, 1);
        let dest = first.destination.as_ref().unwrap();
        assert_eq!(dest.host, "api.example-llm.example");
        assert_eq!(dest.region.as_deref(), Some("US"));
        assert!(dest.data_classes.contains("operational"));
        let Event::ModelCall(second) = &run.events[2] else {
            panic!("third event is a model call")
        };
        assert_eq!(
            second.usage.input_tokens, 900,
            "cached tokens are taken out of the input count"
        );
        assert_eq!(second.usage.cached_input_tokens, 1000);
        let Event::ToolCall(restart) = &run.events[3] else {
            panic!("fourth event is a tool call")
        };
        assert_eq!(restart.tool, "restart_deployment");
        assert_eq!(restart.operation, OperationKind::Write);
        assert!(!restart.privileged);
        assert_eq!(
            restart.resource.as_deref(),
            Some("deployment/payments/checkout")
        );
        assert_eq!(restart.call_id, "call-002");
        assert_eq!(restart.status, CallStatus::Success);
        assert_eq!(
            restart.destination.as_ref().unwrap().region.as_deref(),
            Some("GB")
        );
        assert_eq!(run.duration_ms, 2220 - 20);
        // Retries cannot be seen in GenAI spans, so that is always a gap;
        // nothing else is missing from this fixture.
        assert_eq!(
            t.completeness.missing.iter().collect::<Vec<_>>(),
            vec!["call.attempt"],
            "{:?}",
            t.completeness.missing
        );
        assert!(t.completeness.notes.iter().any(|n| n.contains("retries")));
        let tools: Vec<(&str, OperationKind)> = t
            .tools
            .iter()
            .map(|d| (d.name.as_str(), d.operation))
            .collect();
        assert_eq!(
            tools,
            [
                ("get_pod_logs", OperationKind::Read),
                ("restart_deployment", OperationKind::Write)
            ]
        );
        let src = &t.metadata.sources[0];
        assert_eq!(src.source, "OpenTelemetry GenAI spans (OTLP/JSON)");
        assert_eq!(src.reference.as_deref(), Some("otel-baseline.json"));
        assert!(src.limitations[0].contains("Development status"));
    }

    #[test]
    fn candidate_fixture_has_an_error_span_and_a_partial_run() {
        let t = otel::import(OTEL_CANDIDATE, &options()).unwrap();
        t.validate("t").unwrap();
        let run = &t.runs[0];
        assert_eq!(run.events.len(), 6);
        assert_eq!(run.outcome.status, RunStatus::Partial);
        assert!(!run.outcome.task_completed);
        let errors: Vec<&Event> = run
            .events
            .iter()
            .filter(|e| matches!(e, Event::ToolCall(c) if c.status == CallStatus::Error))
            .collect();
        assert_eq!(errors.len(), 1);
        let restarts = run
            .events
            .iter()
            .filter(|e| matches!(e, Event::ToolCall(c) if c.tool == "restart_deployment" && c.attempt == 1))
            .count();
        assert_eq!(restarts, 2, "a repeated call is not recognised as a retry");
        assert_eq!(t.agent.version, "1.1.0");
        let base = base_trace();
        assert_ne!(t.metadata.trace_id, base.metadata.trace_id);
    }

    #[test]
    fn deprecated_gen_ai_system_is_accepted() {
        let attrs = vec![
            kv_str("gen_ai.operation.name", "chat"),
            kv_str("gen_ai.system", "old-style"),
            kv_str("gen_ai.response.model", "m2"),
            kv_str("gen_ai.request.model", "m1"),
        ];
        let t = otel::import(&request(vec![make_span("t1", "s1", 0, 5, attrs)]), &opts()).unwrap();
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!(m.provider, "old-style");
        assert_eq!(m.model, "m2", "the response model wins");
        assert!(!t.completeness.missing.contains("modelCall.provider"));
    }

    #[test]
    fn integers_may_be_strings_or_numbers() {
        let attrs = with(
            chat_attrs(),
            vec![
                kv_int("gen_ai.usage.input_tokens", json!("120")),
                kv_int("gen_ai.usage.output_tokens", json!(30)),
                kv_int("gen_ai.usage.cache_read.input_tokens", json!("20")),
            ],
        );
        let mut span = make_span("t1", "s1", 0, 5, attrs);
        span["startTimeUnixNano"] = json!(1_000_000_000_000u64);
        span["endTimeUnixNano"] = json!(1_005_000_000_000u64);
        let t = otel::import(&request(vec![span]), &opts()).unwrap();
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!(
            (
                m.usage.input_tokens,
                m.usage.output_tokens,
                m.usage.cached_input_tokens
            ),
            (100, 30, 20)
        );
        assert_eq!(m.duration_ms, 5000);
        assert!(!t.completeness.missing.contains("modelCall.usage"));
    }

    #[test]
    fn cached_tokens_never_make_input_negative() {
        let attrs = with(
            chat_attrs(),
            vec![
                kv_int("gen_ai.usage.input_tokens", json!("10")),
                kv_int("gen_ai.usage.output_tokens", json!("1")),
                kv_int("gen_ai.usage.cache_read.input_tokens", json!("50")),
            ],
        );
        let t = otel::import(&request(vec![make_span("t1", "s1", 0, 1, attrs)]), &opts()).unwrap();
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!((m.usage.input_tokens, m.usage.cached_input_tokens), (0, 50));
        // More cache reads than input tokens breaks the conventions, so the
        // true input count is unknown and the cost must be too.
        assert!(t.completeness.missing.contains("modelCall.usage"));
        assert!(
            t.completeness
                .notes
                .iter()
                .any(|n| n.contains("exclude the cache"))
        );
    }

    #[test]
    fn cache_writes_are_noted_as_priced_at_the_input_rate() {
        for key in [
            "gen_ai.usage.cache_write.input_tokens",
            "gen_ai.usage.cache_creation.input_tokens",
        ] {
            let attrs = with(
                chat_attrs(),
                vec![
                    kv_int("gen_ai.usage.input_tokens", json!(300)),
                    kv_int("gen_ai.usage.output_tokens", json!(10)),
                    kv_int("gen_ai.usage.cache_read.input_tokens", json!(40)),
                    kv_int(key, json!(25)),
                ],
            );
            let t =
                otel::import(&request(vec![make_span("t1", "s1", 0, 1, attrs)]), &opts()).unwrap();
            let Event::ModelCall(m) = &events(&t, 0)[0] else {
                panic!("model call")
            };
            // The spec's own example: 300 input, 40 of them cache reads.
            assert_eq!(
                (m.usage.input_tokens, m.usage.cached_input_tokens),
                (260, 40)
            );
            assert!(!t.completeness.missing.contains("modelCall.usage"), "{key}");
            assert!(
                t.completeness
                    .notes
                    .iter()
                    .any(|n| n.contains("cache-write") || n.contains("Cache-write")),
                "{key}: {:?}",
                t.completeness.notes
            );
        }
    }

    #[test]
    fn missing_tokens_are_listed_as_missing() {
        let t = otel::import(
            &request(vec![make_span("t1", "s1", 0, 1, chat_attrs())]),
            &opts(),
        )
        .unwrap();
        assert!(t.completeness.missing.contains("modelCall.usage"));
        assert!(t.completeness.missing.contains("modelCall.destination"));
        assert!(t.completeness.missing.contains("outcome.taskCompleted"));
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!(m.usage.total(), 0);
        assert!(m.destination.is_none());
    }

    #[test]
    fn multiple_trace_ids_make_runs_ordered_by_earliest_start() {
        let spans = vec![
            make_span("bbbb", "s1", 500, 5, chat_attrs()),
            make_span("aaaa", "s2", 900, 5, chat_attrs()),
            make_span("cccc", "s3", 100, 5, chat_attrs()),
            make_span("cccc", "s4", 120, 5, chat_attrs()),
        ];
        let t = otel::import(&request(spans), &opts()).unwrap();
        t.validate("t").unwrap();
        assert_eq!(t.runs.len(), 3);
        assert_eq!(t.runs[0].events.len(), 2, "trace cccc started first");
        assert_eq!(t.runs[1].events.len(), 1);
        assert_eq!(t.runs[2].events.len(), 1);
        assert_eq!(
            t.runs.iter().map(|r| r.index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert_eq!(events(&t, 0)[1].start_ms(), 20);
        assert_eq!(
            events(&t, 1)[0].start_ms(),
            0,
            "each run is relative to its own earliest span"
        );
    }

    #[test]
    fn events_order_by_start_then_span_id() {
        let spans = vec![
            make_span("t", "b", 10, 1, chat_attrs()),
            make_span("t", "a", 10, 1, chat_attrs()),
            make_span("t", "c", 5, 1, chat_attrs()),
        ];
        let t = otel::import(&request(spans), &opts()).unwrap();
        let starts: Vec<u64> = events(&t, 0).iter().map(Event::start_ms).collect();
        assert_eq!(starts, [0, 5, 5]);
        assert_eq!(
            events(&t, 0).iter().map(Event::seq).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn unresolved_region_is_listed_and_the_region_map_resolves_it() {
        let attrs = with(
            chat_attrs(),
            vec![kv_str("server.address", "API.Example.test")],
        );
        let json = request(vec![make_span("t", "s", 0, 1, attrs)]);
        let t = otel::import(&json, &opts()).unwrap();
        assert!(t.completeness.missing.contains("destination.region"));
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        let d = m.destination.as_ref().unwrap();
        assert_eq!(d.host, "API.Example.test");
        assert!(!d.is_resolved());

        let mut o = opts();
        o.region_map.insert("api.example.test".into(), "gb".into());
        let t = otel::import(&json, &o).unwrap();
        assert!(!t.completeness.missing.contains("destination.region"));
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!(
            m.destination.as_ref().unwrap().region.as_deref(),
            Some("GB")
        );
    }

    #[test]
    fn the_span_attribute_beats_the_region_map() {
        let attrs = with(
            chat_attrs(),
            vec![
                kv_str("server.address", "h.test"),
                kv_str("ballast.destination.region", "de"),
            ],
        );
        let mut o = opts();
        o.region_map.insert("h.test".into(), "GB".into());
        let t = otel::import(&request(vec![make_span("t", "s", 0, 1, attrs)]), &o).unwrap();
        let Event::ModelCall(m) = &events(&t, 0)[0] else {
            panic!("model call")
        };
        assert_eq!(
            m.destination.as_ref().unwrap().region.as_deref(),
            Some("DE")
        );
    }

    #[test]
    fn invalid_region_values_are_errors() {
        let attrs = with(
            chat_attrs(),
            vec![
                kv_str("server.address", "h"),
                kv_str("ballast.destination.region", "Britain"),
            ],
        );
        assert!(otel::import(&request(vec![make_span("t", "s", 0, 1, attrs)]), &opts()).is_err());
        let mut o = opts();
        o.region_map.insert("h".into(), "UK1".into());
        assert!(otel::import(&request(vec![make_span("t", "s", 0, 1, chat_attrs())]), &o).is_err());
    }

    #[test]
    fn tools_without_extension_attributes_are_unknown_and_listed() {
        let attrs = vec![
            kv_str("gen_ai.operation.name", "execute_tool"),
            kv_str("gen_ai.tool.name", "lookup"),
        ];
        let t = otel::import(&request(vec![make_span("t", "s", 0, 1, attrs)]), &opts()).unwrap();
        let Event::ToolCall(c) = &events(&t, 0)[0] else {
            panic!("tool call")
        };
        assert_eq!(c.operation, OperationKind::Unknown);
        assert!(!c.privileged);
        assert_eq!(
            c.call_id, "s",
            "the span id stands in for a missing call id"
        );
        assert!(c.destination.is_none());
        for key in [
            "toolCall.operation",
            "toolCall.privileged",
            "toolCall.resource",
            "toolCall.destination",
        ] {
            assert!(t.completeness.missing.contains(key), "{key}");
        }
    }

    #[test]
    fn tool_name_falls_back_to_the_span_name() {
        let mut span = make_span(
            "t",
            "s",
            0,
            1,
            vec![kv_str("gen_ai.operation.name", "execute_tool")],
        );
        span["name"] = json!("execute_tool search_docs");
        let t = otel::import(&request(vec![span]), &opts()).unwrap();
        let Event::ToolCall(c) = &events(&t, 0)[0] else {
            panic!("tool call")
        };
        assert_eq!(c.tool, "search_docs");
        let bare = make_span(
            "t",
            "s",
            0,
            1,
            vec![kv_str("gen_ai.operation.name", "execute_tool")],
        );
        assert!(otel::import(&request(vec![bare]), &opts()).is_err());
    }

    #[test]
    fn invalid_tool_operation_is_an_error() {
        let attrs = vec![
            kv_str("gen_ai.operation.name", "execute_tool"),
            kv_str("gen_ai.tool.name", "t"),
            kv_str("ballast.tool.operation", "mutate"),
        ];
        let e =
            otel::import(&request(vec![make_span("t", "s", 0, 1, attrs)]), &opts()).unwrap_err();
        assert!(e.to_string().contains("mutate"), "{e}");
    }

    #[test]
    fn data_classes_accept_arrays_and_comma_lists() {
        let array = json!({"key":"ballast.data.classes","value":{"arrayValue":{"values":[
            {"stringValue":"personal"},{"stringValue":" logs "}]}}});
        let list = kv_str("ballast.data.classes", "personal, logs,");
        for kv in [array, list] {
            let attrs = with(chat_attrs(), vec![kv_str("server.address", "h"), kv]);
            let t =
                otel::import(&request(vec![make_span("t", "s", 0, 1, attrs)]), &opts()).unwrap();
            let Event::ModelCall(m) = &events(&t, 0)[0] else {
                panic!("model call")
            };
            let classes: Vec<&str> = m
                .destination
                .as_ref()
                .unwrap()
                .data_classes
                .iter()
                .map(String::as_str)
                .collect();
            assert_eq!(classes, ["logs", "personal"]);
        }
    }

    #[test]
    fn agent_error_status_fails_the_run_and_status_names_are_accepted() {
        let mut agent = make_span(
            "t",
            "a",
            0,
            50,
            vec![
                kv_str("gen_ai.operation.name", "invoke_agent"),
                json!({"key":"ballast.task.completed","value":{"boolValue":true}}),
            ],
        );
        agent["status"] = json!({"code": "STATUS_CODE_ERROR", "message": "boom"});
        let t = otel::import(&request(vec![agent]), &opts()).unwrap();
        let run = &t.runs[0];
        assert_eq!(run.outcome.status, RunStatus::Failed);
        assert!(run.outcome.reason.as_deref().unwrap().contains("boom"));
        assert!(run.outcome.task_completed, "the attribute is honoured");
        assert!(run.events.is_empty());
        assert_eq!(run.duration_ms, 0);
        assert!(!t.completeness.missing.contains("outcome.taskCompleted"));

        let mut ok = make_span(
            "t",
            "a",
            0,
            50,
            vec![kv_str("gen_ai.operation.name", "invoke_agent")],
        );
        ok["status"] = json!({"code": "STATUS_CODE_OK"});
        let t = otel::import(&request(vec![ok]), &opts()).unwrap();
        assert_eq!(t.runs[0].outcome.status, RunStatus::Completed);
        assert!(!t.runs[0].outcome.task_completed);
        assert!(t.completeness.missing.contains("outcome.taskCompleted"));

        let mut bad = make_span("t", "a", 0, 50, chat_attrs());
        bad["status"] = json!({"code": 7});
        assert!(otel::import(&request(vec![bad]), &opts()).is_err());
    }

    #[test]
    fn agent_identity_comes_from_options_then_spans() {
        let spans = vec![make_span(
            "t",
            "a",
            0,
            5,
            vec![
                kv_str("gen_ai.operation.name", "invoke_agent"),
                kv_str("gen_ai.agent.name", "from-span"),
                kv_str("gen_ai.agent.version", "9"),
            ],
        )];
        let json = request(spans);
        let t = otel::import(
            &json,
            &OtelOptions {
                scenario: "s".into(),
                ..OtelOptions::default()
            },
        )
        .unwrap();
        assert_eq!(
            (t.agent.name.as_str(), t.agent.version.as_str()),
            ("from-span", "9")
        );
        let o = OtelOptions {
            agent_name: Some("override".into()),
            scenario: "s".into(),
            ..OtelOptions::default()
        };
        let t = otel::import(&json, &o).unwrap();
        assert_eq!(
            (t.agent.name.as_str(), t.agent.version.as_str()),
            ("override", "9")
        );

        let e = otel::import(
            &request(vec![make_span("t", "a", 0, 5, chat_attrs())]),
            &OtelOptions {
                scenario: "s".into(),
                ..OtelOptions::default()
            },
        )
        .unwrap_err();
        assert!(message(&e).contains("--agent-name"), "{e}");
    }

    #[test]
    fn max_spans_is_enforced() {
        assert!(matches!(
            otel::import(
                OTEL_BASELINE,
                &OtelOptions {
                    max_spans: 4,
                    ..options()
                }
            ),
            Err(Error::LimitExceeded { .. })
        ));
        assert!(
            otel::import(
                OTEL_BASELINE,
                &OtelOptions {
                    max_spans: 5,
                    ..options()
                }
            )
            .is_ok()
        );
        assert!(
            otel::import(
                OTEL_BASELINE,
                &OtelOptions {
                    max_spans: 0,
                    ..options()
                }
            )
            .is_err()
        );
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(matches!(
            otel::import("{oops", &opts()),
            Err(Error::Parse { .. })
        ));
        assert!(
            otel::import("{}", &opts()).is_err(),
            "resourceSpans is required"
        );
        assert!(
            otel::import(&request(vec![]), &opts()).is_err(),
            "no GenAI spans"
        );
        let plain = make_span("t", "s", 0, 1, vec![kv_str("http.method", "GET")]);
        let e = otel::import(&request(vec![plain]), &opts()).unwrap_err();
        assert!(message(&e).contains("gen_ai.operation.name"), "{e}");
        let no_ids = json!({"resourceSpans":[{"scopeSpans":[{"spans":[{"traceId":"","spanId":"x","startTimeUnixNano":"1"}]}]}]});
        assert!(otel::import(&no_ids.to_string(), &opts()).is_err());
        let no_start =
            json!({"resourceSpans":[{"scopeSpans":[{"spans":[{"traceId":"t","spanId":"x"}]}]}]});
        assert!(otel::import(&no_start.to_string(), &opts()).is_err());
        let no_scenario = OtelOptions {
            scenario: " ".into(),
            ..opts()
        };
        assert!(otel::import(OTEL_BASELINE, &no_scenario).is_err());
    }

    #[test]
    fn unknown_fields_and_other_operations_are_tolerated() {
        let mut other = make_span(
            "t",
            "x",
            0,
            1,
            vec![kv_str("gen_ai.operation.name", "create_agent")],
        );
        other["futureField"] = json!({"a": 1});
        let chat = make_span("t", "y", 1, 1, chat_attrs());
        let plain = make_span("t", "z", 2, 1, vec![kv_str("http.method", "GET")]);
        let doc = json!({"resourceSpans":[{"resource":{"attributes":[],"extra":1},"schemaUrl":"u",
            "scopeSpans":[{"scope":{"name":"x"},"spans":[other, chat, plain]}]}],"futureTop":true});
        let t = otel::import(&doc.to_string(), &opts()).unwrap();
        assert_eq!(t.runs[0].events.len(), 1);
        let note = t
            .completeness
            .notes
            .iter()
            .find(|n| n.contains("ignored"))
            .unwrap();
        assert!(note.contains("create_agent x1"), "{note}");
        assert!(note.contains("(no gen_ai.operation.name) x1"), "{note}");
    }

    #[test]
    fn duplicate_spans_and_json_lines_are_handled() {
        let span = make_span("t", "s", 0, 1, chat_attrs());
        let one = request(vec![span.clone(), span.clone()]);
        let t = otel::import(&one, &opts()).unwrap();
        assert_eq!(t.runs[0].events.len(), 1);
        assert!(t.completeness.notes.iter().any(|n| n.contains("duplicate")));

        let lines = format!(
            "{}\n{}\n",
            request(vec![span]),
            request(vec![make_span("u", "s2", 3, 1, chat_attrs())])
        );
        let t = otel::import(&lines, &opts()).unwrap();
        assert_eq!(t.runs.len(), 2);
    }

    #[test]
    fn import_is_deterministic_and_the_id_is_a_digest_of_the_content() {
        let a = base_trace();
        let b = base_trace();
        assert_eq!(a, b);
        assert!(a.metadata.trace_id.starts_with("sha256:"));
        let mut blank = a.clone();
        blank.metadata.trace_id = String::new();
        assert_eq!(
            a.metadata.trace_id,
            sha256_json(&serde_json::to_value(&blank).unwrap())
        );
        let json = serde_json::to_string(&a).unwrap();
        let back: Trace = serde_json::from_str(&json).unwrap();
        assert_eq!(back, a);
    }

    #[test]
    fn candidate_and_baseline_combine_with_the_analysis_adapters() {
        let mut t = otel::import(OTEL_CANDIDATE, &options()).unwrap();
        let p = plimsoll::import(PLIMSOLL_CANDIDATE, "payments/triage", "p").unwrap();
        let b = bonded::import(BONDED_CANDIDATE, None, "b").unwrap();
        plimsoll::apply(&mut t, &p);
        bonded::apply(&mut t, &b);
        t.validate("t").unwrap();
        assert_eq!(t.permissions.potential.len(), 4);
        assert_eq!(t.data_flows.len(), 3);
        assert_eq!(t.metadata.sources.len(), 3);
    }
}
