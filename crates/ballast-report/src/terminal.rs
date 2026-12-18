//! Calm, readable terminal output.

use ballast_core::compare::Comparison;
use ballast_core::finding::{CheckResult, Decision};

use crate::RenderOptions;
use crate::facts::{self, Row};

/// ANSI styling, applied only when colour is on.
#[derive(Clone, Copy)]
struct Paint(bool);

impl Paint {
    fn wrap(self, code: &str, s: &str) -> String {
        if self.0 && !s.is_empty() {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }

    fn bold(self, s: &str) -> String {
        self.wrap("1", s)
    }

    fn dim(self, s: &str) -> String {
        self.wrap("2", s)
    }

    fn decision(self, d: Decision, s: &str) -> String {
        let code = match d {
            Decision::Fail => "1;31",
            Decision::Warn => "33",
            Decision::Unknown => "35",
            Decision::Pass => "32",
        };
        self.wrap(code, s)
    }
}

fn width(s: &str) -> usize {
    s.chars().count()
}

fn pad(s: &str, w: usize) -> String {
    format!("{s}{}", " ".repeat(w.saturating_sub(width(s))))
}

const INDENT: &str = "  ";
const WRAP: usize = 96;

fn header(c: &Comparison, opts: &RenderOptions, p: Paint) -> String {
    format!(
        "\n{INDENT}{}  \u{b7}  {}\n\n",
        p.bold("BALLAST"),
        facts::title(c, opts)
    )
}

/// A two-column comparison table with computed widths.
fn table(rows: &[Row], p: Paint) -> String {
    let lw = rows.iter().map(|r| width(&r.label)).max().unwrap_or(0);
    let bw = rows
        .iter()
        .map(|r| width(&r.baseline))
        .max()
        .unwrap_or(0)
        .max(width("Baseline"));
    let mut out = format!(
        "{INDENT}{}  {}  {}\n",
        pad("", lw),
        p.dim(&pad("Baseline", bw)),
        p.dim("Candidate")
    );
    for r in rows {
        out.push_str(&format!(
            "{INDENT}{}  {}  {}\n",
            pad(&r.label, lw),
            pad(&r.baseline, bw),
            r.candidate
        ));
    }
    out
}

fn headline_table(c: &Comparison, p: Paint) -> String {
    let mut rows = vec![facts::version_row(c)];
    rows.extend(facts::headline_rows(c));
    table(&rows, p)
}

fn wrapped(text: &str, indent: &str, width: usize, p: Paint, dim: bool) -> String {
    let mut out = String::new();
    for line in facts::wrap(text, width.saturating_sub(indent.len()).max(30)) {
        let line = if dim { p.dim(&line) } else { line };
        out.push_str(&format!("{indent}{line}\n"));
    }
    out
}

fn footer(c: &Comparison, p: Paint, hint: bool) -> String {
    let mut text = format!("Evidence: {}.", facts::evidence_statement(c));
    if hint {
        text.push_str(" Add --verbose for evidence and remediation.");
    }
    let mut out = wrapped(&text, INDENT, WRAP, p, true);
    if !c.caveats.is_empty() {
        out.push('\n');
        out.push_str(&format!("{INDENT}{}\n", p.dim("Caveats")));
        for cav in &c.caveats {
            // Hang continuation lines under the text, not the bullet.
            let hang = format!("{INDENT}    ");
            for (i, line) in facts::wrap(cav, WRAP.saturating_sub(hang.len()).max(30))
                .iter()
                .enumerate()
            {
                let lead = if i == 0 {
                    format!("{INDENT}  \u{b7} ")
                } else {
                    hang.clone()
                };
                out.push_str(&format!("{lead}{}\n", p.dim(line)));
            }
        }
    }
    out
}

pub(crate) fn check(r: &CheckResult, opts: &RenderOptions) -> String {
    let p = Paint(opts.color);
    let c = &r.comparison;
    let mut out = header(c, opts, p);
    out.push_str(&headline_table(c, p));
    out.push('\n');

    let all = facts::sorted_findings(r);
    let shown: Vec<_> = all
        .iter()
        .copied()
        .filter(|f| opts.verbose || f.decision != Decision::Pass)
        .collect();

    if shown.is_empty() {
        let n = facts::plural(all.len(), "policy", "policies");
        out.push_str(&format!("{INDENT}No findings; {n} checked.\n"));
    } else {
        let lw = shown
            .iter()
            .map(|f| width(f.decision.label()))
            .max()
            .unwrap_or(4);
        let tw = shown.iter().map(|f| width(&f.title)).max().unwrap_or(0);
        let detail_indent = " ".repeat(INDENT.len() + lw + 3);
        for f in &shown {
            let label = f.decision.label();
            let detail = facts::finding_detail(f);
            let lead = INDENT.len() + lw + 3 + tw + 3;
            let avail = WRAP.saturating_sub(lead).max(28);
            let detail_lines = facts::wrap(&detail, avail);
            let cont = " ".repeat(lead);
            let mut line = format!(
                "{INDENT}{}{}   {}",
                p.decision(f.decision, label),
                " ".repeat(lw - width(label)),
                if detail.is_empty() {
                    f.title.clone()
                } else {
                    let mut d = String::new();
                    for (i, l) in detail_lines.iter().enumerate() {
                        if i > 0 {
                            d.push('\n');
                            d.push_str(&cont);
                        }
                        d.push_str(&p.dim(l));
                    }
                    format!("{}   {d}", pad(&f.title, tw))
                }
            );
            line.push('\n');
            out.push_str(&line);
            if opts.verbose {
                out.push_str(&finding_detail(f, &detail_indent, p));
            }
        }
    }

    out.push_str(&format!(
        "\n{INDENT}{}\n\n",
        p.decision(r.decision, &p.bold(facts::decision_headline(r.decision)))
    ));
    for s in facts::closing_sentences(r) {
        out.push_str(&wrapped(&s, INDENT, WRAP, p, false));
    }
    out.push('\n');
    out.push_str(&footer(c, p, !opts.verbose));
    out
}

fn finding_detail(f: &ballast_core::finding::Finding, indent: &str, p: Paint) -> String {
    let mut out = String::new();
    let meta = format!(
        "{} \u{b7} {} \u{b7} severity {} \u{b7} {} \u{b7} evidence {}",
        f.id,
        f.rule,
        f.severity.label(),
        f.category.label(),
        f.evidence_quality.label()
    );
    out.push_str(&wrapped(&meta, indent, WRAP, p, true));
    out.push_str(&wrapped(&f.explanation, indent, WRAP, p, false));
    out.push_str(&wrapped(
        &format!("Remediation: {}", f.remediation),
        indent,
        WRAP,
        p,
        false,
    ));
    for e in &f.evidence {
        out.push_str(&wrapped(
            &format!("\u{b7} {}", facts::evidence_line(e)),
            indent,
            WRAP,
            p,
            true,
        ));
    }
    out.push('\n');
    out
}

pub(crate) fn comparison(c: &Comparison, opts: &RenderOptions) -> String {
    let p = Paint(opts.color);
    let mut out = header(c, opts, p);
    out.push_str(&headline_table(c, p));
    out.push_str(&format!("\n{INDENT}{}\n\n", p.bold("CHANGES")));

    let rows: Vec<_> = facts::delta_rows(c)
        .into_iter()
        .filter(|d| opts.verbose || d.changed)
        .collect();
    let mut any = false;
    if !rows.is_empty() {
        any = true;
        let lw = rows.iter().map(|d| width(&d.label)).max().unwrap_or(0);
        let bw = rows.iter().map(|d| width(&d.baseline)).max().unwrap_or(0);
        let cw = rows.iter().map(|d| width(&d.candidate)).max().unwrap_or(0);
        for d in &rows {
            let change = if d.changed {
                d.change_text()
            } else {
                "no change".to_string()
            };
            out.push_str(&format!(
                "{INDENT}{}  {}  \u{2192}  {}  {}\n",
                pad(&d.label, lw),
                pad(&d.baseline, bw),
                pad(&d.candidate, cw),
                p.dim(&change)
            ));
        }
    }
    if !c.changes.is_empty() {
        if any {
            out.push('\n');
        }
        any = true;
        for ch in &c.changes {
            out.push_str(&format!("{INDENT}{}\n", facts::change_line(ch)));
        }
    }
    if !any {
        out.push_str(&format!("{INDENT}No differences found.\n"));
    }
    out.push('\n');
    out.push_str(&footer(c, p, false));
    out
}
