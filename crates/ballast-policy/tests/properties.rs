//! Properties of policy evaluation over arbitrary traces and policies.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::compare::Comparison;
use ballast_core::finding::{Decision, Finding};
use ballast_core::trace::Trace;
use ballast_cost::Catalogue;
use ballast_policy::{Policy, RULES, check, evaluate};
use common::*;
use proptest::prelude::*;

fn comparison(b: &Trace, c: &Trace) -> Comparison {
    ballast_diff::compare(b, c, &Catalogue::synthetic()).unwrap()
}

/// Every policy field, with the values worth trying. `0` means "omit".
const FIELDS: &[(&str, &str, &[&str])] = &[
    ("behaviour", "minimumSuccessRate", &["0.5", "0.9"]),
    ("behaviour", "maximumNewTools", &["0", "2"]),
    ("behaviour", "maximumRetries", &["0", "3"]),
    ("behaviour", "allowDuplicateMutations", &["true", "false"]),
    (
        "behaviour",
        "maximumToolCallIncreasePercent",
        &["50", "{warn: 20, fail: 100}"],
    ),
    ("behaviour", "allowRetriesAfterSuccess", &["true", "false"]),
    ("infrastructure", "allowNewMutations", &["true", "false"]),
    (
        "infrastructure",
        "approvedMutations",
        &["[\"w*\"]", "[\"*r/1\"]"],
    ),
    ("infrastructure", "allowNewResources", &["true", "false"]),
    ("permissions", "allowExpandedReach", &["true", "false"]),
    (
        "permissions",
        "allowNewPrivilegedOperations",
        &["true", "false"],
    ),
    ("data", "allowedRegions", &["[GB]", "[GB, US]", "[gb, de]"]),
    ("data", "allowNewDestinations", &["true", "false"]),
    ("data", "allowUnresolvedDestinations", &["true", "false"]),
    ("data", "allowNewDataClasses", &["true", "false"]),
    ("data", "allowNewPotentialDataFlows", &["true", "false"]),
    ("cost", "maximumPerTask", &["\"0.5\"", "\"5\""]),
    (
        "cost",
        "maximumIncreasePercent",
        &["10", "{warn: 5, fail: 50}"],
    ),
    ("cost", "allowUnknownCosts", &["true", "false"]),
    (
        "performance",
        "maximumLatencyIncreasePercent",
        &["20", "{warn: 10}"],
    ),
    (
        "performance",
        "maximumTokenIncreasePercent",
        &["20", "{warn: 10, fail: 80}"],
    ),
    (
        "performance",
        "maximumModelRequestIncreasePercent",
        &["0", "{warn: 50}"],
    ),
    ("reliability", "maximumCallFailureRate", &["0.1", "0.5"]),
    (
        "reliability",
        "allowUnexpectedTermination",
        &["true", "false"],
    ),
    ("reliability", "allowPartialCompletion", &["true", "false"]),
    (
        "evidence",
        "incomplete",
        &["fail", "warn", "ignore", "unknown"],
    ),
    ("evidence", "minimumRuns", &["2", "3"]),
    ("evidence", "requireSameScenario", &["false"]),
    ("evidence", "allowSimulated", &["false"]),
];

const SECTIONS: &[&str] = &[
    "behaviour",
    "infrastructure",
    "permissions",
    "data",
    "cost",
    "performance",
    "reliability",
    "evidence",
];

/// A valid policy built from a choice per field.
fn policy_from(choices: &[usize]) -> Policy {
    let mut text = String::from(
        "apiVersion: ballast.dev/v1alpha1\nkind: RegressionPolicy\nmetadata: {name: generated}\nspec:\n",
    );
    for section in SECTIONS {
        let mut lines = String::new();
        for ((s, key, values), choice) in FIELDS.iter().zip(choices) {
            if s == section && *choice > 0 {
                lines.push_str(&format!(
                    "    {key}: {}\n",
                    values[(choice - 1) % values.len()]
                ));
            }
        }
        if !lines.is_empty() {
            text.push_str(&format!("  {section}:\n{lines}"));
        }
    }
    Policy::parse(&text, "generated").unwrap_or_else(|e| panic!("{e}\n{text}"))
}

fn arb_policy() -> impl Strategy<Value = Policy> {
    prop::collection::vec(0usize..4, FIELDS.len()).prop_map(|c| policy_from(&c))
}

/// Only the rules that compare candidate with baseline, each at its
/// strictest: any difference at all would trip one of them.
const RELATIVE_ONLY: &str = "
apiVersion: ballast.dev/v1alpha1
kind: RegressionPolicy
metadata: {name: relative}
spec:
  behaviour:
    maximumNewTools: 0
    maximumToolCallIncreasePercent: {warn: 0, fail: 0}
  infrastructure:
    allowNewMutations: false
    allowNewResources: false
  permissions:
    allowExpandedReach: false
    allowNewPrivilegedOperations: false
  data:
    allowNewDestinations: false
    allowNewDataClasses: false
    allowNewPotentialDataFlows: false
  cost:
    maximumIncreasePercent: {warn: 0, fail: 0}
  performance:
    maximumLatencyIncreasePercent: {warn: 0, fail: 0}
    maximumTokenIncreasePercent: {warn: 0, fail: 0}
    maximumModelRequestIncreasePercent: {warn: 0, fail: 0}
";

fn json(fs: &[Finding]) -> String {
    serde_json::to_string(fs).unwrap()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// The same policy and comparison give the same findings, byte for byte.
    #[test]
    fn evaluation_is_deterministic(p in arb_policy(), b in arb_trace(), c in arb_trace()) {
        let cmp = comparison(&b, &c);
        let one = evaluate(&p, &cmp).unwrap();
        let two = evaluate(&p, &cmp).unwrap();
        prop_assert_eq!(json(&one), json(&two));
        // Recomputing the comparison from scratch changes nothing either.
        let three = evaluate(&p, &comparison(&b, &c)).unwrap();
        prop_assert_eq!(json(&one), json(&three));
        let r1 = serde_json::to_string(&check(&p, None, cmp.clone()).unwrap()).unwrap();
        let r2 = serde_json::to_string(&check(&p, None, cmp).unwrap()).unwrap();
        prop_assert_eq!(r1, r2);
    }

    /// A trace compared with itself breaks no relative rule. Only the
    /// evidence rules (and rules about evidence that cannot be assessed)
    /// may object.
    #[test]
    fn a_trace_never_regresses_against_itself(t in arb_trace()) {
        let p = Policy::parse(RELATIVE_ONLY, "relative").unwrap();
        let findings = evaluate(&p, &comparison(&t, &t)).unwrap();
        for f in findings.iter().filter(|f| !f.id.starts_with("BAL-EVD")) {
            prop_assert!(
                matches!(f.decision, Decision::Pass | Decision::Unknown),
                "{} {:?}: {}",
                f.id,
                f.decision,
                f.explanation
            );
        }
        // Self-comparison is of one scenario by definition.
        for f in findings.iter().filter(|f| f.id == "BAL-EVD-003") {
            prop_assert_eq!(f.decision, Decision::Pass);
        }
    }

    /// Findings are ordered worst first: by decision, then severity, then id.
    #[test]
    fn findings_are_sorted_worst_first(p in arb_policy(), b in arb_trace(), c in arb_trace()) {
        let fs = evaluate(&p, &comparison(&b, &c)).unwrap();
        for w in fs.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            prop_assert!(a.decision >= b.decision, "{} {:?} before {} {:?}", a.id, a.decision, b.id, b.decision);
            if a.decision == b.decision {
                prop_assert!(a.severity >= b.severity);
                if a.severity == b.severity {
                    prop_assert!((&a.id, &a.fingerprint) <= (&b.id, &b.fingerprint));
                }
            }
        }
    }

    /// The overall decision is the maximum of the findings' decisions, and
    /// the summary counts every finding exactly once.
    #[test]
    fn the_overall_decision_is_the_worst_finding(p in arb_policy(), b in arb_trace(), c in arb_trace()) {
        let r = check(&p, None, comparison(&b, &c)).unwrap();
        let worst = r.findings.iter().map(|f| f.decision).max().unwrap_or(Decision::Pass);
        prop_assert_eq!(r.decision, worst);
        let s = &r.summary;
        prop_assert_eq!((s.passed + s.warned + s.failed + s.unknown) as usize, r.findings.len());
        let count = |d| r.findings.iter().filter(|f| f.decision == d).count() as u64;
        prop_assert_eq!(s.failed, count(Decision::Fail));
        prop_assert_eq!(s.warned, count(Decision::Warn));
        prop_assert_eq!(s.unknown, count(Decision::Unknown));
        prop_assert_eq!(s.passed, count(Decision::Pass));
        // The exit status agrees with the decision.
        let code = r.decision.exit_status(false).code();
        prop_assert_eq!(code, match r.decision {
            Decision::Pass | Decision::Warn => 0,
            Decision::Fail => 1,
            Decision::Unknown => 4,
        });
    }

    /// Each rule yields at most one finding, and only known rules appear.
    #[test]
    fn findings_come_from_known_rules_once_each(p in arb_policy(), b in arb_trace(), c in arb_trace()) {
        let fs = evaluate(&p, &comparison(&b, &c)).unwrap();
        let mut ids: Vec<&str> = fs.iter().map(|f| f.id.as_str()).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        prop_assert_eq!(ids.len(), n, "a rule produced two findings");
        for id in ids {
            prop_assert!(RULES.iter().any(|r| r.id == id), "unknown rule {}", id);
        }
    }

    /// A rule that is not written is not evaluated (except the evidence rules).
    #[test]
    fn unwritten_rules_are_not_evaluated(b in arb_trace(), c in arb_trace()) {
        let p = policy_from(&vec![0; FIELDS.len()]);
        let fs = evaluate(&p, &comparison(&b, &c)).unwrap();
        for f in &fs {
            prop_assert!(f.id.starts_with("BAL-EVD"), "{} ran without being configured", f.id);
        }
    }

    /// Every finding is internally consistent.
    #[test]
    fn findings_are_well_formed(p in arb_policy(), b in arb_trace(), c in arb_trace()) {
        for f in evaluate(&p, &comparison(&b, &c)).unwrap() {
            prop_assert!(!f.title.is_empty() && !f.explanation.is_empty() && !f.remediation.is_empty());
            prop_assert_eq!(f.fingerprint.len(), 16);
            prop_assert!(f.rule.starts_with("spec."));
            // A failing or unknown finding must say how the limit was set.
            if f.decision != Decision::Pass {
                prop_assert!(f.threshold.is_some() || f.id.starts_with("BAL-EVD") , "{} has no threshold", f.id);
            }
        }
    }
}
