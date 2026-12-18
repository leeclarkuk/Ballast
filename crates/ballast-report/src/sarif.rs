//! SARIF 2.1.0 for code scanning.

use ballast_core::Result;
use ballast_core::finding::{CheckResult, Decision, Finding};
use ballast_core::io::to_json_pretty;
use serde_json::{Map, Value, json};

const SCHEMA: &str = "https://json.schemastore.org/sarif-2.1.0.json";
const INFORMATION_URI: &str = "https://github.com/leeclarkuk/Ballast";
const FALLBACK_URI: &str = "ballast.yaml";

fn level(d: Decision) -> &'static str {
    match d {
        Decision::Fail => "error",
        Decision::Warn => "warning",
        Decision::Unknown | Decision::Pass => "note",
    }
}

fn decision_name(d: Decision) -> &'static str {
    match d {
        Decision::Pass => "pass",
        Decision::Warn => "warn",
        Decision::Unknown => "unknown",
        Decision::Fail => "fail",
    }
}

fn properties(f: &Finding) -> Value {
    let mut p = Map::new();
    p.insert("decision".into(), json!(decision_name(f.decision)));
    p.insert("severity".into(), json!(f.severity.label()));
    p.insert("category".into(), json!(f.category.label()));
    for (key, value) in [
        ("baseline", &f.baseline),
        ("candidate", &f.candidate),
        ("threshold", &f.threshold),
    ] {
        if let Some(v) = value {
            p.insert(key.into(), json!(v));
        }
    }
    p.insert("evidenceQuality".into(), json!(f.evidence_quality.label()));
    Value::Object(p)
}

pub(crate) fn render(r: &CheckResult) -> Result<String> {
    // One rule per distinct id, in order of first appearance.
    let mut rule_ids: Vec<&str> = Vec::new();
    let mut rules = Vec::new();
    for f in &r.findings {
        if !rule_ids.contains(&f.id.as_str()) {
            rule_ids.push(&f.id);
            rules.push(json!({
                "id": f.id,
                "shortDescription": { "text": f.title },
                "help": { "text": f.remediation },
                "properties": { "category": f.category.label() },
            }));
        }
    }

    let uri = r.policy.path.as_deref().unwrap_or(FALLBACK_URI);
    let results: Vec<Value> = r
        .findings
        .iter()
        .filter(|f| f.decision != Decision::Pass)
        .map(|f| {
            let index = rule_ids.iter().position(|id| *id == f.id).unwrap_or(0);
            json!({
                "ruleId": f.id,
                "ruleIndex": index,
                "level": level(f.decision),
                "message": { "text": f.explanation },
                "locations": [{
                    "physicalLocation": {
                        "artifactLocation": { "uri": uri },
                        "region": { "startLine": 1 },
                    }
                }],
                "partialFingerprints": { "ballastFingerprint/v1": f.fingerprint },
                "properties": properties(f),
            })
        })
        .collect();

    let doc = json!({
        "$schema": SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": {
                "driver": {
                    "name": "Ballast",
                    "informationUri": INFORMATION_URI,
                    "version": ballast_core::VERSION,
                    "rules": rules,
                }
            },
            "results": results,
        }],
    });
    to_json_pretty(&doc)
}
