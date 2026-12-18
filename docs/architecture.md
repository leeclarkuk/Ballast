# Architecture

This document describes how Ballast is organised and why. For a one-page summary see [ARCHITECTURE.md](../ARCHITECTURE.md). The reasons for particular choices are in [design-decisions/](design-decisions/).

## Shape

Ballast is a command-line program written in Rust. It reads documents (scenarios, traces, policies, pricing catalogues), computes, and writes documents (traces, results, reports) and an exit status. It never opens a network connection, never reads the clock for a result, and never runs the agent it is judging.

## Crate map

There are eight crates in the workspace, under `crates/`.

| Crate | Responsibility | Depends on |
|---|---|---|
| `ballast-core` | The shared vocabulary: the execution trace, the evidence basis, comparison and finding types, money, bounded readers and writers, redaction, digests, errors and exit statuses | (no Ballast crate) |
| `ballast-cost` | The pricing catalogue document and the decimal cost engine | core |
| `ballast-replay` | The scenario document, the deterministic simulator and the replay engine | core |
| `ballast-diff` | Metrics and the comparison of two traces | core, cost |
| `ballast-policy` | The policy document, the 28 rules and the decision | core |
| `ballast-report` | Terminal, JSON, Markdown, SARIF, JUnit and HTML renderers | core |
| `ballast-integrations` | Adapters for Plimsoll, Bonded, Lift and OpenTelemetry GenAI spans | core |
| `ballast-cli` | The `ballast` binary: argument parsing, the commands and the demo | all of the above |

### Dependency graph

An arrow means "depends on". Every crate also depends on the third-party crates listed in [ADR 0008](design-decisions/0008-dependency-choices.md).

```text
ballast-cli ──► ballast-integrations ──► ballast-core
            ──► ballast-report       ──► ballast-core
            ──► ballast-policy       ──► ballast-core
            ──► ballast-replay       ──► ballast-core
            ──► ballast-diff         ──► ballast-cost ──► ballast-core
                                     ──► ballast-core
            ──► ballast-cost, ballast-core (directly)
```

In words: `core` depends on nothing in the workspace. `cost`, `replay`, `policy`, `report` and `integrations` each depend only on `core`. `diff` depends on `core` and `cost`. `cli` depends on all of them. No library crate depends on `cli`, and the policy engine does not depend on the cost engine: it reads costs from the comparison, not from prices.

This shape is deliberate. The policy engine can be tested with hand-built comparisons. The renderers can be tested with hand-built results. Adding an adapter never touches the policy engine. The earlier plan had a separate `ballast-trace` crate; it was merged into `ballast-core` because the trace is the vocabulary every other crate shares, and a crate that every crate depends on is core by definition. See [ADR 0001](design-decisions/0001-rust-workspace-and-crate-boundaries.md).

## Data flow

```text
CAPTURE ──► REPLAY ──► COMPARE ──► EVALUATE ──► EXPLAIN ──► ENFORCE
```

| Stage | What happens | Command | Crates |
|---|---|---|---|
| CAPTURE | A scenario is simulated, or OpenTelemetry spans are imported, and Plimsoll, Bonded and Lift output is attached. The result is an `ExecutionTrace` | `record` | `replay` (simulate), `integrations`, `core` (I/O, redaction) |
| REPLAY | A recorded trace is re-executed in isolation, with optional faults, to produce another trace | `replay` | `replay` |
| COMPARE | Two traces are summarised, priced and compared, giving a `Comparison` of metrics, set changes and evidence quality | `compare` | `diff`, `cost` |
| EVALUATE | A policy is applied to the comparison, giving a finding per rule and a decision | `check` | `policy` |
| EXPLAIN | Findings are rendered with their evidence and remediation | `explain`, `report`, and `check --format` | `report` |
| ENFORCE | The decision becomes an exit status that a pipeline acts on | `check` | `core` (`Decision::exit_status`), `cli` |

`validate`, `init`, `schema`, `version` and `demo` are support commands. `demo` runs the whole flow, in memory, on the bundled example.

Replay sits between capture and compare because its output is a trace like any other. You can check a replayed trace against the original.

## Key types

All in `ballast-core` unless stated.

| Type | Meaning |
|---|---|
| `Trace` | One agent version's behaviour across runs of one scenario. The `ExecutionTrace` document |
| `Run`, `Event`, `ModelCall`, `ToolCall` | Runs, and the model and tool calls within them |
| `Basis` | How a fact is known: `confirmed`, `observed`, `simulated`, `estimated`, `potential`, `declared`, `unknown`. Ordered by strength, with `weakest` to combine |
| `Provenance` | Where evidence came from, with the limitations its producer documents |
| `Comparison` | The result of `ballast-diff`: `Metrics` for each side, `MetricDelta`s, `Change`s, a `CostReport` for each side, an `EvidenceAssessment` and caveats |
| `CostReport`, `CostLine` | The priced quantities of a trace, with price references and methods |
| `Decision` | `Pass`, `Warn`, `Unknown`, `Fail`. Ordered so `combine` is the maximum |
| `Finding`, `CheckResult` | One rule's outcome, with evidence and remediation; and the whole result |
| `Limits` | The explicit input limits |
| `Error`, `ExitStatus` | The one error type, and the five stable exit statuses |
| `Decimal` | The `rust_decimal` type, re-exported so every crate uses the same one |
| `Catalogue` (cost) | The `PricingCatalogue` document |
| `Scenario` (replay) | The scenario document |
| `Policy`, `RuleInfo` (policy) | The policy document, and a rule's static description |

## Determinism

The same inputs must always give the same outputs, byte for byte. Ballast gets this by construction:

- Nothing in the library crates reads the clock or uses a random number generator that is not seeded from the input. The simulator's SplitMix64 generator uses integer arithmetic only.
- The code uses ordered collections (`BTreeMap`, `BTreeSet`) throughout, and sorts where an order is shown. There is no `HashMap`, whose iteration order varies.
- Money is `Decimal`, not floating point. Rounding happens only for display.
- Traces have no timestamps by default, and trace identifiers are content digests.
- Documents are serialised with a stable key order.
- Renderers are pure functions of a result.

Tests check this: the replay engine must reproduce a recording exactly with no faults, the simulator must give identical traces for identical scenarios, and report output is held in snapshot tests.

What is not deterministic is only what is outside Ballast: the OpenTelemetry spans you give it, and the prices you supply.

## Error handling

- There is one error type, `ballast_core::Error`, built with `thiserror`. Its variants are `Io`, `LimitExceeded`, `Parse`, `Invalid`, `Execution` and `InsufficientEvidence`.
- Every error says what failed and, where Ballast can tell, a **hint** for how to correct it. The CLI prints both.
- Each error maps to an exit status: an unreadable or invalid input and an exceeded limit are 2, a failure to write output or to complete work is 3, and insufficient evidence is 4. A policy decision of `fail` is 1 and is not an error.
- Library code returns `Result`. The workspace lints deny `unwrap`, `expect`, `panic`, `todo`, `unimplemented` and `dbg!` outside tests, and forbid `unsafe`. Where a fallback is chosen (for example if serialising a value fails while computing a digest), it is an empty value, never a plausible wrong one.
- The release profile sets `panic = "abort"`. Since no code in the library panics deliberately, an abort would indicate a bug.

## Input limits

Inputs can be hostile or simply large. Every reader is bounded, and a limit produces an error with a hint:

| Limit | Default | Option |
|---|---|---|
| JSON or YAML document | 256 MiB | `--max-input-bytes` |
| JSON Lines file | 4 GiB | `--max-input-bytes` |
| One JSON Lines record | 16 MiB | none |
| Runs in a trace | 10,000 | `--max-runs` |
| Events in a run | 1,000,000 | `--max-events-per-run` |
| Spans in an OpenTelemetry import | 100,000 | none |
| Runs, repeats and attempts in a scenario | 10,000, 1,000 and 100 | none (validation rules) |

A file is read with a hard cap even if it grows while being read. Documents reject unknown fields, so a misspelling is an error and a hostile document cannot smuggle data into a field Ballast reads.

## Why no async runtime

Ballast does no network input or output, so there is nothing to wait for. Its work is reading files, computing and writing files. An async runtime such as Tokio would add a large dependency and a more complicated program (colouring of functions, executors, cancellation) in return for no benefit. If a future feature needs the network, for example a real MCP client, that is a reason to revisit this decision for that feature only. See [roadmap.md](roadmap.md) and [ADR 0008](design-decisions/0008-dependency-choices.md).

## Why no database

A trace is a document. A comparison is a pure function of two documents and a catalogue. There is nothing to query across runs of Ballast and nothing that has to persist between them. A database would add state, migrations and a way for the same inputs to give different answers. It would also make Ballast harder to run in a clean CI container. Files can be committed, diffed, cached and attached to tickets, which is what teams do with them anyway. Trace storage and dashboards belong to observability tools, and Ballast imports from them. See [landscape.md](landscape.md).

## Testing

- Unit tests sit beside the code. The policy crate parses the documented example policy.
- Property tests (`proptest`) cover the simulator and the cost engine.
- Integration tests cover replay, scenario validation, the adapters and the renderers.
- Report output is held in snapshot tests (`insta`). See [CONTRIBUTING.md](../CONTRIBUTING.md) for the workflow.
- The demo is tested: the regression must fail and the fix must pass.
