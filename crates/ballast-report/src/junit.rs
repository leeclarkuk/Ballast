//! JUnit XML: one test case per policy finding.

use ballast_core::finding::{CheckResult, Decision, Finding};

use crate::facts;

fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..='\u{10FFFF}')
}

fn escape_with(s: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|c| is_xml_char(*c)) {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\r' => out.push_str("&#13;"),
            '\n' if attribute => out.push_str("&#10;"),
            '\t' if attribute => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
    out
}

/// Escapes text content, dropping characters XML 1.0 cannot represent.
pub(crate) fn xml_text(s: &str) -> String {
    escape_with(s, false)
}

/// Escapes an attribute value, dropping characters XML 1.0 cannot represent.
pub(crate) fn xml_attr(s: &str) -> String {
    escape_with(s, true)
}

fn message(f: &Finding) -> String {
    format!("{}: {}", f.title, f.explanation)
}

fn testcase(f: &Finding) -> String {
    let open = format!(
        "    <testcase classname=\"{}\" name=\"{}\" time=\"0\"",
        xml_attr(f.category.label()),
        xml_attr(&format!("{} {}", f.id, f.title))
    );
    let body = xml_text(&facts::finding_plain(f));
    match f.decision {
        Decision::Pass => format!("{open}/>\n"),
        Decision::Fail => format!(
            "{open}>\n      <failure message=\"{}\" type=\"{}\">{body}</failure>\n    </testcase>\n",
            xml_attr(&message(f)),
            xml_attr(&f.id)
        ),
        Decision::Unknown => format!(
            "{open}>\n      <error message=\"{}\" type=\"insufficientEvidence\">{body}</error>\n    </testcase>\n",
            xml_attr(&message(f))
        ),
        Decision::Warn => {
            format!("{open}>\n      <system-out>Warning: {body}</system-out>\n    </testcase>\n")
        }
    }
}

pub(crate) fn render(r: &CheckResult) -> String {
    let n = facts::counts(r);
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!(
        "<testsuites name=\"ballast\" tests=\"{}\" failures=\"{}\" errors=\"{}\">\n",
        r.findings.len(),
        n.fail,
        n.unknown
    ));
    out.push_str(&format!(
        "  <testsuite name=\"ballast\" tests=\"{}\" failures=\"{}\" errors=\"{}\" skipped=\"0\" time=\"0\">\n",
        r.findings.len(),
        n.fail,
        n.unknown
    ));
    out.push_str("    <properties>\n");
    for (k, v) in [
        ("decision", facts::decision_phrase(r.decision)),
        ("policy", r.policy.name.as_str()),
        ("policyDigest", r.policy.digest.as_str()),
        ("generator", r.generator.as_str()),
    ] {
        out.push_str(&format!(
            "      <property name=\"{}\" value=\"{}\"/>\n",
            xml_attr(k),
            xml_attr(v)
        ));
    }
    out.push_str("    </properties>\n");
    for f in facts::sorted_findings(r) {
        out.push_str(&testcase(f));
    }
    out.push_str("  </testsuite>\n</testsuites>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_and_quotes() {
        assert_eq!(xml_text("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
        assert_eq!(xml_text("x]]>y"), "x]]&gt;y");
    }

    #[test]
    fn strips_invalid_control_characters() {
        assert_eq!(xml_text("a\u{0}b\u{1b}c\u{FFFE}d"), "abcd");
        assert_eq!(xml_text("tab\tnl\n"), "tab\tnl\n");
    }

    #[test]
    fn attributes_keep_line_breaks_as_references() {
        assert_eq!(xml_attr("a\nb\tc\r"), "a&#10;b&#9;c&#13;");
    }
}
