//! The pricing catalogue: a versioned YAML document of unit prices.
//!
//! Every section is optional. A price that is not in the catalogue is never
//! assumed to be zero; the pricing engine reports the item as unpriced.

use std::collections::BTreeSet;
use std::path::Path;

use ballast_core::hash::sha256_json;
use ballast_core::io::{Limits, parse_yaml, read_limited};
use ballast_core::money::validate_currency;
use ballast_core::{API_VERSION, Decimal, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The document kind of a pricing catalogue.
pub const CATALOGUE_KIND: &str = "PricingCatalogue";

/// The wildcard tool name: an explicit default price for unlisted tools.
pub const WILDCARD_TOOL: &str = "*";

const SYNTHETIC_YAML: &str = include_str!("../data/synthetic.yaml");

/// A pricing catalogue document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Catalogue {
    /// Always `ballast.dev/v1alpha1`.
    pub api_version: String,
    /// Always `PricingCatalogue`.
    pub kind: String,
    pub metadata: CatalogueMetadata,
    /// ISO 4217 code. Every price in the catalogue is in this currency.
    pub currency: String,
    /// Language model prices per million tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<ModelPrice>,
    /// Embedding model prices per million tokens.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeddings: Vec<EmbeddingPrice>,
    /// Tool prices per call. A tool named `*` is an explicit default.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolPrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compute: Option<ComputePrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database_queries: Option<DatabaseQueryPrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_operations: Option<StorageOperationPrice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_transfer: Option<NetworkTransferPrice>,
}

/// Where a catalogue came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CatalogueMetadata {
    pub name: String,
    pub version: String,
    /// Where the prices came from.
    pub source: String,
    /// Whether the prices are invented for demonstration.
    pub synthetic: bool,
    /// When the prices took effect, such as `2026-12-01`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_date: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ModelPrice {
    pub provider: String,
    pub model: String,
    pub input_per_million: Decimal,
    pub output_per_million: Decimal,
    /// When absent, cached input tokens are reported as unpriced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cached_input_per_million: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EmbeddingPrice {
    pub provider: String,
    pub model: String,
    pub per_million: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolPrice {
    pub name: String,
    pub per_call: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputePrice {
    pub per_vcpu_second: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DatabaseQueryPrice {
    pub per_query: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorageOperationPrice {
    pub per_thousand_requests: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NetworkTransferPrice {
    pub per_gigabyte: Decimal,
}

impl Catalogue {
    /// Parses and validates a catalogue from YAML. `ctx` names the source in
    /// error messages.
    pub fn parse(text: &str, ctx: &str) -> Result<Self> {
        let cat: Catalogue = parse_yaml(text, ctx)?;
        cat.validate(ctx)?;
        Ok(cat)
    }

    /// Reads, parses and validates a catalogue file.
    pub fn load(path: &Path, limits: &Limits) -> Result<Self> {
        let text = read_limited(path, limits.max_document_bytes)?;
        Self::parse(&text, &path.display().to_string())
    }

    /// The built-in demonstration catalogue (GBP). Its prices are invented.
    pub fn synthetic() -> Self {
        // The embedded file is covered by a unit test. Should it ever fail to
        // parse, an empty catalogue prices nothing rather than pricing wrongly.
        Self::parse(SYNTHETIC_YAML, "built-in synthetic catalogue").unwrap_or_else(|_| Self {
            api_version: API_VERSION.to_string(),
            kind: CATALOGUE_KIND.to_string(),
            metadata: CatalogueMetadata {
                name: "synthetic".to_string(),
                version: "unavailable".to_string(),
                source: "Built-in catalogue failed to load".to_string(),
                synthetic: true,
                effective_date: None,
            },
            currency: "GBP".to_string(),
            models: vec![],
            embeddings: vec![],
            tools: vec![],
            compute: None,
            database_queries: None,
            storage_operations: None,
            network_transfer: None,
        })
    }

    /// A digest of the catalogue's canonical JSON form, so reports can show
    /// exactly which prices were used.
    pub fn digest(&self) -> String {
        let value = serde_json::to_value(self).unwrap_or(serde_json::Value::Null);
        sha256_json(&value)
    }

    /// Checks the invariants the type system cannot express.
    pub fn validate(&self, ctx: &str) -> Result<()> {
        if self.api_version != API_VERSION {
            return Err(Error::invalid(
                ctx,
                format!(
                    "apiVersion is {:?}, but this version of Ballast reads {API_VERSION:?}",
                    self.api_version
                ),
                format!("set apiVersion: {API_VERSION}"),
            ));
        }
        if self.kind != CATALOGUE_KIND {
            return Err(Error::invalid(
                ctx,
                format!("kind is {:?}, expected {CATALOGUE_KIND:?}", self.kind),
                format!("set kind: {CATALOGUE_KIND}"),
            ));
        }
        validate_currency(&self.currency, ctx)?;
        if self.metadata.name.trim().is_empty() || self.metadata.version.trim().is_empty() {
            return Err(Error::invalid(
                ctx,
                "metadata.name and metadata.version must not be empty",
                "name and version identify the prices in every cost report",
            ));
        }

        let mut seen = BTreeSet::new();
        for m in &self.models {
            if !seen.insert((m.provider.as_str(), m.model.as_str())) {
                return Err(duplicate(
                    ctx,
                    "models",
                    &format!("{}/{}", m.provider, m.model),
                ));
            }
            non_negative(
                ctx,
                &format!("models[{}/{}].inputPerMillion", m.provider, m.model),
                m.input_per_million,
            )?;
            non_negative(
                ctx,
                &format!("models[{}/{}].outputPerMillion", m.provider, m.model),
                m.output_per_million,
            )?;
            if let Some(c) = m.cached_input_per_million {
                non_negative(
                    ctx,
                    &format!("models[{}/{}].cachedInputPerMillion", m.provider, m.model),
                    c,
                )?;
            }
        }
        let mut seen = BTreeSet::new();
        for e in &self.embeddings {
            if !seen.insert((e.provider.as_str(), e.model.as_str())) {
                return Err(duplicate(
                    ctx,
                    "embeddings",
                    &format!("{}/{}", e.provider, e.model),
                ));
            }
            non_negative(
                ctx,
                &format!("embeddings[{}/{}].perMillion", e.provider, e.model),
                e.per_million,
            )?;
        }
        let mut seen = BTreeSet::new();
        for t in &self.tools {
            if !seen.insert(t.name.as_str()) {
                return Err(duplicate(ctx, "tools", &t.name));
            }
            non_negative(ctx, &format!("tools[{}].perCall", t.name), t.per_call)?;
        }
        if let Some(c) = &self.compute {
            non_negative(ctx, "compute.perVcpuSecond", c.per_vcpu_second)?;
        }
        if let Some(d) = &self.database_queries {
            non_negative(ctx, "databaseQueries.perQuery", d.per_query)?;
        }
        if let Some(s) = &self.storage_operations {
            non_negative(
                ctx,
                "storageOperations.perThousandRequests",
                s.per_thousand_requests,
            )?;
        }
        if let Some(n) = &self.network_transfer {
            non_negative(ctx, "networkTransfer.perGigabyte", n.per_gigabyte)?;
        }
        Ok(())
    }
}

fn duplicate(ctx: &str, section: &str, name: &str) -> Error {
    Error::invalid(
        ctx,
        format!("{section} lists {name:?} more than once"),
        "keep one entry per item so the price is unambiguous",
    )
}

fn non_negative(ctx: &str, field: &str, value: Decimal) -> Result<()> {
    if value.is_sign_negative() && !value.is_zero() {
        Err(Error::invalid(
            ctx,
            format!("{field} is {value}, which is negative"),
            "prices must be zero or greater",
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap_or_default()
    }

    #[test]
    fn synthetic_loads_and_is_marked_synthetic() {
        let c = Catalogue::synthetic();
        assert!(c.metadata.synthetic);
        assert_eq!(c.currency, "GBP");
        assert_eq!(c.metadata.version, "2026-12");
        assert_eq!(
            c.models.first().map(|m| m.input_per_million),
            Some(d("2.40"))
        );
        assert!(c.tools.iter().any(|t| t.name == WILDCARD_TOOL));
        assert!(c.digest().starts_with("sha256:"));
    }

    #[test]
    fn shipped_fixtures_load_and_are_synthetic() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/pricing");
        for name in ["synthetic-gbp.yaml", "example-usd.yaml"] {
            let c = Catalogue::load(&dir.join(name), &Limits::default());
            assert!(
                c.as_ref().is_ok_and(|c| c.metadata.synthetic),
                "{name}: {c:?}"
            );
        }
        let copy = Catalogue::load(&dir.join("synthetic-gbp.yaml"), &Limits::default());
        assert_eq!(copy.ok(), Some(Catalogue::synthetic()));
    }

    #[test]
    fn digest_is_stable_and_sensitive() {
        let a = Catalogue::synthetic();
        let mut b = a.clone();
        assert_eq!(a.digest(), b.digest());
        if let Some(m) = b.models.first_mut() {
            m.input_per_million = d("2.41");
        }
        assert_ne!(a.digest(), b.digest());
    }

    fn with(edit: impl Fn(&str) -> String) -> Result<Catalogue> {
        Catalogue::parse(&edit(SYNTHETIC_YAML), "test")
    }

    #[test]
    fn rejects_unknown_field() {
        assert!(with(|s| s.replace("currency: GBP", "currency: GBP\nsurprise: 1")).is_err());
    }

    #[test]
    fn rejects_wrong_api_version_and_kind() {
        assert!(with(|s| s.replace("v1alpha1", "v9")).is_err());
        assert!(with(|s| s.replace("kind: PricingCatalogue", "kind: Other")).is_err());
    }

    #[test]
    fn rejects_negative_price() {
        assert!(with(|s| s.replace("perGigabyte: \"0.07\"", "perGigabyte: \"-0.07\"")).is_err());
        assert!(
            with(|s| s.replace("inputPerMillion: \"2.40\"", "inputPerMillion: \"-1\"")).is_err()
        );
    }

    #[test]
    fn rejects_duplicates() {
        let dup_tool = with(|s| s.replace("name: \"*\"", "name: get_service_health"));
        assert!(dup_tool.is_err());
        let dup_model = with(|s| s.replace("model: synthetic-small", "model: synthetic-large"));
        assert!(dup_model.is_err());
    }

    #[test]
    fn rejects_bad_currency() {
        assert!(with(|s| s.replace("currency: GBP", "currency: pounds")).is_err());
    }

    #[test]
    fn missing_synthetic_flag_is_rejected() {
        assert!(with(|s| s.replace("  synthetic: true\n", "")).is_err());
    }

    #[test]
    fn sections_are_optional() {
        let text = "apiVersion: ballast.dev/v1alpha1\nkind: PricingCatalogue\nmetadata: {name: n, version: \"1\", source: s, synthetic: true}\ncurrency: USD\n";
        assert!(Catalogue::parse(text, "t").is_ok());
    }
}

#[cfg(test)]
mod unquoted_tests {
    use super::*;

    #[test]
    fn unquoted_yaml_number_is_handled_without_float_rounding() {
        let text = std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("data/synthetic.yaml"),
        )
        .unwrap_or_default()
        .replace("perGigabyte: \"0.07\"", "perGigabyte: 0.07");
        // Either rejected outright or parsed to exactly 0.07; never a float artefact.
        if let Ok(c) = Catalogue::parse(&text, "t") {
            assert_eq!(
                c.network_transfer.map(|n| n.per_gigabyte.to_string()),
                Some("0.07".to_string())
            );
        }
    }
}
