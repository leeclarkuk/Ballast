//! Imports `bonded check -o json`.
//!
//! Bonded follows a stack's manifests to everywhere its data can go and
//! reports each place outside a data boundary.
//!
//! # Field mapping
//!
//! Upstream types (`internal/check/check.go`, `api/v1alpha1/types.go`):
//! `Report{boundaries[], warnings}`, `Result{boundary, description, regions,
//! inside, workloads, findings, blocked, requireEgressPolicy}` and
//! `Finding{kind, data, to, where, summary, path[], reason}`.
//!
//! | Finding | Becomes ([`PotentialDataFlow`]) |
//! |---------|---------------------------------|
//! | `kind` (`Egress`, `Unresolved`, `Excepted`, `OpenEgress`) | `kind`, lower-cased |
//! | `to` | `destination` |
//! | `where` | `region`: the ISO country code, see below |
//! | `data` | `data_classes` |
//! | `path` | `path`, joined with ` → `, followed by `[placed: <where>]` and, for an exception, `[reason: <reason>]` |
//!
//! `where` is Bonded's `Location` text: `aws/us-east-1 (US)`, a bare country
//! code such as `US`, a cloud region with no country such as
//! `aws/ap-east-1`, `EU`, or `any region`. The region is taken from the
//! parenthesised country code, or from a bare two-letter upper-case code.
//! `EU`, `any region`, a region with no country and an absent `where`
//! (always the case for `Unresolved` and `OpenEgress`) give `region: None`,
//! which Ballast treats as unresolved. The raw text is kept in `path`.
//!
//! # Limitations
//!
//! Bonded's result is an upper bound that reads manifests only.

use std::collections::BTreeSet;

use ballast_core::evidence::Provenance;
use ballast_core::trace::{PotentialDataFlow, Trace};
use ballast_core::{Error, Result};
use serde::Deserialize;

use crate::common::{add_source, list_options, mark_incomplete, merge_flows, nullable, parse};

/// The producer name recorded in provenance.
pub const SOURCE: &str = "bonded check -o json";

const CONTEXT: &str = "Bonded report";
const HINT: &str = "pass the output of `bonded check -o json`";

#[derive(Debug, Deserialize)]
struct Report {
    #[serde(deserialize_with = "nullable")]
    boundaries: Vec<BoundaryResult>,
    #[serde(default, deserialize_with = "nullable")]
    warnings: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct BoundaryResult {
    boundary: String,
    #[serde(default, deserialize_with = "nullable")]
    findings: Vec<Finding>,
}

#[derive(Debug, Deserialize)]
struct Finding {
    kind: String,
    #[serde(deserialize_with = "nullable")]
    data: Vec<String>,
    to: String,
    #[serde(default, rename = "where")]
    where_: String,
    #[serde(default, deserialize_with = "nullable")]
    path: Vec<String>,
    #[serde(default)]
    reason: String,
}

/// What was imported for one boundary.
#[derive(Debug, Clone, PartialEq)]
pub struct BondedImport {
    /// The boundary as Bonded names it, such as `DataBoundary/rag/uk-only`.
    pub boundary: String,
    /// One flow per finding, of every kind.
    pub flows: Vec<PotentialDataFlow>,
    /// How many findings are `Unresolved`: places Bonded could not locate.
    pub unresolved: usize,
    pub provenance: Provenance,
    pub warnings: Vec<String>,
}

fn bare(name: &str) -> &str {
    name.strip_prefix("DataBoundary/").unwrap_or(name)
}

/// Imports one boundary from `bonded check -o json` output.
///
/// `boundary` is `DataBoundary/<namespace>/<name>`, `<namespace>/<name>` or
/// the bare name. It may be `None` when the report holds exactly one.
pub fn import(json: &str, boundary: Option<&str>, reference: &str) -> Result<BondedImport> {
    let report: Report = parse(json, CONTEXT, HINT)?;
    let available = || {
        list_options(
            report
                .boundaries
                .iter()
                .map(|b| b.boundary.clone())
                .collect(),
        )
    };
    let result = match boundary {
        Some(wanted) => {
            let wanted = bare(wanted.trim());
            // An exact match wins; otherwise accept a unique suffix, so the
            // bare name works when it is unambiguous.
            let exact: Vec<_> = report
                .boundaries
                .iter()
                .filter(|b| bare(&b.boundary) == wanted)
                .collect();
            let found = if exact.is_empty() {
                let tail = format!("/{wanted}");
                report
                    .boundaries
                    .iter()
                    .filter(|b| b.boundary.ends_with(&tail))
                    .collect()
            } else {
                exact
            };
            match found.as_slice() {
                [one] => *one,
                [] => {
                    return Err(Error::invalid(
                        CONTEXT,
                        format!(
                            "boundary {wanted:?} is not in the report; available boundaries: {}",
                            available()
                        ),
                        "pass one of the listed boundaries",
                    ));
                }
                _ => {
                    return Err(Error::invalid(
                        CONTEXT,
                        format!(
                            "boundary {wanted:?} matches several boundaries: {}",
                            available()
                        ),
                        "pass `<namespace>/<name>`",
                    ));
                }
            }
        }
        None => match report.boundaries.as_slice() {
            [one] => one,
            [] => {
                return Err(Error::invalid(
                    CONTEXT,
                    "the report has no boundaries",
                    HINT,
                ));
            }
            _ => {
                return Err(Error::invalid(
                    CONTEXT,
                    format!(
                        "the report has several boundaries; choose one of: {}",
                        available()
                    ),
                    "pass the boundary to import",
                ));
            }
        },
    };

    let mut flows = Vec::new();
    let mut unresolved = 0;
    for (i, f) in result.findings.iter().enumerate() {
        let ctx = format!("{CONTEXT}: {}: findings[{i}]", result.boundary);
        if f.kind.is_empty() || f.to.is_empty() {
            return Err(Error::invalid(&ctx, "kind and to are required", HINT));
        }
        if f.kind == "Unresolved" {
            unresolved += 1;
        }
        flows.push(flow(f));
    }
    let mut kept = Vec::new();
    merge_flows(&mut kept, &flows);

    Ok(BondedImport {
        boundary: result.boundary.clone(),
        flows: kept,
        unresolved,
        provenance: Provenance {
            source: SOURCE.into(),
            version: None,
            reference: (!reference.is_empty()).then(|| reference.to_string()),
            limitations: vec![
                "Bonded's result is an upper bound: it assumes every workload holds every class of data and removes a path only on proof, so it can report a path a stack never uses."
                    .into(),
                "Bonded reads manifests only: it cannot see anything the manifests do not state, such as a bucket name built at runtime, and it never looks anything up on the network."
                    .into(),
            ],
        },
        warnings: report.warnings.clone(),
    })
}

/// The ISO country code in Bonded's `where` text, if it states one.
fn country(where_: &str) -> Option<String> {
    let w = where_.trim();
    let candidate = match (w.rfind('('), w.ends_with(')')) {
        (Some(open), true) => w.get(open + 1..w.len() - 1)?.trim(),
        _ => w,
    };
    let is_code = candidate.len() == 2 && candidate.bytes().all(|b| b.is_ascii_uppercase());
    (is_code && candidate != "EU").then(|| candidate.to_string())
}

fn flow(f: &Finding) -> PotentialDataFlow {
    let mut path = f.path.join(" → ");
    let mut suffix = |label: &str, value: &str| {
        if !value.is_empty() {
            if !path.is_empty() {
                path.push(' ');
            }
            path.push_str(&format!("[{label}: {value}]"));
        }
    };
    suffix("placed", &f.where_);
    suffix("reason", &f.reason);
    PotentialDataFlow {
        destination: f.to.clone(),
        region: country(&f.where_),
        data_classes: f.data.iter().cloned().collect::<BTreeSet<_>>(),
        kind: f.kind.to_lowercase(),
        path: (!path.is_empty()).then_some(path),
        source: Some("bonded".into()),
    }
}

/// Adds the imported flows to `trace.data_flows`, de-duplicated by key and
/// sorted, and records the provenance. Unresolved findings mark
/// `dataFlows.potential` as incomplete.
pub fn apply(trace: &mut Trace, import: &BondedImport) {
    merge_flows(&mut trace.data_flows, &import.flows);
    add_source(trace, &import.provenance);
    if import.unresolved > 0 {
        mark_incomplete(
            trace,
            "dataFlows.potential",
            format!(
                "Bonded could not place {} destination(s) for {}, so where data can go is unknown there.",
                import.unresolved, import.boundary
            ),
        );
    }
}
