//! How a fact is known.
//!
//! Ballast never presents inferred behaviour as observed behaviour. Every
//! action, consequence and permission in a trace carries a [`Basis`], and
//! every finding carries the weakest basis among the evidence behind it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a fact in a trace, comparison or finding is known.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    JsonSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Basis {
    /// Measured by the system that incurred it, such as a provider invoice
    /// or a billing export.
    Confirmed,
    /// Seen happening in a real execution (for example, imported from
    /// OpenTelemetry spans emitted by a running agent).
    Observed,
    /// Produced by Ballast's simulator or replay engine. Nothing real
    /// happened.
    Simulated,
    /// Calculated from other facts, such as cost from token counts and a
    /// price catalogue.
    Estimated,
    /// What an identity could do, as computed by an analysis tool such as
    /// Plimsoll, Lift or Bonded. An upper bound, not an action.
    Potential,
    /// What the agent's owner says it is allowed to do.
    Declared,
    /// Not known.
    #[default]
    Unknown,
}

impl Basis {
    /// All values, strongest first.
    pub const ALL: [Basis; 7] = [
        Basis::Confirmed,
        Basis::Observed,
        Basis::Simulated,
        Basis::Estimated,
        Basis::Potential,
        Basis::Declared,
        Basis::Unknown,
    ];

    /// Strength of the evidence: higher is stronger.
    pub fn strength(self) -> u8 {
        match self {
            Basis::Confirmed => 6,
            Basis::Observed => 5,
            Basis::Simulated => 4,
            Basis::Estimated => 3,
            Basis::Potential => 2,
            Basis::Declared => 1,
            Basis::Unknown => 0,
        }
    }

    /// A lower-case label for terminals and reports.
    pub fn label(self) -> &'static str {
        match self {
            Basis::Confirmed => "confirmed",
            Basis::Observed => "observed",
            Basis::Simulated => "simulated",
            Basis::Estimated => "estimated",
            Basis::Potential => "potential",
            Basis::Declared => "declared",
            Basis::Unknown => "unknown",
        }
    }

    /// One sentence saying what this basis means.
    pub fn meaning(self) -> &'static str {
        match self {
            Basis::Confirmed => "measured by the system that incurred it",
            Basis::Observed => "seen in a real execution",
            Basis::Simulated => "produced by Ballast's simulator; nothing real happened",
            Basis::Estimated => "calculated from other facts",
            Basis::Potential => "possible according to a reach analysis; not an action",
            Basis::Declared => "stated by the agent's owner",
            Basis::Unknown => "not known",
        }
    }

    /// The weakest basis in a set, or [`Basis::Unknown`] if the set is empty.
    pub fn weakest(iter: impl IntoIterator<Item = Basis>) -> Basis {
        iter.into_iter()
            .min_by_key(|b| b.strength())
            .unwrap_or(Basis::Unknown)
    }
}

impl std::fmt::Display for Basis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Where a piece of evidence came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Provenance {
    /// The producer, such as `ballast simulator` or `plimsoll check -o json`.
    pub source: String,
    /// The producer's version, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// A reference to the input, such as a file name or a content digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Limitations the producer documents about this evidence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub limitations: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weakest_of_empty_is_unknown() {
        assert_eq!(Basis::weakest([]), Basis::Unknown);
    }

    #[test]
    fn weakest_picks_lowest_strength() {
        assert_eq!(
            Basis::weakest([Basis::Observed, Basis::Estimated, Basis::Simulated]),
            Basis::Estimated
        );
    }

    #[test]
    fn strengths_are_strictly_ordered() {
        let s: Vec<u8> = Basis::ALL.iter().map(|b| b.strength()).collect();
        assert!(s.windows(2).all(|w| w[0] > w[1]));
    }
}
