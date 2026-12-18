# Security policy

## Reporting a vulnerability

Please report suspected vulnerabilities privately, using GitHub's private vulnerability reporting for this repository: open the repository's **Security** tab and choose **Report a vulnerability**. Do not open a public issue or pull request for a security problem.

Include what you ran, what you expected, what happened, and the smallest input that shows it (a trace, scenario, policy, catalogue or OTLP file, with sensitive values removed). Say which version you used (`ballast version`).

This is a small open-source project run by volunteers. We will acknowledge a report as soon as we can and keep you informed, but we make no promise of a response time. We will credit reporters who wish it, once a fix is released.

## Supported versions

Ballast is at version 0.1.0 and its document formats are `v1alpha1`. Only the latest release, and the `main` branch, receive security fixes. There are no long-term support branches.

## What Ballast is, from a security point of view

Ballast reads files and writes files and an exit status. It does not run agents, call models or tools, execute any code from its inputs, or open network connections. Its reports are produced offline.

That makes the interesting question not "what can Ballast do to the world?" but "what can a hostile input do to Ballast, and to the people who read its output?"

## Threat model

### Inputs are untrusted

Treat every file Ballast reads as potentially hostile: traces, scenarios, policies, pricing catalogues, OpenTelemetry exports, and the JSON output of Plimsoll, Bonded and Lift. In a pull-request pipeline, a contributor controls the candidate trace and may control the scenarios and the policy file.

| Threat | Mitigation |
|---|---|
| Resource exhaustion through a huge file | Explicit limits on document size (256 MiB), JSON Lines file size (4 GiB), a single JSON Lines record (16 MiB), runs per trace (10,000), events per run (1,000,000) and spans per OpenTelemetry import (100,000). Files are read with a hard cap, even if they grow while being read |
| Malformed or unexpected structure | Every document type rejects unknown fields. Parsing and validation errors name the file and the problem. Structural invariants of a trace are checked: run numbering, event order and retry references |
| Code execution through a document | There is none. Documents contain data only. Ballast has no templating, no scripting, no plugins and no expressions, and it starts no other programs |
| Memory unsafety | `unsafe` code is forbidden across the workspace. `unwrap`, `expect` and `panic!` are denied outside tests |
| Arithmetic overflow | Money uses checked decimal arithmetic. An overflow makes an item unpriced, and sums saturate instead of panicking |
| Catastrophic regular expressions | Redaction patterns use Rust's `regex` crate, which does not backtrack catastrophically. A user-supplied pattern is compiled once and a bad one is an error |
| Cross-site scripting through reports | Every value from an input is HTML-escaped in the HTML report (a test covers hostile markup), the XML in JUnit reports is escaped, and the HTML report carries a Content Security Policy (`default-src 'none'; style-src 'unsafe-inline'; img-src data:; script-src 'unsafe-inline'`) so a browser will not load anything from elsewhere. The only script in the report is Ballast's own, and toggles the colour theme |
| Data exfiltration by Ballast itself | Ballast has no network code. `--offline` records the intent for pipelines but changes nothing, as there is nothing to turn off |
| Secrets in traces | Content is hashed by default, so prompts, arguments, responses and answers are not stored. See below |

### Redaction

By default a trace holds SHA-256 digests in place of content. A scenario can choose `retain` to keep tool-call arguments, after matching them against built-in patterns (AWS access key identifiers, bearer tokens, PEM private keys, secret assignments such as `password=…`, email addresses and `sk-` style API keys) and any patterns you add. Each match becomes `[REDACTED:name]`.

Know the limits:

- Pattern redaction catches common shapes and misses the rest. It is not a guarantee.
- In `retain` mode, the digest is of the original, un-redacted content. A short or guessable secret can be recovered from its digest by guessing. Use `drop` mode, which stores nothing, if that matters.
- Reports can contain tool names, resources, host names, regions and counts from traces. Treat a report as having the sensitivity of the trace it came from.

### Known gaps

We list these so you can judge the risk:

- **Scenario size is bounded before simulation.** `ballast record` computes the worst-case number of events a scenario can produce (every call retried to the limit) and refuses it if that exceeds `--max-events-per-run` (default 1,000,000) or `--max-total-events` (default 20,000,000), so a small hostile scenario cannot exhaust memory. Simulation time is bounded by the same figures; run untrusted inputs with environment resource limits as well.
- **Traces are held in memory.** Memory use is proportional to the size of the inputs, within the limits above.
- **The HTML report uses an inline script.** The Content Security Policy allows inline scripts, because the report is a single file. Escaping, not the policy, is what prevents injected script from running.
- **Upstream formats.** The adapters accept unknown fields from Plimsoll, Bonded and Lift output. A tool that emits a hostile value in a field Ballast reads will have that value shown, escaped, in a report.
- **Supply chain.** Ballast depends on a small set of crates ([ADR 0008](docs/design-decisions/0008-dependency-choices.md)). CI audits them against the RustSec advisory database. We do not yet publish signed binaries or a software bill of materials.

### Out of scope

- Vulnerabilities in the agents Ballast compares, or in Plimsoll, Bonded, Lift or any OpenTelemetry tool. Report those to their projects.
- A policy that is too lax. A policy decides what is acceptable. Ballast enforces what you write.
- A malicious user who can already alter the policy, the pricing catalogue or the command line of your pipeline. They can already make a gate pass.

## Safe use

- Keep policies and pricing catalogues under review, in version control, with the same care as the pipeline that runs them. A pull request that changes the policy can weaken the gate.
- Prefer `hash` or `drop` redaction.
- Do not put credentials in an MCP server's `endpoint` in a scenario or trace.
- Run Ballast in CI with no secrets in its environment. It does not need any.
