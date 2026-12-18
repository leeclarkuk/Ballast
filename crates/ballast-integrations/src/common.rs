//! Helpers shared by the importers.

use std::collections::BTreeMap;

use ballast_core::evidence::Provenance;
use ballast_core::trace::{PermissionGrant, PotentialDataFlow, Trace};
use ballast_core::{Error, Result};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// Deserialises `null` as the type's default. Go marshals a nil slice as
/// `null`, and the upstream tools do not use `omitempty` on every slice.
pub(crate) fn nullable<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// Parses upstream JSON. Unknown fields are accepted; missing required
/// fields are errors.
pub(crate) fn parse<T: DeserializeOwned>(json: &str, context: &str, hint: &str) -> Result<T> {
    serde_json::from_str(json).map_err(|e| Error::Parse {
        context: context.to_string(),
        message: e.to_string(),
        hint: Some(hint.to_string()),
    })
}

/// Records a provenance entry once.
pub(crate) fn add_source(trace: &mut Trace, provenance: &Provenance) {
    if !trace.metadata.sources.contains(provenance) {
        trace.metadata.sources.push(provenance.clone());
    }
}

/// Marks a part of the trace as incomplete, with a note, once.
pub(crate) fn mark_incomplete(trace: &mut Trace, missing: &str, note: String) {
    trace.completeness.missing.insert(missing.to_string());
    if !trace.completeness.notes.contains(&note) {
        trace.completeness.notes.push(note);
    }
}

/// Merges grants into `existing`, keeping one per key and sorting by key.
/// When a key appears twice the first entry stays and is privileged if
/// either was.
pub(crate) fn merge_grants(existing: &mut Vec<PermissionGrant>, new: &[PermissionGrant]) {
    let mut by_key: BTreeMap<String, PermissionGrant> = BTreeMap::new();
    for g in existing.drain(..).chain(new.iter().cloned()) {
        match by_key.get_mut(&g.key()) {
            Some(kept) => kept.privileged |= g.privileged,
            None => {
                by_key.insert(g.key(), g);
            }
        }
    }
    existing.extend(by_key.into_values());
}

/// Merges flows into `existing`, keeping one per key and sorting by key.
pub(crate) fn merge_flows(existing: &mut Vec<PotentialDataFlow>, new: &[PotentialDataFlow]) {
    let mut by_key: BTreeMap<String, PotentialDataFlow> = BTreeMap::new();
    for f in existing.drain(..).chain(new.iter().cloned()) {
        match by_key.get_mut(&f.key()) {
            Some(kept) => kept.data_classes.extend(f.data_classes),
            None => {
                by_key.insert(f.key(), f);
            }
        }
    }
    existing.extend(by_key.into_values());
}

/// Lists `available` for an error hint: sorted, de-duplicated, bounded.
pub(crate) fn list_options(mut available: Vec<String>) -> String {
    available.sort();
    available.dedup();
    if available.is_empty() {
        return "none".to_string();
    }
    const SHOWN: usize = 20;
    let extra = available.len().saturating_sub(SHOWN);
    available.truncate(SHOWN);
    let mut out = available.join(", ");
    if extra > 0 {
        out.push_str(&format!(" and {extra} more"));
    }
    out
}
