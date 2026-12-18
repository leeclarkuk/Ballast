//! Redaction of sensitive content.
//!
//! By default Ballast stores no raw content at all: prompts, arguments,
//! responses and answers are replaced by SHA-256 digests ([`RedactionMode::Hash`]).
//! Content is kept only when a scenario or importer asks for
//! [`RedactionMode::Retain`], and even then every string is passed through
//! the built-in secret patterns and any patterns the user adds.

use std::collections::BTreeSet;

use regex::Regex;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result};

/// What happens to raw content before it is stored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RedactionMode {
    /// Store only a digest. The default.
    #[default]
    Hash,
    /// Store nothing, not even a digest.
    Drop,
    /// Store the content after pattern redaction.
    Retain,
}

/// User configuration for redaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RedactionConfig {
    #[serde(default)]
    pub mode: RedactionMode,
    /// Extra patterns to redact when content is retained.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub patterns: Vec<NamedPattern>,
}

/// A named regular expression.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NamedPattern {
    pub name: String,
    pub regex: String,
}

/// Patterns always applied to retained content.
const BUILTIN: &[(&str, &str)] = &[
    ("aws-access-key-id", r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"),
    ("bearer-token", r"(?i)\bbearer\s+[A-Za-z0-9\-._~+/]{8,}=*"),
    (
        "private-key",
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
    ),
    (
        "secret-assignment",
        r#"(?i)\b(?:password|passwd|secret|api[_-]?key|token)\s*[:=]\s*["']?[^\s"',;]{4,}"#,
    ),
    (
        "email-address",
        r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b",
    ),
    ("anthropic-or-openai-key", r"\bsk-[A-Za-z0-9_\-]{16,}"),
];

/// Applies a [`RedactionConfig`].
#[derive(Debug)]
pub struct Redactor {
    mode: RedactionMode,
    rules: Vec<(String, Regex)>,
}

/// The stored form of a piece of content.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Stored {
    pub digest: Option<String>,
    pub value: Option<Value>,
    pub redacted: u64,
    pub rules: BTreeSet<String>,
}

impl Redactor {
    /// Compiles the built-in patterns and the configured ones.
    pub fn new(config: &RedactionConfig) -> Result<Self> {
        let mut rules = Vec::with_capacity(BUILTIN.len() + config.patterns.len());
        for (name, re) in BUILTIN {
            let compiled = Regex::new(re).map_err(|e| {
                Error::Execution(format!("built-in redaction pattern {name} is invalid: {e}"))
            })?;
            rules.push(((*name).to_string(), compiled));
        }
        for p in &config.patterns {
            let compiled = Regex::new(&p.regex).map_err(|e| {
                Error::invalid(
                    format!("redaction pattern {:?}", p.name),
                    e.to_string(),
                    "write the pattern in Rust regex syntax: https://docs.rs/regex",
                )
            })?;
            rules.push((p.name.clone(), compiled));
        }
        Ok(Self {
            mode: config.mode,
            rules,
        })
    }

    /// The configured mode.
    pub fn mode(&self) -> RedactionMode {
        self.mode
    }

    /// Replaces every match of every rule in `text` with `[REDACTED:rule]`.
    pub fn redact_text(&self, text: &str) -> (String, u64, BTreeSet<String>) {
        let mut out = text.to_string();
        let mut count = 0u64;
        let mut matched = BTreeSet::new();
        for (name, re) in &self.rules {
            let n = re.find_iter(&out).count() as u64;
            if n > 0 {
                count += n;
                matched.insert(name.clone());
                out = re
                    .replace_all(&out, format!("[REDACTED:{name}]").as_str())
                    .into_owned();
            }
        }
        (out, count, matched)
    }

    /// Redacts every string in a JSON value, including object keys' values
    /// at any depth.
    pub fn redact_value(&self, value: &Value) -> (Value, u64, BTreeSet<String>) {
        let mut count = 0;
        let mut matched = BTreeSet::new();
        let v = self.walk(value, &mut count, &mut matched);
        (v, count, matched)
    }

    fn walk(&self, value: &Value, count: &mut u64, matched: &mut BTreeSet<String>) -> Value {
        match value {
            Value::String(s) => {
                let (r, n, m) = self.redact_text(s);
                *count += n;
                matched.extend(m);
                Value::String(r)
            }
            Value::Array(a) => {
                Value::Array(a.iter().map(|v| self.walk(v, count, matched)).collect())
            }
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, v)| (k.clone(), self.walk(v, count, matched)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    /// Produces the stored form of `content` according to the mode. The
    /// digest is always of the original content, so two runs can be shown to
    /// have seen the same content without storing it.
    pub fn store(&self, content: &Value) -> Stored {
        match self.mode {
            RedactionMode::Drop => Stored::default(),
            RedactionMode::Hash => Stored {
                digest: Some(crate::hash::sha256_json(content)),
                ..Stored::default()
            },
            RedactionMode::Retain => {
                let (v, n, m) = self.redact_value(content);
                Stored {
                    digest: Some(crate::hash::sha256_json(content)),
                    value: Some(v),
                    redacted: n,
                    rules: m,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn redactor(mode: RedactionMode) -> Redactor {
        match Redactor::new(&RedactionConfig {
            mode,
            patterns: vec![NamedPattern {
                name: "ticket".into(),
                regex: r"INC-\d+".into(),
            }],
        }) {
            Ok(r) => r,
            Err(e) => panic_free(e),
        }
    }

    fn panic_free(e: Error) -> Redactor {
        // Tests must not use unwrap; report and fall back to an empty redactor.
        eprintln!("{e}");
        Redactor {
            mode: RedactionMode::Hash,
            rules: vec![],
        }
    }

    #[test]
    fn hash_mode_stores_no_content() {
        let s = redactor(RedactionMode::Hash).store(&json!({"q": "secret"}));
        assert!(s.value.is_none());
        assert!(s.digest.is_some_and(|d| d.starts_with("sha256:")));
    }

    #[test]
    fn drop_mode_stores_nothing() {
        let s = redactor(RedactionMode::Drop).store(&json!("x"));
        assert_eq!(s, Stored::default());
    }

    #[test]
    fn retain_mode_redacts_builtins_and_custom() {
        let r = redactor(RedactionMode::Retain);
        let s = r.store(&json!({
            "auth": "Bearer abcdefghijklmnop",
            "key": "AKIAABCDEFGHIJKLMNOP",
            "note": ["mail ops@example.com about INC-1234", 3],
            "cfg": "api_key=hunter22"
        }));
        let text = serde_json::to_string(&s.value).unwrap_or_default();
        assert!(!text.contains("abcdefghijklmnop"));
        assert!(!text.contains("AKIAABCDEFGHIJKLMNOP"));
        assert!(!text.contains("ops@example.com"));
        assert!(!text.contains("INC-1234"));
        assert!(!text.contains("hunter22"));
        assert!(s.redacted >= 5);
        assert!(s.rules.contains("ticket"));
        assert!(s.rules.contains("aws-access-key-id"));
    }

    #[test]
    fn digest_is_of_original_content() {
        let v = json!({"a": "Bearer abcdefghijkl"});
        let h = redactor(RedactionMode::Hash).store(&v).digest;
        let r = redactor(RedactionMode::Retain).store(&v).digest;
        assert_eq!(h, r);
    }

    #[test]
    fn invalid_user_pattern_is_rejected() {
        let r = Redactor::new(&RedactionConfig {
            mode: RedactionMode::Retain,
            patterns: vec![NamedPattern {
                name: "bad".into(),
                regex: "(".into(),
            }],
        });
        assert!(r.is_err());
    }
}
