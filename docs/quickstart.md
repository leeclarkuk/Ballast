# Quickstart

This guide takes you from the offline demo to a check of your own agent. Every command below was run against Ballast 0.1.0.

## 1. Build

Ballast needs Rust 1.88 or newer. From the repository root:

```sh
cargo build --release
```

The binary is `./target/release/ballast`. The examples below call it `ballast`; add the directory to your `PATH` or substitute the full path.

Ballast never opens a network connection. The `--offline` flag exists so a pipeline can state that intent, but it changes nothing.

## 2. Run the demo

```sh
ballast demo
```

The demo is not canned output. It parses the example scenarios and policy in `examples/incident-investigation/`, simulates every run, compares the traces, prices them with the built-in synthetic catalogue and applies the policy. It uses the same code paths as `record`, `compare` and `check`.

It compares two versions of a fictional incident-investigation agent. Version 2.0.0 (the candidate) completes its task just as often as version 1.0.0 (the baseline), but it makes three times as many tool calls, attempts to restart a deployment, and sends logs to two destinations in the United States. Version 2.1.0 is the fixed candidate.

Useful variations:

```sh
ballast demo --verbose               # every policy, with evidence and remediation
ballast demo --html report.html      # a standalone HTML report
ballast demo --output-dir demo       # every artefact, to explore or to feed other commands
ballast demo --json                  # both check results as JSON
```

`demo` exits with status 0 whatever the decisions. It is a demonstration, not a gate.

## 3. Explore the artefacts

```sh
ballast demo --output-dir demo
ls demo
```

The directory holds the three traces (`baseline.json`, `candidate.json`, `candidate-fixed.json`), both check results (`results.json`, `results-fixed.json`), reports in four formats (`report.html`, `report.md`, `results.sarif`, `junit.xml`) and the scenarios and policy that produced them.

Run the check yourself:

```sh
ballast check --baseline demo/baseline.json --candidate demo/candidate.json --policy demo/ballast.yaml
echo $?        # 1: a policy failed

ballast check --baseline demo/baseline.json --candidate demo/candidate-fixed.json --policy demo/ballast.yaml
echo $?        # 0: every policy passed
```

When `--pricing` is not given, Ballast prints a note on standard error that it is using the built-in synthetic prices. `--quiet` suppresses that note.

## 4. Start your own project

```sh
mkdir my-agent && cd my-agent
ballast init
```

`init` writes five files. It refuses to overwrite existing files unless you pass `--force`.

| File | Contents |
|---|---|
| `ballast.yaml` | A starter policy, the one the demo uses |
| `scenarios/baseline.yaml` | The demo's baseline scenario |
| `scenarios/candidate.yaml` | The demo's regressed candidate |
| `scenarios/candidate-fixed.yaml` | The demo's fixed candidate |
| `pricing.yaml` | The synthetic pricing catalogue, to copy and edit |

Check that everything parses:

```sh
ballast validate ballast.yaml pricing.yaml scenarios/*.yaml
```

`validate` reports every file, and exits with the status of the first error. Unknown fields are errors, so a misspelt setting is never silently ignored.

## 5. Record, compare, check

```sh
ballast record --scenario scenarios/baseline.yaml  --output baseline.json
ballast record --scenario scenarios/candidate.yaml --output candidate.json

ballast compare baseline.json candidate.json

ballast check --baseline baseline.json --candidate candidate.json \
              --policy ballast.yaml --pricing pricing.yaml
echo $?
```

`record` writes `.json` (one document) or `.jsonl` (JSON Lines, one record per line). Use `.jsonl` for large traces; see [trace-format.md](trace-format.md).

`compare` describes what changed and applies no policy. `check` applies the policy and returns the decision as its exit status:

| Code | Meaning |
|---|---|
| 0 | Every policy passed (warnings allowed unless `--fail-on-warn`) |
| 1 | A policy failed |
| 2 | Invalid configuration or input |
| 3 | Execution failure |
| 4 | Insufficient evidence: the decision is `unknown` |

## 6. Understand a result

```sh
ballast check --baseline baseline.json --candidate candidate.json \
              --policy ballast.yaml --format json --output results.json

ballast explain BAL-CST-002                       # what a rule checks
ballast explain results.json                      # every finding that did not pass
ballast explain results.json --finding BAL-CST-002
ballast explain results.json --all                # include passing policies
```

Then render the result:

```sh
ballast report --input results.json --format html     --output report.html
ballast report --input results.json --format markdown --output report.md
ballast report --input results.json --format sarif    --output results.sarif
ballast report --input results.json --format junit    --output junit.xml
```

`check` can also write reports as it runs: `--report html=report.html --report sarif=results.sarif`. See [reports.md](reports.md).

## 7. Describe your own agent

Edit the scenarios, or write new ones. A scenario lists the tools the agent has, the steps it takes, and the faults to inject. See [replay.md](replay.md) for every field. Remember what a scenario is: a script. The simulator reproduces what you wrote; it does not run your agent.

If you have real telemetry, import it instead:

```sh
ballast record --otel spans.json --agent-name my-agent --agent-version 1.2.0 \
               --scenario-id checkout --region-map api.example.com=GB \
               --output baseline.json
```

`spans.json` must be OTLP/JSON containing OpenTelemetry GenAI spans. Imported traces carry `observed` evidence. See [integrations.md](integrations.md) for what the importer can and cannot know.

## 8. Attach reach and data-flow analyses

If you use Plimsoll, Bonded or Lift, attach their JSON output to a trace:

```sh
ballast record --scenario scenarios/candidate.yaml \
               --plimsoll plimsoll.json --plimsoll-agent payments/triage \
               --bonded bonded.json \
               --lift lift.json --lift-subject ServiceAccount/mcp-tools/ops-tools \
               --output candidate.json
```

This adds `potential` evidence, which the `BAL-PRM-001`, `BAL-PRM-002` and `BAL-DAT-005` rules read. These are upper bounds, not actions. See [integrations.md](integrations.md).

## 9. Replay with faults

```sh
ballast replay --trace baseline.json --expect-identical
ballast replay --trace baseline.json --fault kind=error,tool=read_logs,run=0,occurrence=1 \
               --retry-attempts 3 --output replayed.json
```

The first command proves the replay engine reproduces the recording (exit 0, or 3 if it diverges). The second injects one failure and writes a new trace, which you can check against the baseline. Replay never contacts a model or a tool, and it is not evidence of how a different model would behave. See [replay.md](replay.md).

## 10. Put it in CI

See [ci.md](ci.md), the GitHub Action in [action.yml](../action.yml) and the workflows in [examples/ci/](../examples/ci/). Ready-made policies are in [examples/policies/](../examples/policies/).

## Global options

These work on every command:

| Option | Effect |
|---|---|
| `-q`, `--quiet` | Print only errors and the requested output |
| `-v`, `--verbose` | Print more detail, such as passing policies and evidence |
| `--color auto\|always\|never`, `--no-color` | Colour control. `NO_COLOR` is honoured in `auto` |
| `--offline` | Records the intent that nothing may use the network |
| `--max-input-bytes BYTES` | Largest input file read |
| `--max-runs N` | Most runs in one trace |
| `--max-events-per-run N` | Most events in one run |
| `--max-total-events N` | Most events in one trace, across all runs (default 20,000,000); scenarios are checked against it before they are simulated |

Errors always say what failed and, where Ballast can tell, how to correct it:

```text
error: baseline.json: 5 runs exceeds the limit of 2 runs
  hint: split the trace, or raise the limit with --max-runs
```
