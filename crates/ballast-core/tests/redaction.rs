//! Redaction: what is stored, and what must never be.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ballast_core::hash;
use ballast_core::redact::{NamedPattern, RedactionConfig, RedactionMode, Redactor};
use proptest::prelude::*;
use serde_json::json;

fn redactor(mode: RedactionMode) -> Redactor {
    Redactor::new(&RedactionConfig {
        mode,
        patterns: vec![],
    })
    .unwrap()
}

#[test]
fn bearer_tokens_are_redacted_whatever_their_case() {
    let r = redactor(RedactionMode::Retain);
    for text in [
        "Authorization: Bearer abcdefghijklmnop",
        "authorization: bearer abcdefghijklmnop",
        "BEARER abcdefghijklmnop==",
        "Bearer   abcdefghijklmnop.with-dots_and~tildes",
    ] {
        let (out, n, rules) = r.redact_text(text);
        assert!(!out.contains("abcdefghijklmnop"), "{text} → {out}");
        assert!(n >= 1);
        assert!(rules.contains("bearer-token"));
        assert!(out.contains("[REDACTED:bearer-token]"));
    }
}

#[test]
fn a_short_value_after_bearer_is_not_a_token() {
    let (out, n, _) = redactor(RedactionMode::Retain).redact_text("Bearer abc");
    assert_eq!(out, "Bearer abc");
    assert_eq!(n, 0);
}

#[test]
fn the_other_built_in_patterns_fire() {
    let r = redactor(RedactionMode::Retain);
    for (text, secret, rule) in [
        (
            "key AKIAIOSFODNN7EXAMPLE here",
            "AKIAIOSFODNN7EXAMPLE",
            "aws-access-key-id",
        ),
        (
            "sk-abcdefghijklmnop1234",
            "sk-abcdefghijklmnop1234",
            "anthropic-or-openai-key",
        ),
        (
            "password = hunter2hunter2",
            "hunter2hunter2",
            "secret-assignment",
        ),
        (
            "mail me at jo.bloggs+x@example.co.uk",
            "jo.bloggs+x@example.co.uk",
            "email-address",
        ),
        (
            "-----BEGIN RSA PRIVATE KEY-----\nMIIBOgIBAAJBAK\n-----END RSA PRIVATE KEY-----",
            "MIIBOgIBAAJBAK",
            "private-key",
        ),
    ] {
        let (out, _, rules) = r.redact_text(text);
        assert!(!out.contains(secret), "{rule}: {out}");
        assert!(rules.contains(rule), "{rule} not matched: {rules:?}");
    }
}

#[test]
fn ordinary_text_is_untouched() {
    let text = "Checkout p99 latency rose after deployment 41 at 09:12.";
    let (out, n, rules) = redactor(RedactionMode::Retain).redact_text(text);
    assert_eq!(out, text);
    assert_eq!(n, 0);
    assert!(rules.is_empty());
}

#[test]
fn retained_values_are_redacted_at_every_depth_but_keys_and_numbers_survive() {
    let v = json!({
        "outer": {"inner": [{"auth": "Bearer abcdefghijklmnop"}, 42, true, null]},
        "n": 1.5
    });
    let s = redactor(RedactionMode::Retain).store(&v);
    let stored = s.value.unwrap();
    assert_eq!(stored["outer"]["inner"][1], 42);
    assert_eq!(stored["outer"]["inner"][2], true);
    assert_eq!(stored["n"], 1.5);
    assert_eq!(
        stored["outer"]["inner"][0]["auth"],
        "[REDACTED:bearer-token]"
    );
    assert_eq!(s.redacted, 1);
}

#[test]
fn hash_mode_keeps_nothing_but_a_digest() {
    let v = json!({"auth": "Bearer abcdefghijklmnop"});
    let s = redactor(RedactionMode::Hash).store(&v);
    assert!(s.value.is_none());
    let digest = s.digest.unwrap();
    assert!(digest.starts_with("sha256:"));
    assert!(!digest.contains("abcdefghijklmnop"));
    assert_eq!(s.redacted, 0);
}

#[test]
fn drop_mode_keeps_not_even_a_digest() {
    let s = redactor(RedactionMode::Drop).store(&json!("anything"));
    assert!(s.value.is_none() && s.digest.is_none());
}

#[test]
fn digests_ignore_key_order_but_not_content() {
    let r = redactor(RedactionMode::Hash);
    let a = r.store(&json!({"a": 1, "b": [1, 2]})).digest;
    let b = r.store(&json!({"b": [1, 2], "a": 1})).digest;
    let c = r.store(&json!({"b": [2, 1], "a": 1})).digest;
    assert_eq!(a, b, "object key order must not matter");
    assert_ne!(a, c, "array order matters");
}

#[test]
fn the_digest_is_of_the_original_so_redaction_does_not_hide_a_change() {
    let r = redactor(RedactionMode::Retain);
    let a = r.store(&json!("Bearer aaaaaaaaaaaa")).digest;
    let b = r.store(&json!("Bearer bbbbbbbbbbbb")).digest;
    assert_ne!(a, b);
}

#[test]
fn custom_patterns_apply_after_the_built_ins() {
    let r = Redactor::new(&RedactionConfig {
        mode: RedactionMode::Retain,
        patterns: vec![NamedPattern {
            name: "ticket".into(),
            regex: r"INC-\d+".into(),
        }],
    })
    .unwrap();
    let (out, n, rules) = r.redact_text("see INC-1234 and INC-99");
    assert_eq!(out, "see [REDACTED:ticket] and [REDACTED:ticket]");
    assert_eq!(n, 2);
    assert!(rules.contains("ticket"));
}

#[test]
fn an_invalid_custom_pattern_is_a_configuration_error_with_a_hint() {
    let e = Redactor::new(&RedactionConfig {
        mode: RedactionMode::Retain,
        patterns: vec![NamedPattern {
            name: "broken".into(),
            regex: "(unclosed".into(),
        }],
    })
    .unwrap_err();
    assert_eq!(e.exit_status().code(), 2);
    assert!(e.hint().unwrap().contains("regex"));
    assert!(format!("{e}").contains("broken"));
}

#[test]
fn hashes_are_stable_and_prefixed() {
    // SHA-256 of the empty string.
    assert_eq!(
        hash::sha256(b""),
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(hash::sha256(b"abc"), hash::sha256(b"abc"));
    assert_ne!(hash::sha256(b"abc"), hash::sha256(b"abd"));
}

proptest! {
    /// Redaction is idempotent: redacting redacted text changes nothing.
    #[test]
    fn redaction_is_idempotent(text in "\\PC{0,200}") {
        let r = redactor(RedactionMode::Retain);
        let (once, _, _) = r.redact_text(&text);
        let (twice, n, _) = r.redact_text(&once);
        prop_assert_eq!(once, twice);
        prop_assert_eq!(n, 0);
    }

    /// No bearer token survives, wherever it sits in the text.
    #[test]
    fn no_bearer_token_survives(
        prefix in "([a-z]{1,8} )?",
        token in "[A-Za-z0-9]{12,40}",
        suffix in "[a-z ]{0,20}",
    ) {
        let r = redactor(RedactionMode::Retain);
        let text = format!("{prefix}Bearer {token}{suffix}");
        let (out, _, _) = r.redact_text(&text);
        prop_assert!(!out.contains(&token), "{text} → {out}");
    }

    /// Whatever is stored, the mode decides what survives.
    #[test]
    fn store_respects_the_mode(s in "\\PC{0,60}") {
        let v = json!({"k": s});
        prop_assert!(redactor(RedactionMode::Hash).store(&v).value.is_none());
        prop_assert!(redactor(RedactionMode::Hash).store(&v).digest.is_some());
        let d = redactor(RedactionMode::Drop).store(&v);
        prop_assert!(d.value.is_none() && d.digest.is_none());
        prop_assert!(redactor(RedactionMode::Retain).store(&v).value.is_some());
    }
}
