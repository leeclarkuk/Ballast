//! Imports `lift scan -o json`.
//!
//! Lift scans Kubernetes RBAC. This adapter selects the findings about one
//! subject and turns them into potential permissions.
//!
//! # Field mapping
//!
//! Upstream types (`internal/output/output.go`, `internal/findings/findings.go`):
//! `Report{cluster, summary, findings, warnings}` and `Finding{ruleID,
//! title, severity, category, description, remediation, target, namespace,
//! escalated, paths, workloads, locations, fingerprint, suppressed, new}`.
//!
//! | Finding | Becomes |
//! |---------|---------|
//! | `target == subject` | selected |
//! | `suppressed` set | excluded |
//! | (fixed) | `target` `kubernetes` |
//! | `ruleID` | `action` |
//! | `title` and `namespace` | `resource`: `<title> (<namespace>)`, or `<title> (cluster-wide)` |
//! | `severity` `high` or `critical`, or `escalated` | `privileged` |
//! | first of `paths` | `path` |
//!
//! Findings Lift marks as not `new` against a baseline are still imported:
//! a baselined grant is still reach.
//!
//! # Limitations
//!
//! Lift reports only subjects that have findings. A subject with no
//! findings is absent from the report, so it cannot be told apart from a
//! mistyped name and is an error.

use ballast_core::evidence::{Basis, Provenance};
use ballast_core::trace::{PermissionGrant, Trace};
use ballast_core::{Error, Result};
use serde::Deserialize;

use crate::common::{add_source, list_options, merge_grants, nullable, parse};

/// The producer name recorded in provenance.
pub const SOURCE: &str = "lift scan -o json";

const CONTEXT: &str = "Lift report";
const HINT: &str = "pass the output of `lift scan -o json`";

#[derive(Debug, Deserialize)]
struct Report {
    #[serde(deserialize_with = "nullable")]
    findings: Vec<Finding>,
    #[serde(default, deserialize_with = "nullable")]
    warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Finding {
    #[serde(rename = "ruleID")]
    rule_id: String,
    title: String,
    severity: String,
    target: String,
    #[serde(default)]
    namespace: String,
    #[serde(default)]
    escalated: bool,
    #[serde(default, deserialize_with = "nullable")]
    paths: Vec<String>,
    /// Present when a suppression applies. Its contents are not needed.
    #[serde(default)]
    suppressed: Option<serde::de::IgnoredAny>,
}

/// What was imported for one subject.
#[derive(Debug, Clone, PartialEq)]
pub struct LiftImport {
    /// The subject, such as `ServiceAccount/mcp-tools/ops-tools`.
    pub subject: String,
    pub grants: Vec<PermissionGrant>,
    pub provenance: Provenance,
    pub warnings: Vec<String>,
}

/// Imports the findings about `subject` from `lift scan -o json` output.
pub fn import(json: &str, subject: &str, reference: &str) -> Result<LiftImport> {
    let report: Report = parse(json, CONTEXT, HINT)?;
    let subject = subject.trim();
    if !report.findings.iter().any(|f| f.target == subject) {
        return Err(Error::invalid(
            CONTEXT,
            format!(
                "subject {subject:?} has no findings in the report; targets with findings: {}",
                list_options(report.findings.iter().map(|f| f.target.clone()).collect())
            ),
            "pass one of the listed targets, such as `ServiceAccount/<namespace>/<name>`; Lift reports nothing for a subject with no findings",
        ));
    }

    let mut grants = Vec::new();
    for (i, f) in report
        .findings
        .iter()
        .enumerate()
        .filter(|(_, f)| f.target == subject)
    {
        if f.suppressed.is_some() {
            continue;
        }
        let ctx = format!("{CONTEXT}: findings[{i}]");
        if f.rule_id.is_empty() || f.title.is_empty() {
            return Err(Error::invalid(&ctx, "ruleID and title are required", HINT));
        }
        let high = match f.severity.to_lowercase().as_str() {
            "high" | "critical" => true,
            "info" | "low" | "medium" => false,
            other => {
                return Err(Error::invalid(
                    &ctx,
                    format!("unknown severity {other:?}"),
                    "Lift's severities are info, low, medium, high and critical",
                ));
            }
        };
        let scope = if f.namespace.is_empty() {
            "cluster-wide"
        } else {
            f.namespace.as_str()
        };
        grants.push(PermissionGrant {
            target: "kubernetes".into(),
            action: f.rule_id.clone(),
            resource: format!("{} ({scope})", f.title),
            privileged: high || f.escalated,
            basis: Basis::Potential,
            source: Some("lift".into()),
            path: f.paths.first().cloned(),
        });
    }
    let mut kept = Vec::new();
    merge_grants(&mut kept, &grants);

    Ok(LiftImport {
        subject: subject.to_string(),
        grants: kept,
        provenance: Provenance {
            source: SOURCE.into(),
            version: None,
            reference: (!reference.is_empty()).then(|| reference.to_string()),
            limitations: vec![
                "Lift reports what Kubernetes RBAC grants, not what the agent did.".into(),
                "Lift reads only the manifests or cluster it was given, and covers Kubernetes RBAC only: not AWS or other systems."
                    .into(),
            ],
        },
        warnings: report.warnings,
    })
}

/// Adds the imported grants to `trace.permissions.potential`, de-duplicated
/// by key and sorted, and records the provenance.
pub fn apply(trace: &mut Trace, import: &LiftImport) {
    merge_grants(&mut trace.permissions.potential, &import.grants);
    add_source(trace, &import.provenance);
}
