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

## Phase 2: usable by others

| Item | State |
|---|---|
| README, quickstart, trace, policy, pricing, replay, integration, report, limitation and architecture documents | Written and checked against the binary |
| Architecture decision records | Written (0001 to 0009) |
| Competitive landscape | Written ([landscape.md](landscape.md)) |
| Continuous integration: build and test matrix, MSRV, lint, dependency audit, schema drift | Done. Green on GitHub for Linux, macOS and Windows on x86_64 and arm64 (Windows on x86_64 only); actions pinned to commit SHAs |
| The GitHub Action and CI guide | Done. [`action.yml`](../action.yml) and [ci.md](ci.md), exercised by the CI self-test and in a real pull request (passing and failing, with the sticky comment, SARIF and HTML artefact) |
| Example policies and CI examples | Done. Every policy validates and runs against the demo traces; the generic and deployment-gate scripts run locally, and the GitLab example's job scripts run in order in a fresh `ballast init` project, producing every artefact it declares. The GitLab example has not run on GitLab itself, so `needs` and the report upload are untested there |
| Benchmarks | Done. Sources in `benchmarks/`; measured results and methodology in [benchmarks/RESULTS.md](../benchmarks/RESULTS.md) |
| Formatting clean | Done, and enforced in CI |
| Verification on Windows | Done. The test suite and an end-to-end PowerShell session of the README workflow run on a Windows runner |
| Verification against real upstream output | Done. Tests run on real Plimsoll, Bonded and Lift output and on spans from the real OpenTelemetry OpenAI instrumentation ([fixtures](../fixtures/integrations/upstream/README.md)) |
| Confirming the cached-token handling in the OTel importer | Done. Confirmed against the specification and real instrumentation output; see [integrations.md](integrations.md#cached-tokens) |
| Limit options | Done. `--max-spans` and `--max-total-events` added; every limit error names a real option |
| Published binaries | Done. [v0.1.0](https://github.com/leeclarkuk/Ballast/releases/tag/v0.1.0) for five platforms. Not published to crates.io |
| Outside review of the documentation and policy defaults | Done. Findings fixed, with regression tests for the policy changes |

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
