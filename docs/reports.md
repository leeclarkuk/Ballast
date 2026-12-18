# Reports

`ballast check` produces a `CheckResult`: the decision, a finding for every enabled rule, and the comparison they are based on. Every report format is a pure function of that result. There is no clock, no network and no randomness in rendering, so the same result always gives the same bytes. No value is invented: anything the data does not contain is shown as "unknown".

| Format | Name | Best for |
|---|---|---|
| Terminal | `terminal` (or `text`) | Reading at a console |
| JSON | `json` | Other programs; keeping the result to render or explain later |
| Markdown | `markdown` (or `md`) | Pull request comments and job summaries |
| SARIF 2.1.0 | `sarif` | Code scanning dashboards |
| JUnit XML | `junit` | CI test dashboards |
| HTML | `html` | A full, shareable, offline report |

## Producing reports

```sh
# The main output, to standard output or a file.
ballast check --baseline baseline.json --candidate candidate.json --policy ballast.yaml
ballast check ... --format json --output results.json

# Several reports in one run. --report is repeatable.
ballast check ... --report html=report.html --report sarif=results.sarif --report junit=junit.xml

# Render a saved result later, in any format.
ballast report --input results.json --format markdown --output report.md
```

- `ballast report` defaults to HTML. `ballast check` defaults to terminal.
- `ballast report` accepts a `CheckResult` or a `Comparison` written with `--format json`. A comparison can be rendered as terminal, JSON or Markdown only: SARIF, JUnit and HTML describe policy findings, so they need a policy check result.
- Reports written to a file, and reports written by `--report`, never contain colour codes.
- `--verbose` adds passing policies and each finding's explanation, remediation and evidence to the terminal output. Without it, the terminal output says how to get them.
- `ballast demo --output-dir DIR` writes a complete set of examples.

## JSON

The `CheckResult` and `Comparison` documents themselves, pretty-printed, as defined by [`check-result.schema.json`](../schemas/check-result.schema.json) and [`comparison.schema.json`](../schemas/comparison.schema.json). This is the format to parse. The terminal output is for people and its wording can change.

A `CheckResult` has:

| Field | Meaning |
|---|---|
| `apiVersion`, `kind`, `generator` | `ballast.dev/v1alpha1`, `CheckResult`, and `ballast <version>` |
| `decision` | `pass`, `warn`, `unknown` or `fail` |
| `summary` | Counts of `passed`, `warned`, `failed` and `unknown`, and a one-sentence `headline` |
| `policy` | The policy's `name`, `digest` and `path` |
| `findings` | One per enabled rule, including passes, worst first |
| `comparison` | The complete comparison: metrics, set changes, cost reports, timelines, evidence assessment and caveats |

A finding has the rule `id` and `fingerprint`; the policy field it reads (`rule`); `title`, `category`, `decision` and `severity`; `baseline`, `candidate`, `absoluteDifference`, `percentDifference` and `threshold` as display strings; an `explanation`; a `remediation`; a list of `evidence` references (the side, run and event, a summary, and a basis); and `evidenceQuality`, the weakest basis among them.

Decimals are written as strings, so no precision is lost.

## Terminal

The terminal report starts with a table of the headline figures for both versions, then one line per finding that did not pass, the decision, and the caveats. Colour marks decisions, but is never the only signal: every line begins with the word `FAIL`, `WARN`, `UNKNOWN` or `PASS`. Colour is used only when standard output is a terminal, `--no-color` is not given, and `NO_COLOR` is not set. `--color always` forces it.

The demo output in the [README](../README.md) is a terminal report.

## Markdown

GitHub-flavoured Markdown, suited to a pull request comment or a job summary: the decision, the headline table, a findings table, the cost breakdown, metric changes, set changes (new tools, destinations and so on), evidence and remediation, and caveats.

## SARIF

SARIF 2.1.0, for tools such as GitHub code scanning.

- Each distinct rule becomes a SARIF rule, with its title as the short description and its remediation as help.
- Only findings that did not pass become results.
- Levels: `fail` is `error`, `warn` is `warning`, and `unknown` is `note`.
- Each result has `partialFingerprints.ballastFingerprint/v1`, the finding's stable fingerprint, so a consumer can follow a finding between runs.
- Each result's properties carry the decision, severity, category, baseline, candidate, threshold and evidence quality.
- The location of every result is **the policy file**, at line 1, because a finding is about a policy rather than a line of source. The path is the one you gave to `--policy`. If you use code scanning, pass a path relative to the repository root, such as `--policy ballast.yaml`, or the upload may not match a file in the repository. If no policy path is recorded, `ballast.yaml` is used.

`unknown` appearing only as a `note` means SARIF cannot distinguish "could not decide" from a low-priority note. If the difference matters, use the exit status.

## JUnit

JUnit XML, with one test case per finding, so a CI dashboard can show each rule.

| Decision | Test case |
|---|---|
| `pass` | Passes |
| `fail` | A `<failure>` with the rule identifier as its type |
| `unknown` | An `<error>` of type `insufficientEvidence` |
| `warn` | Passes, with a `<system-out>` that begins "Warning:" |

The test suite records the decision, the policy name and digest, and the generator as properties. Times are always 0, because nothing here is timed.

## HTML

One self-contained document: the sections are the decision, executive summary, baseline comparison, operational differences and set changes, cost breakdown, execution timelines, tool call comparison, permission changes, data destination changes, supporting evidence, policy violations and remediation guidance, and caveats.

It is safe to open and to attach to a ticket or a pull request:

- **Offline and self-contained.** It loads nothing: no fonts, scripts, images or stylesheets from elsewhere. It says so in its footer.
- **A restrictive content security policy.** A `<meta>` tag sets `default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'unsafe-inline'`, so a browser will refuse to fetch anything from the network. The inline style and script are the report's own: the script only toggles the light and dark theme.
- **Escaped text.** Every value from a trace, policy or scenario is HTML-escaped before it is written, because those files are untrusted input. A unit test covers hostile markup.
- **Light and dark** colour schemes, a theme toggle and a print-friendly layout. The document is in British English and has `lang="en-GB"`.

The content security policy is a second layer behind escaping, not a substitute. Do not open a report from a source you do not trust any more carelessly than any other HTML file.

## Caveats in every report

Reports carry the caveats of the comparison: that both traces are simulated, if they are, and that costs are estimated with synthetic prices, if they are. A report that omitted them would overstate what the result shows.
