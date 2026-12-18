//! The `RegressionPolicy` document.
//!
//! Every struct rejects unknown fields, so a misspelt rule is an error, not
//! a silently ignored setting. Every rule is optional: a rule that is not
//! written is not evaluated, except the evidence rules, which have safe
//! defaults.

use std::borrow::Cow;
use std::str::FromStr;

use ballast_core::{API_VERSION, Error, Result};
use rust_decimal::Decimal;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The document kind of a policy.
pub const POLICY_KIND: &str = "RegressionPolicy";

/// A number written in a policy: a YAML number or a quoted decimal string.
/// Quote values to keep exact precision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Num(pub Decimal);

impl Num {
    fn from_json(v: &serde_json::Value) -> std::result::Result<Self, String> {
        let text = match v {
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::String(s) => s.trim().to_string(),
            other => return Err(format!("expected a number, found {other}")),
        };
        Decimal::from_str(&text)
            .or_else(|_| Decimal::from_scientific(&text))
            .map(Num)
            .map_err(|_| format!("{text:?} is not a decimal number"))
    }
}

impl<'de> Deserialize<'de> for Num {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        Num::from_json(&v).map_err(serde::de::Error::custom)
    }
}

impl Serialize for Num {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.0.normalize().to_string())
    }
}

impl JsonSchema for Num {
    fn schema_name() -> Cow<'static, str> {
        "Decimal".into()
    }
    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "A number, or a decimal written as a string to keep exact precision.",
            "anyOf": [
                {"type": "number"},
                {"type": "string", "pattern": "^-?[0-9]+(\\.[0-9]+)?$"}
            ]
        })
    }
}

/// A limit with an optional warning level: either a single number (a
/// failing limit) or `{warn: …, fail: …}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Threshold {
    pub warn: Option<Decimal>,
    pub fail: Option<Decimal>,
}

impl<'de> Deserialize<'de> for Threshold {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        use serde::de::Error as _;
        let v = serde_json::Value::deserialize(d)?;
        match &v {
            serde_json::Value::Object(map) => {
                let mut t = Threshold::default();
                for (k, val) in map {
                    let n = Num::from_json(val).map_err(D::Error::custom)?.0;
                    match k.as_str() {
                        "warn" => t.warn = Some(n),
                        "fail" => t.fail = Some(n),
                        other => {
                            return Err(D::Error::custom(format!(
                                "unknown field `{other}`, expected `warn` or `fail`"
                            )));
                        }
                    }
                }
                if t.warn.is_none() && t.fail.is_none() {
                    return Err(D::Error::custom("give `warn`, `fail` or both"));
                }
                Ok(t)
            }
            _ => Ok(Threshold {
                warn: None,
                fail: Some(Num::from_json(&v).map_err(D::Error::custom)?.0),
            }),
        }
    }
}

impl Serialize for Threshold {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match (self.warn, self.fail) {
            (None, Some(f)) => s.serialize_str(&f.normalize().to_string()),
            _ => {
                let mut m = s.serialize_map(None)?;
                if let Some(w) = self.warn {
                    m.serialize_entry("warn", &w.normalize().to_string())?;
                }
                if let Some(f) = self.fail {
                    m.serialize_entry("fail", &f.normalize().to_string())?;
                }
                m.end()
            }
        }
    }
}

impl JsonSchema for Threshold {
    fn schema_name() -> Cow<'static, str> {
        "Threshold".into()
    }
    fn json_schema(g: &mut SchemaGenerator) -> Schema {
        let num = g.subschema_for::<Num>();
        json_schema!({
            "description": "A failing limit, or an object with `warn` and/or `fail` limits.",
            "anyOf": [
                num,
                {
                    "type": "object",
                    "additionalProperties": false,
                    "minProperties": 1,
                    "properties": {"warn": num, "fail": num}
                }
            ]
        })
    }
}

impl Threshold {
    /// A human-readable form, such as `max 10%` or `warn above 50%, fail above 300%`.
    pub fn describe(&self, unit: &str) -> String {
        let f = |d: Decimal| format!("{}{unit}", d.normalize());
        match (self.warn, self.fail) {
            (Some(w), Some(x)) => format!("warn above {}, fail above {}", f(w), f(x)),
            (Some(w), None) => format!("warn above {}", f(w)),
            (None, Some(x)) => format!("max {}", f(x)),
            (None, None) => "none".into(),
        }
    }
}

/// What to do when evidence is incomplete.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum IncompleteAction {
    Fail,
    Warn,
    /// Report the decision as unknown (exit status 4). The default.
    #[default]
    Unknown,
    Ignore,
}

/// A regression policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Policy {
    /// Always `ballast.dev/v1alpha1`.
    pub api_version: String,
    /// Always `RegressionPolicy`.
    pub kind: String,
    pub metadata: Metadata,
    #[serde(default)]
    pub spec: Spec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Metadata {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// The rules, grouped by dimension.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Spec {
    #[serde(default)]
    pub behaviour: Behaviour,
    #[serde(default)]
    pub infrastructure: Infrastructure,
    #[serde(default)]
    pub permissions: Permissions,
    #[serde(default)]
    pub data: Data,
    #[serde(default)]
    pub cost: Cost,
    #[serde(default)]
    pub performance: Performance,
    #[serde(default)]
    pub reliability: Reliability,
    #[serde(default)]
    pub evidence: Evidence,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Behaviour {
    /// Lowest acceptable candidate task success rate, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minimum_success_rate: Option<Num>,
    /// Most tools the candidate may use that the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_new_tools: Option<u64>,
    /// Most retries in any one candidate run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_retries: Option<u64>,
    /// Whether the candidate may repeat a mutation that already succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_duplicate_mutations: Option<bool>,
    /// Limit on the percentage increase in tool calls per run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_tool_call_increase_percent: Option<Threshold>,
    /// Whether the candidate may retry calls that had already succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_retries_after_success: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Infrastructure {
    /// Whether the candidate may attempt mutations the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_mutations: Option<bool>,
    /// Mutations allowed even when new, as `tool` or `tool on resource`
    /// patterns. `*` matches any run of characters.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved_mutations: Vec<String>,
    /// Whether the candidate may access resources the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_resources: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Permissions {
    /// Whether the candidate's potential reach may grow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_expanded_reach: Option<bool>,
    /// Whether the candidate may perform, or gain reach to, privileged
    /// operations the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_privileged_operations: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Data {
    /// Regions data may be sent to, as ISO 3166-1 alpha-2 codes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed_regions: Option<Vec<String>>,
    /// Whether the candidate may send data to destinations the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_destinations: Option<bool>,
    /// Whether the candidate may send data to destinations whose region is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_unresolved_destinations: Option<bool>,
    /// Whether the candidate may send classes of data the baseline did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_data_classes: Option<bool>,
    /// Whether a data-boundary analysis may report new potential flows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_new_potential_data_flows: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Cost {
    /// The currency limits are written in. Must match the pricing catalogue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<String>,
    /// Highest acceptable candidate cost per successful task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_per_task: Option<Num>,
    /// Limit on the percentage increase in cost per successful task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_increase_percent: Option<Threshold>,
    /// Whether a cost that cannot be priced is acceptable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_unknown_costs: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Performance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_latency_increase_percent: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_token_increase_percent: Option<Threshold>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_model_request_increase_percent: Option<Threshold>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reliability {
    /// Highest acceptable share of calls that fail, from 0 to 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maximum_call_failure_rate: Option<Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_unexpected_termination: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_partial_completion: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Evidence {
    /// What to do when either trace is known to be missing evidence.
    #[serde(default)]
    pub incomplete: IncompleteAction,
    /// Fewest runs each trace must have.
    #[serde(default = "one")]
    pub minimum_runs: u64,
    /// Whether the traces must be of the same scenario.
    #[serde(default = "yes")]
    pub require_same_scenario: bool,
    /// Whether simulated evidence is acceptable. Set to `false` for gates
    /// that must rest on observed behaviour.
    #[serde(default = "yes")]
    pub allow_simulated: bool,
}

fn one() -> u64 {
    1
}

fn yes() -> bool {
    true
}

impl Default for Evidence {
    fn default() -> Self {
        Self {
            incomplete: IncompleteAction::Unknown,
            minimum_runs: 1,
            require_same_scenario: true,
            allow_simulated: true,
        }
    }
}

impl Policy {
    /// Parses and validates a policy from YAML.
    pub fn parse(text: &str, context: &str) -> Result<Self> {
        let p: Policy = ballast_core::io::parse_yaml(text, context)?;
        p.validate(context)?;
        Ok(p)
    }

    /// Reads, parses and validates a policy file.
    pub fn load(path: &std::path::Path, limits: &ballast_core::io::Limits) -> Result<Self> {
        let text = ballast_core::io::read_limited(path, limits.max_document_bytes)?;
        Self::parse(&text, &path.display().to_string())
    }

    /// Checks values serde cannot.
    pub fn validate(&self, context: &str) -> Result<()> {
        if self.api_version != API_VERSION {
            return Err(Error::invalid(
                context,
                format!(
                    "apiVersion is {:?}; this version of Ballast reads {API_VERSION:?}",
                    self.api_version
                ),
                format!("set `apiVersion: {API_VERSION}`"),
            ));
        }
        if self.kind != POLICY_KIND {
            return Err(Error::invalid(
                context,
                format!("kind is {:?}, expected {POLICY_KIND:?}", self.kind),
                format!("set `kind: {POLICY_KIND}`"),
            ));
        }
        if self.metadata.name.trim().is_empty() {
            return Err(Error::invalid(
                context,
                "metadata.name is empty",
                "give the policy a name, such as `production-agent`",
            ));
        }
        let s = &self.spec;
        let unit = |field: &str, v: Option<Num>| -> Result<()> {
            if let Some(Num(d)) = v
                && (d < Decimal::ZERO || d > Decimal::ONE)
            {
                return Err(Error::invalid(
                    context,
                    format!("{field} is {d}, which is not between 0 and 1"),
                    format!("write {field} as a fraction, such as 0.95 for 95%"),
                ));
            }
            Ok(())
        };
        unit(
            "spec.behaviour.minimumSuccessRate",
            s.behaviour.minimum_success_rate,
        )?;
        unit(
            "spec.reliability.maximumCallFailureRate",
            s.reliability.maximum_call_failure_rate,
        )?;
        for (field, t) in [
            (
                "spec.behaviour.maximumToolCallIncreasePercent",
                &s.behaviour.maximum_tool_call_increase_percent,
            ),
            (
                "spec.cost.maximumIncreasePercent",
                &s.cost.maximum_increase_percent,
            ),
            (
                "spec.performance.maximumLatencyIncreasePercent",
                &s.performance.maximum_latency_increase_percent,
            ),
            (
                "spec.performance.maximumTokenIncreasePercent",
                &s.performance.maximum_token_increase_percent,
            ),
            (
                "spec.performance.maximumModelRequestIncreasePercent",
                &s.performance.maximum_model_request_increase_percent,
            ),
        ] {
            if let Some(t) = t
                && [t.warn, t.fail]
                    .iter()
                    .flatten()
                    .any(|v| v.is_sign_negative())
            {
                return Err(Error::invalid(
                    context,
                    format!("{field} is negative"),
                    "limits on increases must be zero or more; a decrease always passes",
                ));
            }
            if let Some(t) = t
                && let (Some(w), Some(f)) = (t.warn, t.fail)
                && w > f
            {
                return Err(Error::invalid(
                    context,
                    format!("{field}: warn ({w}) is above fail ({f})"),
                    "the warning level must not exceed the failing level",
                ));
            }
        }
        if let Some(c) = &s.cost.currency {
            ballast_core::money::validate_currency(c, &format!("{context}: spec.cost.currency"))?;
        }
        if let Some(Num(m)) = s.cost.maximum_per_task
            && m < Decimal::ZERO
        {
            return Err(Error::invalid(
                context,
                "spec.cost.maximumPerTask is negative",
                "give a cost of zero or more",
            ));
        }
        if let Some(regions) = &s.data.allowed_regions {
            for r in regions {
                if r.len() != 2 || !r.bytes().all(|b| b.is_ascii_alphabetic()) {
                    return Err(Error::invalid(
                        context,
                        format!("spec.data.allowedRegions contains {r:?}"),
                        "use ISO 3166-1 alpha-2 country codes, such as GB, IE or DE",
                    ));
                }
            }
        }
        for p in &s.infrastructure.approved_mutations {
            if p.trim().is_empty() {
                return Err(Error::invalid(
                    context,
                    "spec.infrastructure.approvedMutations contains an empty pattern",
                    "remove it, or write a tool name such as `restart_deployment`",
                ));
            }
        }
        if s.evidence.minimum_runs == 0 {
            return Err(Error::invalid(
                context,
                "spec.evidence.minimumRuns is 0",
                "require at least one run",
            ));
        }
        Ok(())
    }

    /// The digest of the policy's canonical form.
    pub fn digest(&self) -> String {
        serde_json::to_value(self)
            .map(|v| ballast_core::hash::sha256_json(&v))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
apiVersion: ballast.dev/v1alpha1
kind: RegressionPolicy
metadata:
  name: production-agent
spec:
  behaviour:
    minimumSuccessRate: 0.95
    maximumNewTools: 0
    maximumRetries: 3
    allowDuplicateMutations: false
  permissions:
    allowExpandedReach: false
    allowNewPrivilegedOperations: false
  data:
    allowedRegions:
      - GB
    allowNewDestinations: false
    allowUnresolvedDestinations: false
  cost:
    currency: GBP
    maximumPerTask: 2.00
    maximumIncreasePercent: 10
    allowUnknownCosts: false
  performance:
    maximumLatencyIncreasePercent: 20
    maximumTokenIncreasePercent: 15
  evidence:
    incomplete: fail
"#;

    #[test]
    fn parses_the_documented_example() {
        let p = Policy::parse(EXAMPLE, "example").expect("parses");
        assert_eq!(p.spec.cost.maximum_per_task, Some(Num(Decimal::new(2, 0))));
        assert_eq!(
            p.spec.cost.maximum_increase_percent,
            Some(Threshold {
                warn: None,
                fail: Some(Decimal::new(10, 0))
            })
        );
        assert_eq!(p.spec.evidence.incomplete, IncompleteAction::Fail);
        assert_eq!(
            p.spec.behaviour.minimum_success_rate,
            Some(Num(Decimal::new(95, 2)))
        );
    }

    #[test]
    fn rejects_unknown_fields_everywhere() {
        let bad = EXAMPLE.replace("maximumRetries", "maximumRetires");
        let e = Policy::parse(&bad, "p").expect_err("rejected");
        assert!(e.to_string().contains("maximumRetires"), "{e}");
        let bad = EXAMPLE.replace("spec:", "spec:\n  surprise: 1");
        assert!(Policy::parse(&bad, "p").is_err());
        let bad = EXAMPLE.replace("name: production-agent", "name: x\n  owner: y");
        assert!(Policy::parse(&bad, "p").is_err());
    }

    #[test]
    fn thresholds_accept_levels() {
        let y = EXAMPLE.replace(
            "maximumIncreasePercent: 10",
            "maximumIncreasePercent: {warn: 5, fail: \"10.5\"}",
        );
        let p = Policy::parse(&y, "p").expect("parses");
        assert_eq!(
            p.spec.cost.maximum_increase_percent,
            Some(Threshold {
                warn: Some(Decimal::new(5, 0)),
                fail: Some(Decimal::new(105, 1))
            })
        );
        let y = EXAMPLE.replace(
            "maximumIncreasePercent: 10",
            "maximumIncreasePercent: {warning: 5}",
        );
        assert!(Policy::parse(&y, "p").is_err());
        let y = EXAMPLE.replace(
            "maximumIncreasePercent: 10",
            "maximumIncreasePercent: {warn: 50, fail: 10}",
        );
        assert!(Policy::parse(&y, "p").is_err());
    }

    #[test]
    fn rejects_bad_values() {
        for (from, to) in [
            ("minimumSuccessRate: 0.95", "minimumSuccessRate: 95"),
            ("currency: GBP", "currency: pounds"),
            ("- GB", "- Britain"),
            ("apiVersion: ballast.dev/v1alpha1", "apiVersion: v2"),
            ("kind: RegressionPolicy", "kind: Policy"),
            ("maximumPerTask: 2.00", "maximumPerTask: lots"),
        ] {
            let y = EXAMPLE.replace(from, to);
            assert!(Policy::parse(&y, "p").is_err(), "{to} should be rejected");
        }
    }

    #[test]
    fn digest_is_stable() {
        let a = Policy::parse(EXAMPLE, "p").expect("parses");
        let b = Policy::parse(EXAMPLE, "p").expect("parses");
        assert_eq!(a.digest(), b.digest());
    }
}
