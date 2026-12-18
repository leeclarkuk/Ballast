//! Policy outcomes and the deployment decision.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compare::{Category, Comparison, EvidenceRef};
use crate::evidence::Basis;
use crate::{ExitStatus, hash};

/// The outcome of one policy rule, and of a check as a whole.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Pass,
    Warn,
    /// The evidence cannot support a decision.
    Unknown,
    Fail,
}

impl Decision {
    /// Upper-case label for terminals: `PASS`, `WARN`, `UNKNOWN`, `FAIL`.
    pub fn label(self) -> &'static str {
        match self {
            Decision::Pass => "PASS",
            Decision::Warn => "WARN",
            Decision::Unknown => "UNKNOWN",
            Decision::Fail => "FAIL",
        }
    }

    /// Combines rule outcomes: any fail fails, then unknown, then warn.
    pub fn combine(decisions: impl IntoIterator<Item = Decision>) -> Decision {
        decisions.into_iter().max().unwrap_or(Decision::Pass)
    }

    /// The exit status for an overall decision.
    pub fn exit_status(self, fail_on_warn: bool) -> ExitStatus {
        match self {
            Decision::Pass => ExitStatus::Passed,
            Decision::Warn if fail_on_warn => ExitStatus::PolicyViolation,
            Decision::Warn => ExitStatus::Passed,
            Decision::Unknown => ExitStatus::InsufficientEvidence,
            Decision::Fail => ExitStatus::PolicyViolation,
        }
    }
}

/// How serious a finding is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
    Critical,
}

impl Severity {
    /// A lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
            Severity::Critical => "critical",
        }
    }
}

/// The outcome of one policy rule against one comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Finding {
    /// The rule's stable identifier, such as `BAL-CST-002`.
    pub id: String,
    /// Stable across runs for the same rule and subject.
    pub fingerprint: String,
    /// The policy field the rule reads, such as `spec.cost.maximumIncreasePercent`.
    pub rule: String,
    pub title: String,
    pub category: Category,
    pub decision: Decision,
    pub severity: Severity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absolute_difference: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub percent_difference: Option<String>,
    /// The limit applied, as written in the policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threshold: Option<String>,
    /// What happened and why it matters.
    pub explanation: String,
    /// What to do about it.
    pub remediation: String,
    pub evidence: Vec<EvidenceRef>,
    /// The weakest basis among the evidence; `unknown` when there is none.
    pub evidence_quality: Basis,
}

impl Finding {
    /// The fingerprint for a rule and subject.
    pub fn fingerprint_for(id: &str, subject: &str) -> String {
        let digest = hash::sha256(format!("{id}\u{0}{subject}").as_bytes());
        digest.get(7..23).unwrap_or_default().to_string()
    }
}

/// Counts of rule outcomes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckSummary {
    pub passed: u64,
    pub warned: u64,
    pub failed: u64,
    pub unknown: u64,
    /// One sentence for a pull request or a terminal.
    pub headline: String,
}

/// The policy a check applied.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PolicyRef {
    pub name: String,
    /// Digest of the policy document.
    pub digest: String,
    /// Where it was read from, if from a file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

/// The document `ballast check` writes: the decision, the findings and the
/// comparison they are based on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckResult {
    pub api_version: String,
    /// Always `CheckResult`.
    pub kind: String,
    pub generator: String,
    pub decision: Decision,
    pub summary: CheckSummary,
    pub policy: PolicyRef,
    /// Every rule's outcome, including passes, worst first.
    pub findings: Vec<Finding>,
    pub comparison: Comparison,
}

impl CheckResult {
    /// Findings that did not pass, worst first.
    pub fn problems(&self) -> impl Iterator<Item = &Finding> {
        self.findings
            .iter()
            .filter(|f| f.decision != Decision::Pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_orders_fail_unknown_warn_pass() {
        use Decision::*;
        assert_eq!(Decision::combine([]), Pass);
        assert_eq!(Decision::combine([Pass, Warn]), Warn);
        assert_eq!(Decision::combine([Warn, Unknown]), Unknown);
        assert_eq!(Decision::combine([Unknown, Fail, Pass]), Fail);
    }

    #[test]
    fn exit_statuses() {
        assert_eq!(Decision::Pass.exit_status(false).code(), 0);
        assert_eq!(Decision::Warn.exit_status(false).code(), 0);
        assert_eq!(Decision::Warn.exit_status(true).code(), 1);
        assert_eq!(Decision::Fail.exit_status(false).code(), 1);
        assert_eq!(Decision::Unknown.exit_status(false).code(), 4);
    }

    #[test]
    fn fingerprint_is_stable_and_short() {
        let a = Finding::fingerprint_for("BAL-X", "s");
        assert_eq!(a, Finding::fingerprint_for("BAL-X", "s"));
        assert_ne!(a, Finding::fingerprint_for("BAL-X", "t"));
        assert_eq!(a.len(), 16);
    }
}
