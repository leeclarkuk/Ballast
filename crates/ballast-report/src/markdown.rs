//! GitHub-flavoured Markdown for pull request comments and job summaries.

use ballast_core::compare::Comparison;
use ballast_core::finding::{CheckResult, Decision, Finding};

use crate::RenderOptions;
use crate::facts::{self, UNKNOWN};

/// Escapes text for a table cell: pipes, line breaks and HTML-significant
/// characters.
pub(crate) fn cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '|' => out.push_str("\\|"),
            '\n' | '\r' => out.push(' '),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '`' => out.push_str("\\`"),
            '@' => out.push_str("&#64;"),
            '[' | ']' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_control() => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

/// Escapes running text from traces: it stays on one line, and nothing in it
/// can become a heading, link, emphasis, HTML or an @-mention.
pub(crate) fn text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\n' | '\r' => out.push(' '),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '@' => out.push_str("&#64;"),
            '`' | '[' | ']' | '(' | ')' | '#' | '*' | '_' | '\\' | '!' | '|' | '~' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_control() => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

fn table(out: &mut String, headers: &[&str], rows: &[Vec<String>]) {
    out.push_str(&format!("| {} |\n", headers.join(" | ")));
    out.push_str(&format!("|{}\n", " --- |".repeat(headers.len())));
    for r in rows {
        let cells: Vec<String> = r.iter().map(|c| cell(c)).collect();
        out.push_str(&format!("| {} |\n", cells.join(" | ")));
    }
    out.push('\n');
}

fn headline_table(out: &mut String, c: &Comparison) {
    let mut rows = vec![facts::version_row(c)];
    rows.extend(facts::headline_rows(c));
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| vec![r.label, r.baseline, r.candidate])
        .collect();
    table(out, &["", "Baseline", "Candidate"], &rows);
}

fn cost_section(out: &mut String, c: &Comparison) {
    out.push_str("### Cost breakdown\n\n");
    let (b, k) = (&c.baseline.cost, &c.candidate.cost);
    let mut rows: Vec<Vec<String>> = facts::cost_components(c)
        .into_iter()
        .map(|(comp, bv, kv)| {
            vec![
                comp.label().to_string(),
                bv.map_or_else(
                    || "none".into(),
                    |v| ballast_core::money::format(v, &b.currency),
                ),
                kv.map_or_else(
                    || "none".into(),
                    |v| ballast_core::money::format(v, &k.currency),
                ),
            ]
        })
        .collect();
    rows.push(vec![
        "**Total**".into(),
        facts::cost_total_text(b),
        facts::cost_total_text(k),
    ]);
    table(out, &["Component", "Baseline", "Candidate"], &rows);
    let runs = c.baseline.metrics.runs.max(c.candidate.metrics.runs);
    let basis = if runs > 1 {
        format!("Totals across {runs} runs. ")
    } else {
        String::new()
    };
    out.push_str(&format!(
        "{basis}Prices: {}{}.\n",
        text(&facts::catalogue_text(c)),
        if facts::synthetic_prices(c) {
            " (**synthetic prices**, invented for demonstration)"
        } else {
            ""
        }
    ));
    let unpriced = facts::unpriced(c);
    if !unpriced.is_empty() {
        out.push_str(&format!(
            "\nUnpriced, so excluded from the known totals: {}.\n",
            text(&unpriced.join(", "))
        ));
    }
    out.push('\n');
}

fn changes_section(out: &mut String, c: &Comparison) {
    let rows: Vec<Vec<String>> = facts::delta_rows(c)
        .into_iter()
        .filter(|d| d.changed)
        .map(|d| {
            let change = d.change_text();
            vec![d.label, d.baseline, d.candidate, change]
        })
        .collect();
    if !rows.is_empty() {
        out.push_str("### Metric changes\n\n");
        table(out, &["Metric", "Baseline", "Candidate", "Change"], &rows);
    }
    if !c.changes.is_empty() {
        out.push_str("### Set changes\n\n");
        for ch in &c.changes {
            out.push_str(&format!("- {}\n", text(&facts::change_line(ch))));
        }
        out.push('\n');
    }
}

fn caveats(out: &mut String, c: &Comparison) {
    out.push_str(&format!("Evidence: {}.\n\n", facts::evidence_statement(c)));
    if !c.caveats.is_empty() {
        out.push_str("### Caveats\n\n");
        for cav in &c.caveats {
            out.push_str(&format!("- {}\n", text(cav)));
        }
        out.push('\n');
    }
}

fn finding_details(out: &mut String, f: &Finding) {
    out.push_str(&format!(
        "<details>\n<summary>{} {}: {}</summary>\n\n",
        f.decision.label(),
        text(&f.id),
        text(&f.title)
    ));
    out.push_str(&format!("{}\n\n", text(&f.explanation)));
    out.push_str(&format!(
        "- **Policy field:** {}\n- **Severity:** {}\n- **Category:** {}\n- **Evidence quality:** {}\n",
        text(&f.rule),
        f.severity.label(),
        f.category.label(),
        f.evidence_quality.label()
    ));
    out.push_str(&format!("\n**Remediation.** {}\n", text(&f.remediation)));
    if !f.evidence.is_empty() {
        out.push_str("\n**Evidence**\n\n");
        for e in &f.evidence {
            out.push_str(&format!("- {}\n", text(&facts::evidence_line(e))));
        }
    }
    out.push_str("\n</details>\n\n");
}

pub(crate) fn check(r: &CheckResult, opts: &RenderOptions) -> String {
    let c = &r.comparison;
    let mut out = format!("## Ballast: {}\n\n", text(&facts::title(c, opts)));
    out.push_str(&format!("**{}**\n\n", facts::decision_phrase(r.decision)));
    let sentences: Vec<String> = facts::closing_sentences(r)
        .iter()
        .map(|s| text(s))
        .collect();
    out.push_str(&format!("{}\n\n", sentences.join(" ")));

    headline_table(&mut out, c);

    let findings = facts::sorted_findings(r);
    let shown: Vec<&Finding> = findings
        .iter()
        .copied()
        .filter(|f| opts.verbose || f.decision != Decision::Pass)
        .collect();
    out.push_str("### Findings\n\n");
    if shown.is_empty() {
        out.push_str(&format!(
            "No findings; {} checked.\n\n",
            facts::plural(findings.len(), "policy", "policies")
        ));
    } else {
        let rows: Vec<Vec<String>> = shown
            .iter()
            .map(|f| {
                let opt = |v: &Option<String>| v.clone().unwrap_or_else(|| UNKNOWN.to_string());
                vec![
                    f.decision.label().to_string(),
                    f.id.clone(),
                    f.title.clone(),
                    opt(&f.baseline),
                    opt(&f.candidate),
                    f.threshold.clone().unwrap_or_else(|| "none".into()),
                ]
            })
            .collect();
        table(
            &mut out,
            &[
                "Decision",
                "Rule",
                "Finding",
                "Baseline",
                "Candidate",
                "Threshold",
            ],
            &rows,
        );
    }

    cost_section(&mut out, c);
    changes_section(&mut out, c);

    if !shown.is_empty() {
        out.push_str("### Evidence and remediation\n\n");
        for f in &shown {
            finding_details(&mut out, f);
        }
    }
    caveats(&mut out, c);
    out.push_str(&format!(
        "<sub>Policy: {} ({}). Generated by {}.</sub>\n",
        text(&r.policy.name),
        text(&r.policy.digest),
        text(&r.generator)
    ));
    out
}

pub(crate) fn comparison(c: &Comparison, opts: &RenderOptions) -> String {
    let mut out = format!("## Ballast: {}\n\n", text(&facts::title(c, opts)));
    out.push_str("**Comparison** (no policy applied)\n\n");
    headline_table(&mut out, c);
    cost_section(&mut out, c);
    changes_section(&mut out, c);
    caveats(&mut out, c);
    out.push_str(&format!(
        "<sub>Generated by {}.</sub>\n",
        text(&c.generator)
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_escape_pipes_and_html() {
        assert_eq!(cell("a|b"), "a\\|b");
        assert_eq!(cell("<script>x</script>"), "&lt;script&gt;x&lt;/script&gt;");
        assert_eq!(cell("one\ntwo\r"), "one two ");
        assert_eq!(cell("`x`"), "\\`x\\`");
    }

    #[test]
    fn text_escapes_markup() {
        assert_eq!(text("a & <b>"), "a &amp; &lt;b&gt;");
    }
}
