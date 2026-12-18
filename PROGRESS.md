# Progress

State of the implementation on 18 December 2026, version 0.1.0. See [docs/roadmap.md](docs/roadmap.md) for the plan, and [CHANGELOG.md](CHANGELOG.md) for what changed.

Statuses used below: **Done** (exists and is tested or verified as stated), **In progress**, **Not done**, **Not started**.

## Phase 1: the core tool

All done. At the time of writing `cargo test --workspace` passes (525 tests) and `cargo clippy --workspace --all-targets` is clean.

| Item | Status | Notes |
|---|---|---|
| Workspace of eight crates, lints, MSRV 1.88 | Done | `unsafe` forbidden; `unwrap`, `expect`, `panic` denied outside tests |
| Execution trace, JSON and JSON Lines I/O, limits | Done | Strict, bounded readers |
| Evidence model (seven bases, provenance) | Done | [ADR 0003](docs/design-decisions/0003-evidence-basis-model.md) |
| Redaction (hash, drop, retain; six built-in patterns) | Done | |
| Scenario simulator | Done | Seeded SplitMix64, deterministic clock, faults, retries |
| Replay engine | Done | Fault injection, retry inference, divergences |
| Cost engine and pricing catalogue | Done | Decimal; built-in synthetic GBP catalogue |
| Comparison across six dimensions | Done | Metrics, set changes, evidence assessment |
| Policy engine, 28 rules | Done | Four decisions, five exit statuses |
| Reports: terminal, JSON, Markdown, SARIF, JUnit, HTML | Done | Snapshot-tested |
| Adapters: Plimsoll, Bonded, Lift, OpenTelemetry | Done | Tested with small synthetic fixtures |
| Gantry adapter | Not started | Gantry publishes no interface to read |
| CLI: eleven commands | Done | |
| Offline demo | Done | Output reproduced in the README |
| JSON Schemas | Done | Generated; `ballast schema` reproduces the committed files exactly |

## Phase 2: usable by others

| Item | Status | Notes |
|---|---|---|
| README, quickstart | Done | Commands run and checked against the binary |
| Guides: trace format, policies, pricing, replay, reports, integrations, limitations, roadmap | Done | |
| Architecture overview and nine ADRs | Done | |
| Contributing, security, conduct, changelog | Done | |
| Competitive landscape | Done | [docs/landscape.md](docs/landscape.md) |
| CI workflows (build and test matrix, MSRV, lint, audit, schema drift) | Done | Green on GitHub for Linux x86_64 and arm64, macOS x86_64 and arm64, and Windows; every action pinned to a commit SHA |
| GitHub Action and CI guide | Done | [`action.yml`](action.yml) and [docs/ci.md](docs/ci.md); exercised by the CI self-test and in [pull request #1](https://github.com/leeclarkuk/Ballast/pull/1), passing and failing, with the sticky comment, SARIF in code scanning and the HTML artefact |
| Pull-request gate for this repository | Done | [`.github/workflows/pull-request.yml`](.github/workflows/pull-request.yml) runs Ballast's own action on every pull request; added and proven in [pull request #1](https://github.com/leeclarkuk/Ballast/pull/1) |
| Example policies and CI examples | Done | Every example policy validates and is run against the demo traces; the generic and gate scripts were run locally |
| Benchmarks | Done | Sources in `benchmarks/`; measured results and methodology in [benchmarks/RESULTS.md](benchmarks/RESULTS.md) |
| Makefile | Done | Thin wrappers over cargo |
| Formatting clean | Done | `cargo fmt --all --check` passes, and CI enforces it |
| Input limits | Done | Every limit error names a real option; `--max-spans` and `--max-total-events` added; scenarios are bounded before simulation |
| Windows | Done | The test suite and an end-to-end PowerShell session of the README workflow (paths with spaces, every exit status checked) run on a Windows runner in CI. Not yet tried interactively on a Windows desktop |
| Adapters against real upstream output | Done | Real Plimsoll, Bonded and Lift output and spans from the real OpenTelemetry OpenAI instrumentation, with provenance, in [fixtures/integrations/upstream/](fixtures/integrations/upstream/README.md) |
| Cached-token handling in the OTel importer | Done | Confirmed against the specification and real instrumentation output; see [docs/integrations.md](docs/integrations.md#cached-tokens) |
| Published binaries | Done | [v0.1.0](https://github.com/leeclarkuk/Ballast/releases/tag/v0.1.0): five platforms with SHA-256 checksums. Not published to crates.io (`publish = false`) |
| Outside review of the documentation and policy defaults | Done | An independent review checked every command and claim against the binary and the code. Its findings (four silent-pass paths in the policy defaults, a CI example that let a change weaken its own gate, and smaller documentation errors) are fixed, each policy fix with a regression test |

## Phase 3: knowing more

Not started.

| Item | Status |
|---|---|
| Real MCP integration | Not started |
| Optional model-provider adapters | Not started |
| Statistical evaluation | Not started |
| Large-trace optimisation | Not started |
| Extended pricing catalogue | Not started |
| More CI integrations | Not started |
| More import formats (OTLP/protobuf, others) | Not started |

## Decisions log

| ADR | Decision |
|---|---|
| [0001](docs/design-decisions/0001-rust-workspace-and-crate-boundaries.md) | A workspace of eight crates; `ballast-trace` merged into `ballast-core` |
| [0002](docs/design-decisions/0002-decimal-money-no-floating-point.md) | Money is decimal; no floating point for amounts or percentages |
| [0003](docs/design-decisions/0003-evidence-basis-model.md) | Every fact carries a basis; findings report the weakest; `unknown` is a decision |
| [0004](docs/design-decisions/0004-deterministic-policy-engine.md) | A deterministic policy engine; no language model in the gate |
| [0005](docs/design-decisions/0005-simulation-and-replay-instead-of-live-execution.md) | Simulation and replay instead of live execution |
| [0006](docs/design-decisions/0006-hash-only-content-by-default.md) | Content is stored as digests by default |
| [0007](docs/design-decisions/0007-integrations-consume-documented-json.md) | Integrations read documented JSON output only |
| [0008](docs/design-decisions/0008-dependency-choices.md) | Dependency choices, including what is left out |
| [0009](docs/design-decisions/0009-exit-codes-and-unknown-decisions.md) | Five exit statuses; `unknown` outranks `warn` |
