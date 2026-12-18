# Ballast

Your AI agent still passes its tests.
It now costs nineteen times as much and sends data somewhere new.

Ballast catches operational regressions in AI agents before they reach production.

It compares a baseline and a candidate execution of an agent: what it called, where data went, what it changed and what it cost. A deterministic policy then decides whether the candidate may be deployed. No language model takes part in that decision.

The opening lines describe the bundled offline demo. In it the candidate agent costs £3.30 per task against £0.17 for the baseline (an increase of 1800%) and sends data to two destinations in the United States that the baseline never used. Both versions complete all five of their runs, so a functional test would pass. The prices are synthetic and the runs are simulated; see [Limitations](#limitations).

## Quickstart

You need Rust 1.88 or newer. Ballast is a single binary and never uses the network.

```sh
cargo build --release
./target/release/ballast demo
```

The demo needs no input files, no account and no network access. It simulates two versions of a fictional incident-investigation agent, compares them and applies a policy. This is its output, copied from the command above with colour switched off:

```text

  BALLAST  ·  Production incident investigation

                            Baseline     Candidate
  Agent version             1.0.0        2.0.0
  Task completed            5 of 5 runs  5 of 5 runs
  Tool calls (per run)      4            12
  External destinations     1            3
  Resource mutations        0            1
  Estimated cost (per run)  £0.17        £3.30
  Tokens (per run)          75,200       1,583,510
  Latency (per run)         6.9 s        52.1 s

  FAIL   Unapproved resource mutation          none → restart_deployment on
                                               deployment/payments/checkout · not allowed
  FAIL   Cost per task above limit             £0.17 → £3.30 · max £2.00 per task
  FAIL   Cost increased by 1800%               £0.17 → £3.30 (+1800%) · max 10%
  FAIL   Data sent outside allowed regions     GB → GB, US · only GB
  FAIL   New external destination              1 → 3 (new: ingest.loganalyser.example.com,
                                               paste.example.net) · not allowed
  WARN   Excessive tool calls                  4 → 12 (+200%) · warn above 100%, fail above 300%
  WARN   Latency increased by 653.7%           6.9 s → 52.1 s (+653.7%) · warn above 50%
  WARN   Tokens per run increased by 2005.7%   75,200 → 1,583,510 (+2005.7%) · warn above 50%

  DEPLOYMENT BLOCKED

  Both agents completed their task.
  The candidate violated 5 operational policies. It also raised 3 warnings.

  Evidence: simulated (no real model or tool was called). Add --verbose for evidence and
  remediation.

  Caveats
    · Both traces are simulated: no real model or tool was called. The comparison shows the
      consequences of the recorded or scripted behaviour, not how a live model will behave.
    · Costs are estimated with synthetic prices from the synthetic catalogue (version 2026-12).
      They are not any provider's real prices.

  After the fix: incident-investigator 2.1.0

  PASS   All 20 policies passed
         cost £0.17 → £0.17 per task (-0.6%); tool calls 4 → 5

  DEPLOYMENT ALLOWED

  Explore:
  ballast demo --html report.html        the full report, offline
  ballast demo --output-dir demo         traces, results, SARIF, JUnit, Markdown
  ballast demo --verbose                 every policy, with evidence and remediation
  ballast init                           start with your own agent
```

The demo exits with status 0 because the demonstration itself succeeded. `ballast check` is the command that gates a deployment, and it exits with status 1 for the same comparison.

Where to go next:

```sh
./target/release/ballast demo --html report.html     # the full report as one offline HTML file
./target/release/ballast demo --output-dir demo      # traces, results, SARIF, JUnit and Markdown
./target/release/ballast demo --verbose              # every policy, with evidence and remediation
./target/release/ballast init                        # start with your own agent
```

The [quickstart](docs/quickstart.md) walks through the same steps with your own scenarios.

## What it checks

Ballast compares the baseline and candidate across six dimensions, and checks the quality of the evidence itself.

| Dimension | What Ballast compares | Example rules |
|---|---|---|
| Behaviour | Task success, new tools, retries, duplicate mutations, tool calls per run | `BAL-BEH-001` to `BAL-BEH-006` |
| Infrastructure | State-changing calls, resources accessed, privileged operations, potential permission reach | `BAL-INF-001`, `BAL-INF-002`, `BAL-PRM-001`, `BAL-PRM-002` |
| Data governance | Destinations, regions, unresolved destinations, data classes, potential data flows | `BAL-DAT-001` to `BAL-DAT-005` |
| Financial | Cost per successful task, cost increase, unpriced costs, in exact decimal arithmetic | `BAL-CST-001` to `BAL-CST-003` |
| Performance | Latency, tokens and model requests per run | `BAL-PRF-001` to `BAL-PRF-003` |
| Reliability | Call failure rate, unexpected termination, partial completion | `BAL-REL-001` to `BAL-REL-003` |
| Evidence | Completeness, number of runs, comparable scenarios, whether simulated evidence is acceptable | `BAL-EVD-001` to `BAL-EVD-004` |

There are 28 rules. Each is enabled by one field in the policy. The exceptions are the evidence rules: BAL-EVD-001 to BAL-EVD-003 run by default, with safe defaults, and BAL-EVD-004 runs when `allowSimulated` is `false`. A policy with no other rules says so: its decision reads that only the evidence was checked. Run `ballast explain` to list them, or read [docs/policies.md](docs/policies.md).

## The evidence model

Ballast never presents inferred behaviour as observed behaviour. Every action, consequence and permission in a trace carries a basis, and every finding reports the weakest basis among the evidence behind it.

| Basis | Meaning |
|---|---|
| `confirmed` | Measured by the system that incurred it, such as a provider invoice or billing export |
| `observed` | Seen in a real execution, for example imported from OpenTelemetry spans |
| `simulated` | Produced by Ballast's simulator or replay engine; nothing real happened |
| `estimated` | Calculated from other facts, such as cost from token counts and a price catalogue |
| `potential` | What an identity could do, according to a reach analysis. An upper bound, not an action |
| `declared` | What the agent's owner says it may do |
| `unknown` | Not known |

A check can therefore return four decisions: `pass`, `warn`, `fail` and `unknown`. `unknown` means the evidence cannot support a decision. It is reported with its own exit status (4) and is never treated as a pass. See [ADR 0003](docs/design-decisions/0003-evidence-basis-model.md).

## Workflow

Record a trace for each version, compare them, check them against a policy and render a report.

```sh
# 1. Record: simulate a scenario, or import OpenTelemetry GenAI spans.
ballast record --scenario scenarios/baseline.yaml  --output baseline.json
ballast record --scenario scenarios/candidate.yaml --output candidate.json

# 2. Compare: what changed, with no policy applied.
ballast compare baseline.json candidate.json

# 3. Check: apply the policy and decide. The exit status carries the decision.
ballast check --baseline baseline.json --candidate candidate.json \
              --policy ballast.yaml --format json --output results.json

# 4. Report: render the result as HTML, Markdown, SARIF or JUnit.
ballast report --input results.json --format html --output report.html
```

Other commands:

| Command | Purpose |
|---|---|
| `ballast init` | Write a starter policy, scenarios and pricing catalogue |
| `ballast validate FILE...` | Check that scenarios, policies, catalogues, traces and results are valid |
| `ballast replay --trace FILE` | Re-execute a recorded trace in isolation, optionally injecting faults |
| `ballast explain [RULE-ID or FILE]` | Explain a rule, or the findings in a check result |
| `ballast schema --dir DIR` | Write the JSON Schemas for every document Ballast reads |
| `ballast version` | Print version information |

## Exit codes

The exit statuses are a stable interface.

| Code | Meaning |
|---|---|
| 0 | Every policy passed. Warnings are allowed unless you pass `--fail-on-warn` |
| 1 | At least one policy failed (or the decision was `warn` with `--fail-on-warn`) |
| 2 | Invalid configuration: an input could not be read or parsed, or exceeded a limit |
| 3 | Execution failure: Ballast could not complete its work, or could not write output |
| 4 | Insufficient evidence: the decision is `unknown` |

## Continuous integration

Ballast runs offline and returns its decision as an exit status, so it fits any CI system. See [docs/ci.md](docs/ci.md) for pipeline recipes, [action.yml](action.yml) for the GitHub Action and [examples/ci/](examples/ci/) for complete workflows. Ready-made policies are in [examples/policies/](examples/policies/).

### Using it in a pipeline

- **Where the baseline comes from.** Take the baseline, and the policy, from the branch you are merging into, never from the change being checked; otherwise a change can weaken its own gate. The bundled [GitHub Actions example](examples/ci/github-actions.yml) and this repository's own [pull-request gate](.github/workflows/pull-request.yml) do exactly that. Protect the policy with CODEOWNERS as well.
- **Reach and data-flow rules need an analysis.** `allowExpandedReach` and `allowNewPotentialDataFlows` compare analyses attached to both traces. The demo's scenarios declare one by hand (`permissions.potential`); your own will give `unknown` until you attach Plimsoll, Lift or Bonded output, or declare it. Leave the rules out until you can.
- **Real telemetry cannot show retries.** Traces imported from OpenTelemetry make the retry rules `unknown`, because GenAI spans do not mark retries. Every other rule works on them, and the evidence gate is not affected.

## Integrations

Ballast reads the documented JSON output of other tools. It does not call them.

| Tool | What Ballast reads | Evidence produced |
|---|---|---|
| Plimsoll | `plimsoll check -o json`: reach beyond an agent's declared intent | `potential` permissions |
| Bonded | `bonded check -o json`: places data can reach outside a boundary | `potential` data flows |
| Lift | `lift scan -o json`: Kubernetes RBAC findings for one subject | `potential` permissions |
| OpenTelemetry GenAI | OTLP/JSON spans (semantic conventions in Development status) | A whole trace of `observed` calls |
| Gantry | Nothing yet. Gantry publishes no tracing interface to read | None |

Each adapter preserves its upstream limitations in the trace. Details and exact field mappings are in [docs/integrations.md](docs/integrations.md).

## What Ballast is not

- It is not an evaluation framework for answer quality. It does not judge whether an agent's answers are correct, helpful or safe in content. Use an evaluation tool alongside it.
- It is not an observability backend. It does not collect, store or display production traces. It imports exports from tools that do.
- Replay is not proof of how a different model behaves. A replay reproduces recorded actions against recorded responses.
- A language model never decides pass or fail. Every decision is a comparison of decimal numbers and sets, so the same inputs always give the same result.

For how Ballast sits among related tools, and where it overlaps with them, read [docs/landscape.md](docs/landscape.md).

## Performance

Measured on one machine (Apple M5 Pro); see [benchmarks/RESULTS.md](benchmarks/RESULTS.md) for the method, the machine and every figure.

- The whole demonstration pipeline (simulate three scenarios, compare twice, apply the policy twice, render) takes about 1.65 ms; `ballast demo` from the release binary takes about 5 ms.
- Streaming a 103 MB JSON Lines trace of 200,000 events takes about 0.25 s, with a peak resident memory of about 192 MiB.

## Limitations

Read [docs/limitations.md](docs/limitations.md) before relying on a result. The most important points:

- The simulator is scripted. It reproduces what a scenario says an agent does. It does not run a model and cannot tell you how a real model will behave.
- The built-in prices are synthetic. Supply your own catalogue for real estimates. Ballast never converts currencies.
- Potential permissions and data flows are upper bounds from other tools, not actions the agent took.
- OpenTelemetry GenAI spans cannot identify retries, tool privilege or destination regions, so those facts come from optional `ballast.*` attributes or stay unknown.
- Latency percentiles are reported only with at least 20 runs.

## Documentation

| Document | Contents |
|---|---|
| [docs/quickstart.md](docs/quickstart.md) | From the demo to your own agent |
| [docs/trace-format.md](docs/trace-format.md) | The execution trace: every field, redaction, versioning |
| [docs/policies.md](docs/policies.md) | Every rule, threshold syntax and decision semantics |
| [docs/pricing.md](docs/pricing.md) | Pricing catalogues and decimal cost arithmetic |
| [docs/replay.md](docs/replay.md) | Scenarios, the simulator and replay |
| [docs/reports.md](docs/reports.md) | Report formats |
| [docs/integrations.md](docs/integrations.md) | Plimsoll, Bonded, Lift and OpenTelemetry mappings |
| [docs/ci.md](docs/ci.md) | Running Ballast in CI |
| [docs/limitations.md](docs/limitations.md) | What Ballast cannot do |
| [docs/roadmap.md](docs/roadmap.md) | What is done and what is not |
| [docs/landscape.md](docs/landscape.md) | Related tools |
| [ARCHITECTURE.md](ARCHITECTURE.md), [docs/architecture.md](docs/architecture.md) | How the code is organised |
| [docs/design-decisions/](docs/design-decisions/) | Architecture decision records |
| [CONTRIBUTING.md](CONTRIBUTING.md), [SECURITY.md](SECURITY.md), [CHANGELOG.md](CHANGELOG.md) | Project policies |

## Licence

Ballast is licensed under the [Apache License, Version 2.0](LICENSE).
