//! Bounded readers, parse errors and exit statuses.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ballast_core::finding::Decision;
use ballast_core::io::{self, Format, Limits};
use ballast_core::{Error, ExitStatus};
use tempfile::TempDir;

fn write(dir: &TempDir, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let p = dir.path().join(name);
    std::fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn formats_come_from_extensions_case_insensitively() {
    use std::path::Path;
    assert_eq!(Format::from_path(Path::new("a.json")), Some(Format::Json));
    assert_eq!(
        Format::from_path(Path::new("a.jsonl")),
        Some(Format::JsonLines)
    );
    assert_eq!(Format::from_path(Path::new("a.yaml")), Some(Format::Yaml));
    assert_eq!(Format::from_path(Path::new("a.yml")), Some(Format::Yaml));
    assert_eq!(Format::from_path(Path::new("a.txt")), None);
    assert_eq!(Format::from_path(Path::new("noext")), None);
}

#[test]
fn a_file_over_the_limit_is_refused_before_being_read() {
    let d = TempDir::new().unwrap();
    let p = write(&d, "big.json", &vec![b' '; 5000]);
    let e = io::read_limited(&p, 1000).unwrap_err();
    assert!(format!("{e}").contains("exceeds the limit"), "{e}");
    assert!(e.hint().unwrap().contains("--max-input-bytes"));
    assert_eq!(e.exit_status(), ExitStatus::InvalidConfiguration);
    assert!(
        io::read_limited(&p, 5000).is_ok(),
        "exactly the limit is fine"
    );
}

#[test]
fn a_missing_file_is_a_configuration_error_not_an_execution_failure() {
    let d = TempDir::new().unwrap();
    let e = io::read_limited(&d.path().join("nope.json"), 10).unwrap_err();
    assert!(matches!(e, Error::Io { .. }));
    assert_eq!(e.exit_status(), ExitStatus::InvalidConfiguration);
    assert!(e.hint().unwrap().contains("exists"));
}

#[test]
fn writing_into_a_missing_directory_is_an_execution_failure() {
    let d = TempDir::new().unwrap();
    let e = io::write_file(&d.path().join("no/such/dir/x"), b"x").unwrap_err();
    assert_eq!(e.exit_status(), ExitStatus::ExecutionFailure);
}

#[test]
fn binary_garbage_is_an_error_for_every_reader() {
    let d = TempDir::new().unwrap();
    let junk: Vec<u8> = (0..2048u32)
        .map(|i| (i.wrapping_mul(97) ^ 0xA5) as u8)
        .collect();
    let limits = Limits::default();
    for name in ["j.json", "j.jsonl"] {
        let p = write(&d, name, &junk);
        let e = io::read_trace(&p, &limits).unwrap_err();
        assert_eq!(e.exit_status(), ExitStatus::InvalidConfiguration, "{name}");
    }
    let p = write(&d, "j.yaml", &junk);
    assert!(io::load_yaml::<serde_json::Value>(&p, &limits).is_err());
}

#[test]
fn truncated_json_is_a_parse_error_naming_the_file() {
    let d = TempDir::new().unwrap();
    let p = write(
        &d,
        "t.json",
        br#"{"apiVersion": "ballast.dev/v1alpha1", "kind": "Exec"#,
    );
    let e = io::read_trace(&p, &Limits::default()).unwrap_err();
    assert!(matches!(e, Error::Parse { .. }), "{e:?}");
    assert!(format!("{e}").contains("t.json"), "{e}");
}

#[test]
fn unknown_json_fields_get_a_specific_hint() {
    #[derive(Debug, serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct Doc {
        a: u32,
    }
    let e = io::parse_json::<Doc>(r#"{"a": 1, "b": 2}"#, "doc").unwrap_err();
    assert!(format!("{e}").contains("unknown field"), "{e}");
    assert!(
        e.hint().unwrap().to_lowercase().contains("field"),
        "{:?}",
        e.hint()
    );
}

#[test]
fn yaml_errors_carry_a_hint() {
    let e = io::parse_yaml::<serde_json::Value>("a: [unterminated", "doc.yaml").unwrap_err();
    assert!(e.hint().is_some());
    assert!(format!("{e}").contains("doc.yaml"));
}

#[test]
fn every_error_variant_maps_to_a_documented_exit_status() {
    let io_err = |action| Error::Io {
        path: "p".into(),
        action,
        source: std::io::Error::other("x"),
    };
    let cases = [
        (io_err("cannot read"), 2),
        (io_err("cannot write"), 3),
        (
            Error::LimitExceeded {
                what: "w".into(),
                limit: "1".into(),
                hint: "h".into(),
            },
            2,
        ),
        (Error::parse("c", "m"), 2),
        (Error::invalid("c", "m", "h"), 2),
        (Error::Execution("e".into()), 3),
        (Error::InsufficientEvidence("e".into()), 4),
    ];
    for (e, code) in cases {
        assert_eq!(e.exit_status().code(), code, "{e:?}");
    }
}

#[test]
fn every_error_variant_but_execution_has_a_hint() {
    assert!(Error::invalid("c", "m", "h").hint().is_some());
    assert!(Error::InsufficientEvidence("x".into()).hint().is_some());
    assert!(Error::Execution("x".into()).hint().is_none());
    assert!(Error::parse("c", "m").hint().is_none());
}

#[test]
fn exit_status_codes_are_stable() {
    assert_eq!(ExitStatus::Passed.code(), 0);
    assert_eq!(ExitStatus::PolicyViolation.code(), 1);
    assert_eq!(ExitStatus::InvalidConfiguration.code(), 2);
    assert_eq!(ExitStatus::ExecutionFailure.code(), 3);
    assert_eq!(ExitStatus::InsufficientEvidence.code(), 4);
}

#[test]
fn decisions_order_and_combine() {
    use Decision::*;
    assert!(Pass < Warn && Warn < Unknown && Unknown < Fail);
    assert_eq!(Decision::combine([]), Pass);
    assert_eq!(Decision::combine([Pass, Pass]), Pass);
    assert_eq!(Decision::combine([Warn, Pass, Warn]), Warn);
    assert_eq!(Decision::combine([Warn, Unknown, Pass]), Unknown);
    assert_eq!(Decision::combine([Unknown, Fail, Warn]), Fail);
    for d in [Pass, Warn, Unknown, Fail] {
        // Only the fail-on-warn flag changes a warning.
        let plain = d.exit_status(false).code();
        let strict = d.exit_status(true).code();
        assert_eq!(plain != strict, d == Warn);
    }
}

#[test]
fn serialised_decisions_use_lower_camel_case() {
    assert_eq!(serde_json::to_string(&Decision::Fail).unwrap(), "\"fail\"");
    assert_eq!(
        serde_json::to_string(&Decision::Unknown).unwrap(),
        "\"unknown\""
    );
    assert_eq!(Decision::Warn.label(), "WARN");
}
