//! Imports `plimsoll check -o json`.
//!
//! Plimsoll compares what each Agent can reach with the intent it declares.
//! This adapter turns the reach that goes **beyond** that intent into
//! potential permissions on a trace.
//!
//! # Field mapping
//!
//! Upstream types (`internal/check/check.go`, `api/v1alpha1/types.go`):
//! `Report{agents[], warnings}`, `Result{agent, intent, withinIntent,
//! identities, violations}` and `Violation{kind, target, summary, path,
//! escalated}`.
//!
//! | Violation | Becomes |
//! |-----------|---------|
//! | `kind` `Excess` or `Denied` | one [`PermissionGrant`] |
//! | `kind` `Unresolved` | an entry in [`PlimsollImport::unresolved`] |
//! | `target` | `target` (`kubernetes`, `aws`) |
//! | `summary` | `action`, verbatim |
//! | last ` → ` segment of `path` | `resource`, as `reached via <segment>`: the hop that grants it, not the thing reached, which `summary` names (`reached via an unspecified path` when `path` is empty) |
//! | `Denied`, `escalated`, or a summary naming cluster-admin, AWS admin or IAM write | `privileged` |
//! | `path` | `path`, verbatim |
//!
//! Every grant has [`Basis::Potential`] and source `plimsoll`.
//!
//! # Limitation
//!
//! Plimsoll reports only reach that **exceeds the agent's declared intent**,
//! not the agent's total reach. An agent that is within its intent produces
//! no grants, however much it can do. Plimsoll's AWS reach is also an upper
//! bound.

use ballast_core::evidence::{Basis, Provenance};
use ballast_core::trace::{PermissionGrant, Trace};
use ballast_core::{Error, Result};
use serde::Deserialize;

use crate::common::{add_source, list_options, mark_incomplete, merge_grants, nullable, parse};

/// The producer name recorded in provenance.
pub const SOURCE: &str = "plimsoll check -o json";

const CONTEXT: &str = "Plimsoll report";
const HINT: &str = "pass the output of `plimsoll check -o json`";

#[derive(Debug, Deserialize)]
struct Report {
    #[serde(deserialize_with = "nullable")]
    agents: Vec<AgentResult>,
    #[serde(default, deserialize_with = "nullable")]
    warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentResult {
    agent: String,
    #[serde(default)]
    intent: String,
    within_intent: bool,
    #[serde(default, deserialize_with = "nullable")]
    violations: Vec<Violation>,
}

#[derive(Debug, Deserialize)]
struct Violation {
    kind: String,
    target: String,
    summary: String,
    path: String,
    #[serde(default)]
    escalated: bool,
}

/// What was imported for one agent.
#[derive(Debug, Clone, PartialEq)]
pub struct PlimsollImport {
    /// The agent as Plimsoll names it, such as `Agent/payments/triage`.
    pub agent: String,
    /// The intent the agent declares, as Plimsoll reports it.
    pub intent: String,
    /// One grant per `Excess` or `Denied` violation.
    pub grants: Vec<PermissionGrant>,
    /// `Unresolved` violations: references Plimsoll could not follow, so
    /// the agent's reach is unknown there.
    pub unresolved: Vec<String>,
    /// Plimsoll's own verdict.
    pub within_intent: bool,
    pub provenance: Provenance,
    /// Warnings Plimsoll reported for the whole input.
    pub warnings: Vec<String>,
}

fn bare(name: &str) -> &str {
    name.strip_prefix("Agent/").unwrap_or(name)
}

/// Imports the result for one agent from `plimsoll check -o json` output.
///
/// `agent` is `Agent/payments/triage` or `payments/triage`.
pub fn import(json: &str, agent: &str, reference: &str) -> Result<PlimsollImport> {
    let report: Report = parse(json, CONTEXT, HINT)?;
    let wanted = bare(agent.trim());
    let Some(result) = report.agents.iter().find(|a| bare(&a.agent) == wanted) else {
        return Err(Error::invalid(
            CONTEXT,
            format!(
                "agent {agent:?} is not in the report; available agents: {}",
                list_options(report.agents.iter().map(|a| a.agent.clone()).collect())
            ),
            "pass one of the listed agents, as `Agent/<namespace>/<name>` or `<namespace>/<name>`",
        ));
    };
    if result.agent.is_empty() {
        return Err(Error::invalid(CONTEXT, "an agent has an empty name", HINT));
    }

    let mut grants = Vec::new();
    let mut unresolved = Vec::new();
    for (i, v) in result.violations.iter().enumerate() {
        let ctx = format!("{CONTEXT}: {}: violations[{i}]", result.agent);
        if v.target.is_empty() || v.summary.is_empty() {
            return Err(Error::invalid(
                &ctx,
                "target and summary are required",
                HINT,
            ));
        }
        match v.kind.as_str() {
            "Excess" | "Denied" => grants.push(grant(v)),
            "Unresolved" => unresolved.push(if v.path.is_empty() {
                v.summary.clone()
            } else {
                format!("{} (via {})", v.summary, v.path)
            }),
            other => {
                return Err(Error::invalid(
                    &ctx,
                    format!("unknown violation kind {other:?}"),
                    "this adapter reads Excess, Denied and Unresolved; update Ballast if Plimsoll has added a kind",
                ));
            }
        }
    }
    // Plimsoll lists the same reach once per path; keep the first.
    let mut kept = Vec::new();
    merge_grants(&mut kept, &grants);

    Ok(PlimsollImport {
        agent: result.agent.clone(),
        intent: result.intent.clone(),
        grants: kept,
        unresolved,
        within_intent: result.within_intent,
        provenance: Provenance {
            source: SOURCE.into(),
            version: None,
            reference: (!reference.is_empty()).then(|| reference.to_string()),
            limitations: vec![
                "Plimsoll reports only reach beyond the agent's declared intent, not its total reach."
                    .into(),
                "Plimsoll's AWS reach is an upper bound (see its README).".into(),
            ],
        },
        warnings: report.warnings.clone(),
    })
}

fn grant(v: &Violation) -> PermissionGrant {
    let resource = v
        .path
        .rsplit(" → ")
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || "reached via an unspecified path".to_string(),
            |hop| format!("reached via {hop}"),
        );
    let lower = v.summary.to_lowercase();
    let privileged = v.kind == "Denied"
        || v.escalated
        || lower.contains("cluster-admin")
        || lower.contains("aws admin")
        || lower.contains("iam write");
    PermissionGrant {
        target: v.target.clone(),
        action: v.summary.clone(),
        resource,
        privileged,
        basis: Basis::Potential,
        source: Some("plimsoll".into()),
        path: (!v.path.is_empty()).then(|| v.path.clone()),
    }
}

/// Adds the imported grants to `trace.permissions.potential`, de-duplicated
/// by key and sorted, and records the provenance. Unresolved references
/// mark `permissions.potential` as incomplete.
pub fn apply(trace: &mut Trace, import: &PlimsollImport) {
    merge_grants(&mut trace.permissions.potential, &import.grants);
    add_source(trace, &import.provenance);
    if !import.unresolved.is_empty() {
        mark_incomplete(
            trace,
            "permissions.potential",
            format!(
                "Plimsoll could not follow {} reference(s) for {}, so its reach there is unknown: {}",
                import.unresolved.len(),
                import.agent,
                import.unresolved.join("; ")
            ),
        );
    }
}
