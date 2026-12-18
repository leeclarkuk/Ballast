# Roadmap

This page says what is done, what is under way and what has not been started. It is a plan, not a promise: nothing here has a date, and order may change. Where something is not done, it says so.

Work is grouped into three phases. Phase 1 is the working tool. Phase 2 is making it usable and trustworthy by other people. Phase 3 is extending what it can know. The detailed state is in [PROGRESS.md](../PROGRESS.md).

## Phase 1: the core tool (done)

Everything below exists and is covered by tests (480 passing at the time of writing).

- A Rust workspace of eight crates, with unsafe code forbidden and `unwrap`, `expect` and `panic` denied outside tests.
- The canonical execution trace, JSON and JSON Lines readers and writers, explicit input limits, content digests and redaction.
- The evidence model: seven bases, and findings that report the weakest basis behind them.
- The deterministic simulator and replay engine, with seeded randomness, faults, retries and timeouts.
- The decimal cost engine and versioned pricing catalogue, with a built-in synthetic catalogue.
- The comparison engine across six dimensions, and the evidence assessment.
- The policy engine: 28 rules, thresholds with warn and fail levels, four decisions and five exit statuses.
- Reports in six formats: terminal, JSON, Markdown, SARIF, JUnit and a self-contained HTML document.
- Adapters for Plimsoll, Bonded, Lift and OpenTelemetry GenAI spans.
- The command-line interface (eleven commands), the offline demo, and JSON Schemas for every document.

## Phase 2: usable by others (partly done)

| Item | State |
|---|---|
| README, quickstart, trace, policy, pricing, replay, integration, report, limitation and architecture documents | Written. They are checked against the binary, but have had no outside review |
| Architecture decision records | Written (0001 to 0009) |
| Competitive landscape | Written ([landscape.md](landscape.md)) |
| Continuous integration: build and test matrix, MSRV, lint, dependency audit | Workflow files exist in `.github/workflows/`. Not yet seen running on the hosted service |
| The GitHub Action and CI guide | `action.yml` and [ci.md](ci.md) exist. Not yet exercised in a real pull request |
| Example policies and CI examples | Policies are in `examples/policies/` and CI examples in `examples/ci/` (GitHub Actions, GitLab CI, a generic script and a deployment-gate script). The CI examples have not been run on a hosted service |
| Benchmarks | Done. Sources in `benchmarks/`; measured results and methodology in [benchmarks/RESULTS.md](../benchmarks/RESULTS.md) |
| Formatting clean | **Not done.** `cargo fmt --check` reports differences in several files, including `ballast-core/src/error.rs` and `ballast-diff/src/lib.rs`, and the CI lint job would fail |
| Verification on Windows | **Not done.** The CI matrix covers Windows, but it has not been run by hand |
| Verification against real upstream output | Done. Tests run on real Plimsoll, Bonded and Lift output and on spans from the real OpenTelemetry OpenAI instrumentation ([fixtures](../fixtures/integrations/upstream/README.md)) |
| Confirming the cached-token handling in the OTel importer | Done. Confirmed against the specification and real instrumentation output; see [integrations.md](integrations.md#cached-tokens) |
| A command-line option for the JSON Lines record limit and the OTel span limit | **Not done.** Error hints mention an option that does not exist |
| Published binaries and crates | **Not done.** The workspace is `publish = false`, and a release workflow exists but has not run |
| Outside review of the policy defaults | **Not done** |

## Phase 3: knowing more (not started)

None of this has been started. Each item is separable, and each would be opt-in.

- **Real MCP integration.** An MCP client that can list a server's tools and read their schemas, so a trace's tool definitions are checked against reality and a tool's schema change is a finding. Today Ballast only records MCP servers as data.
- **Optional model-provider adapters.** Running a scenario against a real model, behind explicit configuration, so a candidate's behaviour can be observed rather than scripted. This is the biggest change to Ballast's safety posture and would be kept out of the default build. The default would stay offline.
- **Statistical evaluation.** Comparing runs as distributions: confidence intervals, minimum detectable effects, and warnings when a sample is too small to support a decision. Today Ballast compares means and does no significance testing.
- **Large-trace optimisation.** Streaming comparison that does not hold whole traces in memory, and a faster path for JSON Lines with many runs. Today traces are held in memory within explicit limits.
- **An extended pricing catalogue.** Maintained catalogues for common providers, prices per modality, cache-write prices, and a way to record the date a price took effect. Today you supply your own, and the only bundled catalogue is synthetic.
- **More CI integrations.** Ready-made recipes and actions for further CI systems, and richer pull request summaries. Today there is a GitHub Action and a guide for GitLab and generic CI.
- **More import formats.** OTLP/protobuf, retry detection from instrumentation that exposes it, and import from evaluation and tracing tools' exports (the [landscape](landscape.md) lists candidates, none verified).
- **A Gantry adapter,** if Gantry publishes an execution-record or tracing interface.

## Things that will not change

- Ballast will stay offline by default, and no language model will decide pass or fail.
- Money will stay decimal, and missing prices will stay unpriced rather than zero.
- Inferred behaviour will not be presented as observed behaviour.
- Exit statuses 0 to 4 are stable.
