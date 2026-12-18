//! A single self-contained HTML report: inline styles, inline SVG, no
//! external resources. The page works fully without JavaScript; the one
//! inline script only adds a theme toggle.

use std::collections::BTreeSet;

use ballast_core::compare::{Comparison, EvidenceRef, TimelineEntry};
use ballast_core::finding::{CheckResult, Decision, Finding};
use ballast_core::money;
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

use crate::RenderOptions;
use crate::facts::{self, UNKNOWN};

/// Escapes text for HTML content and attribute values.
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() && !matches!(c, '\n' | '\t') => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

const SECTIONS: [(&str, &str); 12] = [
    ("decision", "Deployment decision"),
    ("summary", "Executive summary"),
    ("comparison", "Baseline comparison"),
    ("differences", "Operational differences"),
    ("cost", "Cost breakdown"),
    ("timeline", "Execution timeline"),
    ("tools", "Tool call comparison"),
    ("permissions", "Permission changes"),
    ("destinations", "Data destination changes"),
    ("evidence", "Supporting evidence"),
    ("violations", "Policy violations"),
    ("remediation", "Remediation guidance"),
];

const LIGHT: &str = "\
--bg:#ffffff;--surface:#f5f6f8;--text:#1a1d21;--muted:#505965;--border:#d3d8de;\
--accent:#1b4fd1;--fail:#b3261e;--fail-bg:#fdecea;--warn:#7a4a00;--warn-bg:#fff3dc;\
--unknown:#6a2c9e;--unknown-bg:#f3e8fb;--pass:#17692c;--pass-bg:#e5f4e9;\
--series-b:#6b7787;--series-c:#1b4fd1;--k-model:#1b4fd1;--k-tool:#0d7a78;";

const DARK: &str = "\
--bg:#0f1216;--surface:#171b21;--text:#e7eaee;--muted:#a6afbb;--border:#2d343d;\
--accent:#8fb5ff;--fail:#ff9088;--fail-bg:#3b1815;--warn:#ffc46b;--warn-bg:#352708;\
--unknown:#d9b8ff;--unknown-bg:#2b1c3f;--pass:#80e09a;--pass-bg:#10301a;\
--series-b:#8d98a8;--series-c:#8fb5ff;--k-model:#8fb5ff;--k-tool:#5fd8d5;";

const CSS_BODY: &str = "\
*{box-sizing:border-box}
html{font-size:16px;-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--text);font-family:system-ui,-apple-system,'Segoe UI',Roboto,'Helvetica Neue',Arial,sans-serif;line-height:1.55}
a{color:var(--accent)}
:focus-visible{outline:3px solid var(--accent);outline-offset:2px;border-radius:2px}
.skip{position:absolute;left:-999px;top:0;background:var(--bg);color:var(--text);padding:.5rem 1rem;z-index:10}
.skip:focus{left:0}
.wrap{max-width:1100px;margin:0 auto;padding:2rem 1.25rem 4rem}
header.top{display:flex;flex-wrap:wrap;gap:1rem;justify-content:space-between;align-items:flex-start;border-bottom:1px solid var(--border);padding-bottom:1.25rem;margin-bottom:2rem}
h1{font-size:1.75rem;line-height:1.2;margin:0 0 .25rem;letter-spacing:-.01em}
h2{font-size:1.3rem;margin:0 0 1rem;letter-spacing:-.005em}
h3{font-size:1.05rem;margin:1.5rem 0 .5rem}
.sub{color:var(--muted);margin:0}
.layout{display:block}
nav.toc{margin-bottom:2rem}
nav.toc ol{list-style:none;margin:0;padding:0;display:flex;flex-wrap:wrap;gap:.25rem .75rem;font-size:.9rem}
nav.toc h2{font-size:.8rem;text-transform:uppercase;letter-spacing:.08em;color:var(--muted);margin:0 0 .5rem}
@media (min-width:960px){
.layout{display:grid;grid-template-columns:200px minmax(0,1fr);gap:2.5rem}
nav.toc{position:sticky;top:1.5rem;align-self:start;margin:0}
nav.toc ol{display:block}
nav.toc li{margin:.15rem 0}
}
section{margin:0 0 3rem;scroll-margin-top:1rem}
.banner{border:1px solid var(--border);border-left-width:8px;border-radius:8px;padding:1.5rem;background:var(--surface)}
.banner.fail{border-color:var(--fail);background:var(--fail-bg)}
.banner.warn{border-color:var(--warn);background:var(--warn-bg)}
.banner.unknown{border-color:var(--unknown);background:var(--unknown-bg)}
.banner.pass{border-color:var(--pass);background:var(--pass-bg)}
.banner h2{margin-bottom:.75rem}
.status{font-size:1.75rem;font-weight:700;margin:0 0 .5rem;letter-spacing:.01em}
.counts{display:flex;flex-wrap:wrap;gap:.5rem 1.5rem;margin:1rem 0 0;padding:0;list-style:none;font-variant-numeric:tabular-nums}
.badge{display:inline-block;font-size:.75rem;font-weight:700;letter-spacing:.06em;padding:.1rem .5rem;border-radius:4px;border:1px solid currentColor;vertical-align:middle;white-space:nowrap}
.badge.fail{color:var(--fail);background:var(--fail-bg)}
.badge.warn{color:var(--warn);background:var(--warn-bg)}
.badge.unknown{color:var(--unknown);background:var(--unknown-bg)}
.badge.pass{color:var(--pass);background:var(--pass-bg)}
.badge.basis,.badge.new,.badge.synthetic{color:var(--text);background:var(--surface);border-color:var(--border)}
.badge.new{color:var(--warn);background:var(--warn-bg);border-color:var(--warn)}
.badge.synthetic{color:var(--unknown);border-color:var(--unknown);background:var(--unknown-bg)}
.scroll{overflow-x:auto;margin:0 0 1rem}
table{border-collapse:collapse;width:100%;font-size:.95rem}
caption{text-align:left;font-weight:600;padding:.25rem 0 .5rem;color:var(--muted)}
th,td{text-align:left;padding:.5rem .75rem;border-bottom:1px solid var(--border);vertical-align:top}
thead th{border-bottom:2px solid var(--border);font-size:.8rem;text-transform:uppercase;letter-spacing:.05em;color:var(--muted)}
tbody th{font-weight:600}
td.num,th.num{text-align:right;font-variant-numeric:tabular-nums}
tbody tr:nth-child(even){background:var(--surface)}
code{font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:.9em;overflow-wrap:anywhere}
.muted{color:var(--muted)}
details{margin:.75rem 0}
summary{cursor:pointer;font-weight:600}
.evidence-item{border:1px solid var(--border);border-radius:8px;padding:1rem 1.25rem;margin:0 0 1rem}
.evidence-item h3{margin-top:0}
ul.plain{padding-left:1.25rem}
figure{margin:0 0 1rem}
figcaption{color:var(--muted);font-size:.9rem;margin-bottom:.5rem}
svg{max-width:100%;height:auto;display:block}
svg text{fill:var(--text);font-family:inherit;font-size:12px}
svg .mut{fill:var(--muted)}
svg .grid{stroke:var(--border);stroke-width:1}
svg .sb{fill:var(--series-b)}
svg .sc{fill:var(--series-c)}
svg .km{fill:var(--k-model)}
svg .kt{fill:var(--k-tool)}
svg .bad{stroke:var(--fail);stroke-width:2}
svg .mutation{stroke:var(--warn);stroke-width:2.5;stroke-dasharray:5 3}
svg .hatch-bg{fill:var(--fail-bg)}
svg .hatch-line{stroke:var(--fail);stroke-width:2}
.legend{display:flex;flex-wrap:wrap;gap:.25rem 1.25rem;font-size:.85rem;color:var(--muted);margin:.5rem 0 0;padding:0;list-style:none}
.sw{display:inline-block;width:.9rem;height:.9rem;border-radius:2px;vertical-align:-.1rem;margin-right:.35rem}
.sw.b{background:var(--series-b)}.sw.c{background:var(--series-c)}.sw.m{background:var(--k-model)}.sw.t{background:var(--k-tool)}
.sw.f{background:repeating-linear-gradient(45deg,var(--fail-bg),var(--fail-bg) 3px,var(--fail) 3px,var(--fail) 5px);border:2px solid var(--fail)}
.sw.u{border:2.5px dashed var(--warn)}
button.theme{font:inherit;font-size:.85rem;color:var(--text);background:var(--surface);border:1px solid var(--border);border-radius:6px;padding:.35rem .75rem;cursor:pointer}
button.theme[hidden]{display:none}
footer{border-top:1px solid var(--border);padding-top:1.25rem;color:var(--muted);font-size:.9rem}
footer p{margin:.25rem 0}
@media print{.skip,button.theme,nav.toc{display:none}.layout{display:block}}
";

fn css() -> String {
    format!(
        ":root{{color-scheme:light dark;{LIGHT}}}\n\
         @media (prefers-color-scheme:dark){{:root:not([data-theme=\"light\"]){{{DARK}}}}}\n\
         :root[data-theme=\"light\"]{{color-scheme:light;{LIGHT}}}\n\
         :root[data-theme=\"dark\"]{{color-scheme:dark;{DARK}}}\n\
         {CSS_BODY}"
    )
}

const SCRIPT: &str = "(function(){var r=document.documentElement,b=document.getElementById('theme');if(!b){return;}b.hidden=false;b.addEventListener('click',function(){var t=r.getAttribute('data-theme');var dark=t?t==='dark':window.matchMedia('(prefers-color-scheme: dark)').matches;r.setAttribute('data-theme',dark?'light':'dark');});})();";

fn decision_class(d: Decision) -> &'static str {
    match d {
        Decision::Fail => "fail",
        Decision::Warn => "warn",
        Decision::Unknown => "unknown",
        Decision::Pass => "pass",
    }
}

fn badge(d: Decision) -> String {
    format!(
        "<span class=\"badge {}\">{}</span>",
        decision_class(d),
        d.label()
    )
}

fn basis_badge(b: ballast_core::evidence::Basis) -> String {
    format!(
        "<span class=\"badge basis\" title=\"{}\">{}</span>",
        esc(b.meaning()),
        esc(b.label())
    )
}

/// Builds a table inside a focusable scroll region. Cells are HTML that the
/// caller has already escaped. The first column is the row header.
fn table(caption: &str, headers: &[&str], num_cols: &[usize], rows: &[Vec<String>]) -> String {
    let mut o = format!(
        "<div class=\"scroll\" role=\"region\" aria-label=\"{}\" tabindex=\"0\">\n<table>\n<caption>{}</caption>\n<thead><tr>",
        esc(caption),
        esc(caption)
    );
    for (i, h) in headers.iter().enumerate() {
        let class = if num_cols.contains(&i) {
            " class=\"num\""
        } else {
            ""
        };
        o.push_str(&format!("<th scope=\"col\"{class}>{}</th>", esc(h)));
    }
    o.push_str("</tr></thead>\n<tbody>\n");
    for r in rows {
        o.push_str("<tr>");
        for (i, c) in r.iter().enumerate() {
            if i == 0 {
                o.push_str(&format!("<th scope=\"row\">{c}</th>"));
            } else if num_cols.contains(&i) {
                o.push_str(&format!("<td class=\"num\">{c}</td>"));
            } else {
                o.push_str(&format!("<td>{c}</td>"));
            }
        }
        o.push_str("</tr>\n");
    }
    o.push_str("</tbody>\n</table>\n</div>\n");
    o
}

fn section(o: &mut String, id: &str, title: &str, body: &str) {
    o.push_str(&format!(
        "<section id=\"{id}\" aria-labelledby=\"h-{id}\">\n<h2 id=\"h-{id}\">{}</h2>\n{body}</section>\n",
        esc(title)
    ));
}

fn code(s: &str) -> String {
    format!("<code>{}</code>", esc(s))
}

fn opt(v: &Option<String>) -> String {
    v.as_deref().map_or_else(|| UNKNOWN.to_string(), esc)
}

// -------------------------------------------------------------- sections

fn decision_section(r: &CheckResult) -> String {
    let n = facts::counts(r);
    let class = decision_class(r.decision);
    format!(
        "<div class=\"banner {class}\">\n<p class=\"status\">{} {}</p>\n<p>{}</p>\n\
         <ul class=\"counts\" aria-label=\"Policy results\"><li><strong>{}</strong> failed</li><li><strong>{}</strong> warned</li><li><strong>{}</strong> unknown</li><li><strong>{}</strong> passed</li></ul>\n</div>\n",
        badge(r.decision),
        esc(facts::decision_headline(r.decision)),
        esc(&r.summary.headline),
        n.fail,
        n.warn,
        n.unknown,
        n.pass
    )
}

fn summary_section(r: &CheckResult) -> String {
    let mut o = String::from("<p>");
    o.push_str(
        &facts::executive_summary(r)
            .iter()
            .map(|s| esc(s))
            .collect::<Vec<_>>()
            .join(" "),
    );
    o.push_str("</p>\n");
    o
}

fn comparison_section(c: &Comparison) -> String {
    let mut rows = vec![facts::version_row(c)];
    rows.extend(facts::headline_rows(c));
    let rows: Vec<Vec<String>> = rows
        .into_iter()
        .map(|r| vec![esc(&r.label), esc(&r.baseline), esc(&r.candidate)])
        .collect();
    table(
        "Headline comparison",
        &["Measure", "Baseline", "Candidate"],
        &[1, 2],
        &rows,
    )
}

fn differences_section(c: &Comparison) -> String {
    let rows: Vec<Vec<String>> = facts::delta_rows(c)
        .into_iter()
        .map(|d| {
            vec![
                esc(&d.label),
                esc(&d.baseline),
                esc(&d.candidate),
                esc(&d.absolute),
                esc(&d.percent),
                esc(&d.note),
            ]
        })
        .collect();
    let mut o = if rows.is_empty() {
        "<p class=\"muted\">No metric differences were recorded.</p>\n".to_string()
    } else {
        table(
            "Metric differences",
            &[
                "Metric",
                "Baseline",
                "Candidate",
                "Difference",
                "Change",
                "Note",
            ],
            &[1, 2, 3, 4],
            &rows,
        )
    };
    if !c.changes.is_empty() {
        o.push_str("<h3>Set changes</h3>\n<ul class=\"plain\">\n");
        for ch in &c.changes {
            o.push_str(&format!("<li>{}</li>\n", esc(&facts::change_line(ch))));
        }
        o.push_str("</ul>\n");
    }
    o
}

fn f64_of(d: Decimal) -> f64 {
    d.to_f64().unwrap_or(0.0)
}

/// A horizontal bar chart comparing baseline and candidate amounts.
fn cost_chart(c: &Comparison) -> String {
    let (b, k) = (&c.baseline.cost, &c.candidate.cost);
    let mut rows: Vec<(String, Option<Decimal>, Option<Decimal>, bool)> = facts::cost_components(c)
        .into_iter()
        .map(|(comp, bv, kv)| (comp.label().to_string(), bv, kv, false))
        .collect();
    rows.push(("Total".into(), b.total, k.total, true));
    let max = rows
        .iter()
        .flat_map(|r| [r.1, r.2])
        .flatten()
        .map(f64_of)
        .fold(0.0_f64, f64::max);
    let (label_w, plot_w, row_h) = (170.0, 560.0, 44.0);
    let height = rows.len() as f64 * row_h + 8.0;
    let mut o = format!(
        "<figure>\n<figcaption id=\"cost-fig\">Cost by component, baseline and candidate. The table above gives every figure.</figcaption>\n\
         <svg viewBox=\"0 0 960 {height:.0}\" role=\"img\" aria-labelledby=\"cost-fig\">\n"
    );
    for (i, (label, bv, kv, total)) in rows.iter().enumerate() {
        let y = 4.0 + i as f64 * row_h;
        let weight = if *total { " font-weight=\"700\"" } else { "" };
        o.push_str(&format!(
            "<text x=\"0\" y=\"{:.1}\"{weight}>{}</text>\n",
            y + 24.0,
            esc(label)
        ));
        for (j, (v, cur, class, who)) in [
            (bv, &b.currency, "sb", "Baseline"),
            (kv, &k.currency, "sc", "Candidate"),
        ]
        .into_iter()
        .enumerate()
        {
            let by = y + j as f64 * 18.0 + 2.0;
            let text = match v {
                Some(v) => {
                    let w = if max > 0.0 {
                        f64_of(*v) / max * plot_w
                    } else {
                        0.0
                    };
                    o.push_str(&format!(
                        "<rect class=\"{class}\" x=\"{label_w}\" y=\"{by:.1}\" width=\"{:.1}\" height=\"14\"><title>{who}: {}</title></rect>\n",
                        w.max(1.0),
                        esc(&money::format(*v, cur))
                    ));
                    format!("{who} {}", money::format(*v, cur))
                }
                None => format!("{who} {}", if *total { "unknown" } else { "none" }),
            };
            let tx = label_w
                + match v {
                    Some(v) if max > 0.0 => f64_of(*v) / max * plot_w + 8.0,
                    _ => 8.0,
                };
            o.push_str(&format!(
                "<text x=\"{tx:.1}\" y=\"{:.1}\">{}</text>\n",
                by + 11.5,
                esc(&text)
            ));
        }
    }
    o.push_str("</svg>\n<ul class=\"legend\"><li><span class=\"sw b\"></span>Baseline</li><li><span class=\"sw c\"></span>Candidate</li></ul>\n</figure>\n");
    o
}

fn cost_section(c: &Comparison) -> String {
    let (b, k) = (&c.baseline.cost, &c.candidate.cost);
    let mut o = String::new();
    o.push_str(&format!(
        "<p>Prices: {}. {}</p>\n",
        esc(&facts::catalogue_text(c)),
        if facts::synthetic_prices(c) {
            "<span class=\"badge synthetic\">Synthetic prices</span> These prices are invented for demonstration and are not real."
        } else {
            ""
        }
    ));
    let runs = c.baseline.metrics.runs.max(c.candidate.metrics.runs);
    if runs > 1 {
        o.push_str(&format!(
            "<p class=\"muted\">Amounts are totals across {runs} runs.</p>\n"
        ));
    }
    let mut rows: Vec<Vec<String>> = facts::cost_components(c)
        .into_iter()
        .map(|(comp, bv, kv)| {
            let change = match (bv, kv) {
                (Some(x), Some(y)) => {
                    let d = y - x;
                    let s = money::format(d, &k.currency);
                    esc(&if d > Decimal::ZERO {
                        format!("+{s}")
                    } else {
                        s
                    })
                }
                _ => String::new(),
            };
            vec![
                esc(comp.label()),
                bv.map_or_else(|| "none".into(), |v| esc(&money::format(v, &b.currency))),
                kv.map_or_else(|| "none".into(), |v| esc(&money::format(v, &k.currency))),
                change,
            ]
        })
        .collect();
    rows.push(vec![
        "<strong>Total</strong>".into(),
        esc(&facts::cost_total_text(b)),
        esc(&facts::cost_total_text(k)),
        String::new(),
    ]);
    o.push_str(&table(
        "Cost by component",
        &["Component", "Baseline", "Candidate", "Difference"],
        &[1, 2, 3],
        &rows,
    ));
    let unpriced = facts::unpriced(c);
    if !unpriced.is_empty() {
        o.push_str(&format!(
            "<p>Unpriced, so excluded from the known totals: {}.</p>\n",
            esc(&unpriced.join(", "))
        ));
    }
    o.push_str(&cost_chart(c));
    o
}

fn short(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let t: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{t}\u{2026}")
    }
}

fn is_failure(e: &TimelineEntry) -> bool {
    e.status != "success"
}

/// A Gantt-style chart of one run's timeline.
fn gantt(id: &str, who: &str, entries: &[TimelineEntry]) -> String {
    let total = entries
        .iter()
        .map(|e| e.start_ms.saturating_add(e.duration_ms))
        .max()
        .unwrap_or(0)
        .max(1) as f64;
    let (gutter, plot_w, row_h, top) = (270.0, 660.0, 22.0, 6.0);
    let axis_y = top + entries.len() as f64 * row_h + 4.0;
    let height = axis_y + 24.0;
    let mut o = format!(
        "<figure>\n<figcaption id=\"tl-{id}\">{} timeline, first run. Each row is one call; the table below lists the same data.</figcaption>\n\
         <svg viewBox=\"0 0 960 {height:.0}\" role=\"img\" aria-labelledby=\"tl-{id}\">\n\
         <defs><pattern id=\"hatch-{id}\" width=\"6\" height=\"6\" patternUnits=\"userSpaceOnUse\" patternTransform=\"rotate(45)\"><rect class=\"hatch-bg\" width=\"6\" height=\"6\"/><line class=\"hatch-line\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"6\"/></pattern></defs>\n",
        esc(who)
    );
    for i in 0..=2 {
        let x = gutter + plot_w * f64::from(i) / 2.0;
        let ms = (total * f64::from(i) / 2.0).round();
        o.push_str(&format!(
            "<line class=\"grid\" x1=\"{x:.1}\" y1=\"{top}\" x2=\"{x:.1}\" y2=\"{axis_y:.1}\"/>\n<text class=\"mut\" x=\"{x:.1}\" y=\"{:.1}\" text-anchor=\"{}\">{ms:.0} ms</text>\n",
            axis_y + 16.0,
            match i {
                0 => "start",
                2 => "end",
                _ => "middle",
            }
        ));
    }
    for (i, e) in entries.iter().enumerate() {
        let y = top + i as f64 * row_h;
        let x = gutter + e.start_ms as f64 / total * plot_w;
        let w = (e.duration_ms as f64 / total * plot_w).max(3.0);
        let mut notes = Vec::new();
        if e.mutation {
            notes.push("mutation".to_string());
        }
        if is_failure(e) {
            notes.push(e.status.clone());
        }
        let label = if notes.is_empty() {
            format!("{} {}", e.seq, e.name)
        } else {
            format!("{} {} [{}]", e.seq, e.name, notes.join(", "))
        };
        let kind = if e.kind == "model" { "km" } else { "kt" };
        let mut class = kind.to_string();
        let mut fill = String::new();
        if is_failure(e) {
            class = "bad".into();
            fill = format!(" fill=\"url(#hatch-{id})\"");
        }
        if e.mutation {
            class.push_str(" mutation");
        }
        o.push_str(&format!(
            "<text x=\"0\" y=\"{:.1}\"><title>{}</title>{}</text>\n<rect class=\"{class}\"{fill} x=\"{x:.1}\" y=\"{:.1}\" width=\"{w:.1}\" height=\"14\" rx=\"2\"><title>{}</title></rect>\n",
            y + 14.0,
            esc(&label),
            esc(&short(&label, 40)),
            y + 3.0,
            esc(&format!(
                "{} {} {}: starts {} ms, lasts {} ms, {}",
                e.kind, e.name, e.seq, e.start_ms, e.duration_ms, e.status
            ))
        ));
    }
    o.push_str("</svg>\n</figure>\n");
    o
}

fn timeline_table(who: &str, entries: &[TimelineEntry]) -> String {
    let rows: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            vec![
                e.seq.to_string(),
                e.start_ms.to_string(),
                e.duration_ms.to_string(),
                esc(&e.kind),
                code(&e.name),
                esc(&e.status),
                e.attempt.to_string(),
                if e.mutation {
                    "yes".into()
                } else {
                    "no".into()
                },
                e.resource.as_deref().map_or_else(String::new, code),
                e.destination
                    .as_deref()
                    .map_or_else(String::new, |d| match &e.region {
                        Some(r) => format!("{} ({})", code(d), esc(r)),
                        None => code(d),
                    }),
                basis_badge(e.basis),
            ]
        })
        .collect();
    table(
        &format!("{who} timeline, first run"),
        &[
            "Seq",
            "Start (ms)",
            "Duration (ms)",
            "Kind",
            "Name",
            "Status",
            "Attempt",
            "Mutation",
            "Resource",
            "Destination",
            "Basis",
        ],
        &[0, 1, 2, 6],
        &rows,
    )
}

fn timeline_section(c: &Comparison) -> String {
    let mut o = String::new();
    for (id, who, t) in [
        ("b", "Baseline", &c.baseline),
        ("c", "Candidate", &c.candidate),
    ] {
        o.push_str(&format!("<h3>{who}</h3>\n"));
        if t.timeline.is_empty() {
            o.push_str("<p class=\"muted\">No timeline was recorded.</p>\n");
            continue;
        }
        o.push_str(&gantt(id, who, &t.timeline));
        if t.timeline_truncated {
            o.push_str("<p class=\"muted\">The timeline was cut short for display.</p>\n");
        }
        o.push_str(&format!(
            "<details><summary>{who} timeline as a table</summary>\n{}</details>\n",
            timeline_table(who, &t.timeline)
        ));
    }
    o.push_str(
        "<ul class=\"legend\"><li><span class=\"sw m\"></span>Model call</li><li><span class=\"sw t\"></span>Tool call</li>\
         <li><span class=\"sw f\"></span>Failed call (labelled with its status)</li><li><span class=\"sw u\"></span>Mutation (labelled \"mutation\")</li></ul>\n",
    );
    o
}

fn tools_section(c: &Comparison) -> String {
    let (b, k) = (
        &c.baseline.metrics.tool_call_counts,
        &c.candidate.metrics.tool_call_counts,
    );
    let names: BTreeSet<&String> = b.keys().chain(k.keys()).collect();
    if names.is_empty() {
        return "<p class=\"muted\">No tool calls were recorded.</p>\n".into();
    }
    let rows: Vec<Vec<String>> = names
        .into_iter()
        .map(|n| {
            let (x, y) = (b.get(n).copied(), k.get(n).copied());
            let change = match (x, y) {
                (None, Some(_)) => "new".to_string(),
                (Some(_), None) => "removed".to_string(),
                (Some(x), Some(y)) if y > x => format!("+{}", y - x),
                (Some(x), Some(y)) if y < x => format!("-{}", x - y),
                _ => "no change".to_string(),
            };
            vec![
                code(n),
                x.map_or_else(|| "0".into(), |v| v.to_string()),
                y.map_or_else(|| "0".into(), |v| v.to_string()),
                esc(&change),
            ]
        })
        .collect();
    let runs = c.baseline.metrics.runs.max(c.candidate.metrics.runs);
    let mut o = table(
        "Tool calls by tool",
        &["Tool", "Baseline", "Candidate", "Change"],
        &[1, 2],
        &rows,
    );
    if runs > 1 {
        o.push_str(&format!(
            "<p class=\"muted\">Counts are totals across {runs} runs.</p>\n"
        ));
    }
    o
}

fn permissions_section(c: &Comparison) -> String {
    let rows: Vec<Vec<String>> = c
        .changes
        .iter()
        .filter(|ch| facts::is_permission_change(ch))
        .map(|ch| {
            let basis = ch
                .evidence
                .iter()
                .map(|e| e.basis)
                .min_by_key(|b| b.strength())
                .map_or_else(String::new, basis_badge);
            vec![
                esc(facts::kind_word(ch.kind)),
                esc(&ch.subject),
                code(&ch.item),
                ch.detail.as_deref().map_or_else(String::new, esc),
                basis,
            ]
        })
        .collect();
    if rows.is_empty() {
        return "<p class=\"muted\">No permission changes were found.</p>\n".into();
    }
    table(
        "Permission changes",
        &["Change", "Kind", "Item", "Detail", "Basis"],
        &[],
        &rows,
    )
}

fn destinations_section(c: &Comparison) -> String {
    let (b, k) = (
        &c.baseline.metrics.destinations,
        &c.candidate.metrics.destinations,
    );
    let hosts: BTreeSet<&String> = b.keys().chain(k.keys()).collect();
    if hosts.is_empty() {
        return "<p class=\"muted\">No data destinations were recorded.</p>\n".into();
    }
    let rows: Vec<Vec<String>> = hosts
        .into_iter()
        .map(|h| {
            let (x, y) = (b.get(h), k.get(h));
            let info = y.or(x);
            let status = match (x, y) {
                (None, Some(_)) => "<span class=\"badge new\">new</span>".to_string(),
                (Some(_), None) => "removed".to_string(),
                _ => "unchanged".to_string(),
            };
            vec![
                code(h),
                info.and_then(|d| d.region.as_deref())
                    .map_or_else(|| UNKNOWN.to_string(), esc),
                info.map_or_else(String::new, |d| {
                    esc(&d
                        .data_classes
                        .iter()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", "))
                }),
                x.map_or(0, |d| d.calls).to_string(),
                y.map_or(0, |d| d.calls).to_string(),
                status,
            ]
        })
        .collect();
    table(
        "Destinations data was sent to",
        &[
            "Host",
            "Region",
            "Data classes",
            "Baseline calls",
            "Candidate calls",
            "Status",
        ],
        &[3, 4],
        &rows,
    )
}

fn evidence_list(items: &[EvidenceRef]) -> String {
    let mut o = String::from("<ul class=\"plain\">\n");
    for e in items {
        let mut place = e.side.label().to_string();
        if let Some(r) = e.run {
            place.push_str(&format!(", run {r}"));
        }
        if let Some(s) = e.seq {
            place.push_str(&format!(", event {s}"));
        }
        o.push_str(&format!(
            "<li>{} <span class=\"muted\">({})</span> {}</li>\n",
            esc(&e.summary),
            esc(&place),
            basis_badge(e.basis)
        ));
    }
    o.push_str("</ul>\n");
    o
}

fn evidence_section(r: &CheckResult) -> String {
    let problems: Vec<&Finding> = facts::sorted_findings(r)
        .into_iter()
        .filter(|f| f.decision != Decision::Pass)
        .collect();
    if problems.is_empty() {
        return "<p class=\"muted\">There are no findings to support.</p>\n".into();
    }
    let mut o = String::new();
    for f in problems {
        o.push_str(&format!(
            "<article class=\"evidence-item\">\n<h3>{} {} {}</h3>\n<p>{}</p>\n",
            badge(f.decision),
            code(&f.id),
            esc(&f.title),
            esc(&f.explanation)
        ));
        o.push_str(&format!(
            "<p class=\"muted\">Evidence quality: {}</p>\n",
            basis_badge(f.evidence_quality)
        ));
        if f.evidence.is_empty() {
            o.push_str("<p class=\"muted\">No evidence references were attached.</p>\n");
        } else {
            o.push_str(&evidence_list(&f.evidence));
        }
        o.push_str("</article>\n");
    }
    o
}

fn violations_section(r: &CheckResult) -> String {
    let rows: Vec<Vec<String>> = facts::sorted_findings(r)
        .into_iter()
        .map(|f| {
            vec![
                badge(f.decision),
                code(&f.id),
                esc(&f.title),
                esc(f.severity.label()),
                esc(f.category.label()),
                opt(&f.baseline),
                opt(&f.candidate),
                f.threshold.as_deref().map_or_else(|| "none".into(), esc),
            ]
        })
        .collect();
    if rows.is_empty() {
        return "<p class=\"muted\">The policy produced no findings.</p>\n".into();
    }
    table(
        "Every policy result",
        &[
            "Decision",
            "Rule",
            "Finding",
            "Severity",
            "Category",
            "Baseline",
            "Candidate",
            "Threshold",
        ],
        &[],
        &rows,
    )
}

fn remediation_section(r: &CheckResult) -> String {
    let problems: Vec<&Finding> = facts::sorted_findings(r)
        .into_iter()
        .filter(|f| f.decision != Decision::Pass)
        .collect();
    if problems.is_empty() {
        return "<p>Nothing needs fixing.</p>\n".into();
    }
    let mut o = String::from("<ol>\n");
    for f in problems {
        o.push_str(&format!(
            "<li><strong>{}</strong> {}: {}</li>\n",
            esc(&f.id),
            esc(&f.title),
            esc(&f.remediation)
        ));
    }
    o.push_str("</ol>\n");
    o
}

fn footer(r: &CheckResult) -> String {
    let c = &r.comparison;
    let mut o = String::from("<footer>\n");
    o.push_str(&format!(
        "<p>Generated by {}. Policy: {} (digest {}).</p>\n<p>Baseline trace {}; candidate trace {}.</p>\n<p>Evidence: {}.</p>\n",
        esc(&r.generator),
        esc(&r.policy.name),
        code(&r.policy.digest),
        code(&c.baseline.trace_id),
        code(&c.candidate.trace_id),
        esc(&facts::evidence_statement(c))
    ));
    for cav in &c.caveats {
        o.push_str(&format!("<p>Caveat: {}</p>\n", esc(cav)));
    }
    o.push_str("<p>Generated offline. No external resources.</p>\n</footer>\n");
    o
}

pub(crate) fn render(r: &CheckResult, opts: &RenderOptions) -> String {
    let c = &r.comparison;
    // Only the one inline script, identified by its digest, may run.
    let script_hash = ballast_core::hash::sha256_base64(SCRIPT.as_bytes());
    let title = facts::title(c, opts);
    let mut o = String::with_capacity(64 * 1024);
    o.push_str(&format!(
        "<!DOCTYPE html>\n<html lang=\"en-GB\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'sha256-{script_hash}'\">\n\
         <meta name=\"color-scheme\" content=\"light dark\">\n\
         <meta name=\"generator\" content=\"{}\">\n\
         <title>Ballast: {} ({})</title>\n<style>\n{}</style>\n</head>\n<body>\n",
        esc(&r.generator),
        esc(&title),
        esc(facts::decision_phrase(r.decision)),
        css()
    ));
    o.push_str("<a class=\"skip\" href=\"#main\">Skip to the report</a>\n<div class=\"wrap\">\n");
    o.push_str(&format!(
        "<header class=\"top\">\n<div>\n<h1>Ballast: {}</h1>\n<p class=\"sub\">{} {} compared with {} {}. Scenario {}.</p>\n</div>\n\
         <button type=\"button\" class=\"theme\" id=\"theme\" hidden>Switch light or dark theme</button>\n</header>\n",
        esc(&title),
        esc(&c.baseline.agent.name),
        esc(&c.baseline.agent.version),
        esc(&c.candidate.agent.name),
        esc(&c.candidate.agent.version),
        esc(&c.candidate.scenario.id)
    ));
    o.push_str("<div class=\"layout\">\n<nav class=\"toc\" aria-label=\"Contents\">\n<h2>Contents</h2>\n<ol>\n");
    for (id, name) in SECTIONS {
        o.push_str(&format!("<li><a href=\"#{id}\">{}</a></li>\n", esc(name)));
    }
    o.push_str("</ol>\n</nav>\n<main id=\"main\">\n");

    let bodies = [
        decision_section(r),
        summary_section(r),
        comparison_section(c),
        differences_section(c),
        cost_section(c),
        timeline_section(c),
        tools_section(c),
        permissions_section(c),
        destinations_section(c),
        evidence_section(r),
        violations_section(r),
        remediation_section(r),
    ];
    for ((id, name), body) in SECTIONS.iter().zip(bodies.iter()) {
        section(&mut o, id, name, body);
    }
    o.push_str("</main>\n</div>\n");
    o.push_str(&footer(r));
    o.push_str(&format!(
        "</div>\n<script>{SCRIPT}</script>\n</body>\n</html>\n"
    ));
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_hostile_text() {
        assert_eq!(
            esc("<script>alert(\"x\")</script>"),
            "&lt;script&gt;alert(&quot;x&quot;)&lt;/script&gt;"
        );
        assert_eq!(esc("a&b'c"), "a&amp;b&#39;c");
        assert_eq!(esc("x]]>y"), "x]]&gt;y");
        assert_eq!(esc("a\u{0}b\u{1b}c"), "a\u{fffd}b\u{fffd}c");
        assert_eq!(esc("line\nbreak"), "line\nbreak");
    }

    #[test]
    fn shortens_long_labels() {
        assert_eq!(short("abcdef", 4), "abc\u{2026}");
        assert_eq!(short("abc", 4), "abc");
    }
}
