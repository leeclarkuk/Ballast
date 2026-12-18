//! Declarative, deterministic operational policy.
//!
//! A [`Policy`] is a YAML document of limits. [`check`] applies it to a
//! [`Comparison`] and returns a [`CheckResult`]: one [`Finding`] per rule,
//! and an overall [`Decision`].
//!
//! Decisions are made only by the code in [`rules`]: comparisons of
//! decimal numbers and sets. No model, network or clock is involved, so the
//! same policy and comparison always produce the same result.

pub mod model;
pub mod rules;

use ballast_core::compare::Comparison;
use ballast_core::finding::{CheckResult, CheckSummary, Decision, Finding, PolicyRef};
use ballast_core::{API_VERSION, Result};

pub use model::{IncompleteAction, Num, POLICY_KIND, Policy, Threshold};
pub use rules::{RULES, RuleInfo, evaluate, glob_match, rule};

/// Applies a policy to a comparison.
pub fn check(policy: &Policy, path: Option<&str>, comparison: Comparison) -> Result<CheckResult> {
    let findings = evaluate(policy, &comparison)?;
    let decision = Decision::combine(findings.iter().map(|f| f.decision));
    let mut summary = summarise(&findings, decision);
    if !has_operational_rules(&findings) && decision != Decision::Fail {
        summary.headline = format!(
            "{} No operational rules are configured: only the evidence was checked.",
            summary.headline
        );
    }
    Ok(CheckResult {
        api_version: API_VERSION.to_string(),
        kind: "CheckResult".to_string(),
        generator: ballast_core::generator(),
        decision,
        summary,
        policy: PolicyRef {
            name: policy.metadata.name.clone(),
            digest: policy.digest(),
            path: path.map(str::to_string),
        },
        findings,
        comparison,
    })
}

/// Whether the policy enabled any rule other than the evidence rules.
pub fn has_operational_rules(findings: &[Finding]) -> bool {
    findings.iter().any(|f| !f.id.starts_with("BAL-EVD-"))
}

fn summarise(findings: &[Finding], decision: Decision) -> CheckSummary {
    let count = |d: Decision| findings.iter().filter(|f| f.decision == d).count() as u64;
    let (passed, warned, failed, unknown) = (
        count(Decision::Pass),
        count(Decision::Warn),
        count(Decision::Fail),
        count(Decision::Unknown),
    );
    let plural = |n: u64, one: &str, many: &str| {
        if n == 1 {
            format!("{n} {one}")
        } else {
            format!("{n} {many}")
        }
    };
    let headline = match decision {
        Decision::Fail => format!(
            "Deployment blocked: {} failed, {}, {} unknown.",
            plural(failed, "policy", "policies"),
            plural(warned, "warning", "warnings"),
            unknown
        ),
        Decision::Unknown => format!(
            "Insufficient evidence: {} could not be decided.",
            plural(unknown, "policy", "policies")
        ),
        Decision::Warn => format!(
            "Deployment allowed with {}.",
            plural(warned, "warning", "warnings")
        ),
        Decision::Pass => format!(
            "Deployment allowed: all {} passed.",
            plural(passed, "policy", "policies")
        ),
    };
    CheckSummary {
        passed,
        warned,
        failed,
        unknown,
        headline,
    }
}

/// The JSON Schema of the policy document, for editor integration.
pub fn policy_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Policy)).unwrap_or_default()
}
