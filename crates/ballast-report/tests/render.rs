mod common;

use ballast_report::{Format, RenderOptions, render_check, render_comparison};
use common::{comparison, failing, hostile, passing, unknown_cost};

fn plain() -> RenderOptions {
    RenderOptions::default()
}

fn check(r: &ballast_core::finding::CheckResult, f: Format, o: &RenderOptions) -> String {
    render_check(r, f, o).unwrap_or_else(|e| format!("ERROR: {e}"))
}

// ------------------------------------------------------------- snapshots

#[test]
fn terminal_failing() {
    insta::assert_snapshot!(check(&failing(), Format::Terminal, &plain()));
}

#[test]
fn terminal_failing_verbose() {
    let o = RenderOptions {
        verbose: true,
        ..plain()
    };
    insta::assert_snapshot!(check(&failing(), Format::Terminal, &o));
}

#[test]
fn terminal_passing() {
    insta::assert_snapshot!(check(&passing(), Format::Terminal, &plain()));
}

#[test]
fn terminal_unknown_cost() {
    insta::assert_snapshot!(check(&unknown_cost(), Format::Terminal, &plain()));
}

#[test]
fn terminal_comparison() {
    let s = render_comparison(&comparison(), Format::Terminal, &plain()).unwrap_or_default();
    insta::assert_snapshot!(s);
}

#[test]
fn markdown_failing() {
    insta::assert_snapshot!(check(&failing(), Format::Markdown, &plain()));
}

#[test]
fn markdown_comparison() {
    let s = render_comparison(&comparison(), Format::Markdown, &plain()).unwrap_or_default();
    insta::assert_snapshot!(s);
}

#[test]
fn sarif_failing() {
    insta::assert_snapshot!(check(&failing(), Format::Sarif, &plain()));
}

#[test]
fn junit_failing() {
    insta::assert_snapshot!(check(&failing(), Format::Junit, &plain()));
}

#[test]
fn html_failing() {
    insta::assert_snapshot!(check(&failing(), Format::Html, &plain()));
}

#[test]
fn json_has_trailing_newline_and_round_trips() {
    let s = check(&failing(), Format::Json, &plain());
    assert!(s.ends_with("}\n"));
    let back: Result<ballast_core::finding::CheckResult, _> = serde_json::from_str(&s);
    assert_eq!(back.ok(), Some(failing()));
}

// ----------------------------------------------------------------- terminal

#[test]
fn terminal_has_no_ansi_without_colour() {
    let o = RenderOptions {
        verbose: true,
        color: false,
        ..plain()
    };
    assert!(!check(&failing(), Format::Terminal, &o).contains('\u{1b}'));
}

#[test]
fn terminal_has_ansi_with_colour_and_keeps_labels() {
    let o = RenderOptions {
        color: true,
        ..plain()
    };
    let s = check(&failing(), Format::Terminal, &o);
    assert!(s.contains("\u{1b}["));
    for label in ["FAIL", "WARN", "UNKNOWN", "DEPLOYMENT BLOCKED"] {
        assert!(s.contains(label), "missing {label}");
    }
}

#[test]
fn terminal_headlines_follow_the_decision() {
    use ballast_core::finding::Decision::*;
    for (d, text) in [
        (Fail, "DEPLOYMENT BLOCKED"),
        (Unknown, "INSUFFICIENT EVIDENCE"),
        (Warn, "DEPLOYMENT ALLOWED WITH WARNINGS"),
        (Pass, "DEPLOYMENT ALLOWED"),
    ] {
        let mut r = passing();
        r.decision = d;
        assert!(
            check(&r, Format::Terminal, &plain()).contains(text),
            "{text}"
        );
    }
}

#[test]
fn terminal_default_hides_passes_and_verbose_shows_them() {
    let quiet = check(&failing(), Format::Terminal, &plain());
    assert!(!quiet.contains("Task success preserved"));
    let loud = check(
        &failing(),
        Format::Terminal,
        &RenderOptions {
            verbose: true,
            ..plain()
        },
    );
    assert!(loud.contains("Task success preserved"));
    assert!(loud.contains("Remediation:"));
}

#[test]
fn terminal_sentences_come_from_the_data() {
    let s = check(&failing(), Format::Terminal, &plain());
    assert!(s.contains("Both agents completed their task."));
    assert!(s.contains("The candidate violated 3 operational policies."));
    let mut r = failing();
    r.comparison.candidate.metrics.success_rate = Some(ballast_core::Decimal::ZERO);
    let s = check(&r, Format::Terminal, &plain());
    assert!(!s.contains("Both agents"));
    assert!(s.contains("baseline 100%, candidate 0%"));
}

#[test]
fn unknown_values_render_as_unknown() {
    let s = check(&unknown_cost(), Format::Terminal, &plain());
    assert!(s.contains("unknown"));
    let h = check(&unknown_cost(), Format::Html, &plain());
    assert!(h.contains("unknown (at least"));
}

#[test]
fn several_runs_are_labelled_per_run() {
    let mut r = failing();
    r.comparison.candidate.metrics.runs = 5;
    r.comparison.candidate.metrics.tool_calls_per_run = Some(ballast_core::Decimal::new(125, 1));
    let s = check(&r, Format::Terminal, &plain());
    assert!(s.contains("Tool calls (per run)"));
    assert!(s.contains("12.5"));
}

// ------------------------------------------------------------ comparison API

#[test]
fn comparison_rejects_formats_that_need_a_policy() {
    for f in [Format::Sarif, Format::Junit, Format::Html] {
        let e = render_comparison(&comparison(), f, &plain());
        let msg = e.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(msg.contains("policy check result"), "{msg}");
    }
    assert!(render_comparison(&comparison(), Format::Json, &plain()).is_ok());
}

#[test]
fn comparison_terminal_lists_changes_without_a_decision() {
    let s = render_comparison(&comparison(), Format::Terminal, &plain()).unwrap_or_default();
    assert!(s.contains("CHANGES"));
    assert!(s.contains("baseline is zero"));
    assert!(s.contains("added destination: paste.example.com (US)"));
    assert!(!s.contains("DEPLOYMENT"));
}

#[test]
fn format_parsing_accepts_aliases_and_lists_choices() {
    for (s, f) in [
        ("terminal", Format::Terminal),
        ("text", Format::Terminal),
        ("JSON", Format::Json),
        ("md", Format::Markdown),
        ("markdown", Format::Markdown),
        ("sarif", Format::Sarif),
        ("junit", Format::Junit),
        ("html", Format::Html),
    ] {
        assert_eq!(s.parse::<Format>().ok(), Some(f), "{s}");
    }
    let msg = "pdf"
        .parse::<Format>()
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    for choice in [
        "terminal", "text", "json", "markdown", "md", "sarif", "junit", "html",
    ] {
        assert!(msg.contains(choice), "{msg}");
    }
}

// ------------------------------------------------------------------- SARIF

#[test]
fn sarif_levels_counts_and_fingerprints() {
    let s = check(&failing(), Format::Sarif, &plain());
    let v: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
    assert_eq!(v["version"], "2.1.0");
    let run = &v["runs"][0];
    assert_eq!(run["tool"]["driver"]["name"], "Ballast");
    assert_eq!(
        run["tool"]["driver"]["informationUri"],
        "https://github.com/leeclarkuk/Ballast"
    );
    let results = run["results"].as_array().cloned().unwrap_or_default();
    assert_eq!(results.len(), 5, "passes are not results");
    let level = |n: &str| results.iter().filter(|r| r["level"] == n).count();
    assert_eq!((level("error"), level("warning"), level("note")), (3, 1, 1));
    assert_eq!(
        run["tool"]["driver"]["rules"].as_array().map(Vec::len),
        Some(6)
    );
    for r in &results {
        assert!(r["partialFingerprints"]["ballastFingerprint/v1"].is_string());
        assert_eq!(
            r["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
            "policies/production.yaml"
        );
        assert_eq!(
            r["locations"][0]["physicalLocation"]["region"]["startLine"],
            1
        );
    }
    assert_eq!(
        check(&failing(), Format::Sarif, &plain()),
        s,
        "deterministic"
    );
}

#[test]
fn sarif_falls_back_to_ballast_yaml() {
    let mut r = failing();
    r.policy.path = None;
    assert!(check(&r, Format::Sarif, &plain()).contains("\"uri\": \"ballast.yaml\""));
}

// ------------------------------------------------------------------- JUnit

#[test]
fn junit_counts_match() {
    let s = check(&failing(), Format::Junit, &plain());
    assert!(s.contains("<testsuite name=\"ballast\" tests=\"6\" failures=\"3\" errors=\"1\""));
    assert_eq!(s.matches("<testcase ").count(), 6);
    assert_eq!(s.matches("<failure ").count(), 3);
    assert_eq!(s.matches("<error ").count(), 1);
    assert_eq!(s.matches("<system-out>").count(), 1);
}

// ----------------------------------------------------------------- hostility

#[test]
fn hostile_strings_never_break_out() {
    let r = hostile();
    let html = check(&r, Format::Html, &plain());
    assert!(!html.contains("<script>alert"));
    assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    assert!(!html.contains('\u{0}'));
    // The only script element is the theme toggle.
    assert_eq!(html.matches("<script").count(), 1);

    let xml = check(&r, Format::Junit, &plain());
    assert!(!xml.contains("<script>"));
    assert!(!xml.contains("]]>"));
    assert!(!xml.contains('\u{0}') && !xml.contains('\u{1b}'));

    let md = check(&r, Format::Markdown, &plain());
    assert!(!md.contains("<script>"));
    for line in md.lines().filter(|l| l.starts_with("| FAIL")) {
        // Six cells, so seven unescaped pipes.
        let unescaped = line.replace("\\|", "").matches('|').count();
        assert_eq!(unescaped, 7, "{line}");
    }
}

// ---------------------------------------------------------------------- HTML

#[test]
fn html_is_self_contained_and_accessible() {
    let h = check(&failing(), Format::Html, &plain());
    assert!(h.starts_with("<!DOCTYPE html>"));
    assert!(h.contains("lang=\"en-GB\""));
    assert!(h.contains("<meta charset=\"utf-8\">"));
    assert!(h.contains("name=\"viewport\""));
    assert!(h.contains("Content-Security-Policy"));
    assert!(h.contains("default-src 'none'"));
    assert!(
        !h.contains("http://") && !h.contains("https://"),
        "no remote references"
    );
    for bad in ["src=\"http", "href=\"http", "@import", "url(http", "<link "] {
        assert!(!h.contains(bad), "{bad}");
    }
    assert!(h.contains("prefers-color-scheme:dark"));
    assert!(h.contains("data-theme=\"dark\"") && h.contains("data-theme=\"light\""));
    assert!(h.contains("Synthetic prices"));
    assert!(h.contains("<caption>"));
    assert!(h.contains("scope=\"col\"") && h.contains("scope=\"row\""));
    assert!(h.contains("Generated offline. No external resources."));
    assert!(h.contains("<span class=\"badge new\">new</span>"));
    for (id, _) in [
        ("decision", 0),
        ("summary", 0),
        ("comparison", 0),
        ("differences", 0),
        ("cost", 0),
        ("timeline", 0),
        ("tools", 0),
        ("permissions", 0),
        ("destinations", 0),
        ("evidence", 0),
        ("violations", 0),
        ("remediation", 0),
    ] {
        assert!(h.contains(&format!("<section id=\"{id}\"")), "{id}");
    }
    assert_eq!(
        h,
        check(&failing(), Format::Html, &plain()),
        "deterministic"
    );
}

#[test]
fn html_timeline_marks_failures_and_mutations_in_text() {
    let h = check(&failing(), Format::Html, &plain());
    assert!(h.contains("restart_deployment [mutation]"));
    assert!(h.contains("http_post [error]"));
    assert!(h.contains("<details><summary>Candidate timeline as a table</summary>"));
}

#[test]
fn write_sample_report_when_asked() {
    if let Ok(path) = std::env::var("BALLAST_SAMPLE_REPORT") {
        let html = check(&failing(), Format::Html, &plain());
        assert!(std::fs::write(&path, html).is_ok(), "cannot write {path}");
    }
}
