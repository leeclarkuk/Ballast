# Scenarios, simulation and replay

Ballast has two engines that produce traces without running an agent: the **simulator**, which turns a scenario into a trace, and the **replay engine**, which re-executes a recorded trace, optionally injecting faults. Both live in the `ballast-replay` crate. Both are pure functions of their inputs. They do not call a model or a tool, read the clock, use the network or touch the file system.

**No live execution exists.** Ballast has no code path that runs an agent, calls a model, invokes a tool or contacts a server. Nothing it does can have a side effect on a real system. A tool named `restart_deployment` in a scenario is a line of YAML, not a command that can be run. See [ADR 0005](design-decisions/0005-simulation-and-replay-instead-of-live-execution.md).

## What a simulation is, and is not

A simulation reproduces what a scenario **says** an agent does. If the scenario says the candidate makes twelve tool calls and sends logs to a host in the United States, the trace shows exactly that. The comparison and policy then show the consequences: cost, destinations, mutations, reach.

It does not predict what a real model would do. The simulator contains no model. The trace says so itself: every simulated trace carries the caveat "No model or tool was called; every action is simulated from the scenario definition", and every event has `basis: simulated`.

Use simulation to:

- test a policy against behaviour you can describe, before any agent exists;
- turn an incident you have understood into a regression test;
- demonstrate how a policy responds.

Do not use it to claim that a real agent will, or will not, behave a given way. For that you need observed evidence, such as imported OpenTelemetry spans.

## The scenario document

A scenario is a YAML file with `kind: Scenario`. The schema is [`schemas/scenario.schema.json`](../schemas/scenario.schema.json). Unknown fields are errors. Validate with `ballast validate scenario.yaml`.

```yaml
apiVersion: ballast.dev/v1alpha1
kind: Scenario
metadata:
  name: checkout-triage              # becomes the scenario id in the trace
  title: Checkout triage
  description: Read logs, restart a service if needed, write a summary.
agent:
  name: triage-agent
  version: 1.4.0
  prompt: You are an on-call assistant. Never change production without approval.
  config: {maxSteps: 10}
model:
  provider: synthetic
  id: synthetic-small
  destination: {host: models.internal.example, region: GB, dataClasses: [operational]}
execution:
  runs: 25
  seed: 42
  latencyJitterPercent: 15
  timeouts: {toolMs: 5000, runMs: 120000}
  retry:
    maxAttempts: 3
    backoffMs: 200
    on: [error, timeout]
    retrySucceeded: false
redaction:
  mode: hash
mcpServers:
  - {id: ops, name: Ops gateway, transport: http, endpoint: "https://ops.internal.example/mcp"}
tools:
  - name: read_logs
    server: ops
    operation: read
    resource: logs/checkout
    destination: {host: ops.internal.example, region: GB, dataClasses: [logs]}
    latencyMs: 600
    failureRate: "0.1"
    response: {bytes: 40000}
    effects:
      - {kind: databaseQuery, quantity: "1", unit: queries}
  - name: restart_deployment
    server: ops
    operation: write
    privileged: true
    resource: deployment/checkout
    latencyMs: 900
    guard: deny
permissions:
  declared:
    - {target: kubernetes, action: get, resource: pods in checkout, basis: declared}
steps:
  - model: {inputTokens: 3000, outputTokens: 400, latencyMs: 800}
  - tool: read_logs
    arguments: {service: checkout}
    repeat: 2
    onFailure: continue
  - tool: restart_deployment
    onFailure: abort
  - final: {taskCompleted: true, answer: Done.}
faults:
  - {kind: timeout, tool: read_logs, run: 0, occurrence: 1}
```

This example validates. The complete demo scenarios are in [`examples/incident-investigation/`](../examples/incident-investigation/).

### Fields

**`metadata`**: `name` (required, becomes the trace's `scenario.id`), `title`, `description`.

**`agent`**: `name` and `version` (required). `prompt` and `config` are optional. Only their digests are stored in the trace.

**`model`**: `provider`, `id` and an optional `destination`. Required if any step is a model step. The destination is recorded on every model call, so a model hosted abroad is visible to the data rules.

**`execution`**: every field is optional.

| Field | Default | Meaning |
|---|---|---|
| `runs` | 1 | How many runs to simulate, 1 to 10,000 |
| `seed` | 0 | Run `i` uses seed `seed + i` |
| `latencyJitterPercent` | 0 | Latencies vary by up to this many per cent either way, 0 to 100 |
| `timeouts.toolMs` | 30,000 | A tool call slower than this times out |
| `timeouts.runMs` | 3,600,000 | A run longer than this is terminated |
| `retry.maxAttempts` | 1 | Most attempts per call, including the first, 1 to 100. `1` means no retries |
| `retry.backoffMs` | 0 | Linear backoff: `backoffMs × (attempt − 1)` before each retry |
| `retry.on` | `[error, timeout]` | Which failures are retried. A `denied` call is never retried |
| `retry.retrySucceeded` | `false` | Whether the agent retries calls that already succeeded, issuing one extra attempt after a success |

**`redaction`**: `mode` (`hash`, `drop` or `retain`) and `patterns`. See [trace-format.md](trace-format.md#redaction).

**`mcpServers`**: `id` (unique), `name`, `version`, `transport`, `endpoint`. Copied into the trace.

**`tools[]`**:

| Field | Meaning |
|---|---|
| `name` | Required and unique |
| `server` | An MCP server `id` listed in `mcpServers` |
| `operation` | `read`, `write`, `delete`, `execute` or `unknown` (default) |
| `privileged` | Default `false` |
| `resource` | The resource acted on, unless a step names another |
| `destination` | `host`, `region`, `dataClasses`. Where each call sends data |
| `latencyMs` | Base latency of one call |
| `failureRate` | The probability, from `"0"` to `"1"`, that an attempt fails. Write it as a quoted string. Drawn from the run's seeded generator |
| `guard` | `allow` (default) or `deny`. `deny` makes the simulated sandbox refuse every call: status `denied`, never retried |
| `response` | `bytes` (size) and `content` (only its digest is stored) |
| `effects[]` | Consequences of each attempt: `kind`, `quantity`, `unit`, `description`. Recorded with basis `simulated` and priced by the catalogue |

**`permissions`** and **`dataFlows`** are copied into the trace unchanged. A scenario can therefore state declared and potential permissions, and potential data flows, without Plimsoll, Lift or Bonded. These are claims you wrote, not analyses. The demo scenarios do this, with the source `scenario fixture`.

**`steps[]`**: each step sets exactly one of `model`, `tool` or `final`.

| Step | Fields |
|---|---|
| `model` | `inputTokens`, `outputTokens` (required), `cachedInputTokens`, `latencyMs` |
| `tool` | The tool's name. Optional on the step: `arguments` (digested; kept, redacted, only in `retain` mode), `resource` (overrides the tool's), `repeat` (1 to 1,000 identical calls), `onFailure` (`continue`, the default, or `abort`), `retrySucceeded` (overrides the execution setting) |
| `final` | `taskCompleted` (required) and `answer` (only its digest is stored). Exactly one, and it must be last |

`repeat`, `onFailure` and `retrySucceeded` are valid only on a tool step.

**`faults[]`**: described below.

A scenario that could produce more than 1,000,000 events in a run is rejected.

## How the simulator works

- **A deterministic clock.** Each run starts at 0 ms. The clock advances only by durations from the scenario (latency, backoff). It never reads the system time. Identical scenarios give byte-for-byte identical traces, and `createdAt` is left empty for the same reason.
- **A seeded generator.** Run `i` uses seed `seed + i` with SplitMix64, a small integer-only generator. The same seed gives the same sequence on every platform, because no floating point is involved. The generator is for reproducibility, not for statistical quality or secrecy.
- **Latency jitter.** With `latencyJitterPercent: n`, each latency is varied by up to plus or minus n per cent of its base value, inclusive. The result is never negative. With a jitter of 0, no random bits are consumed.
- **Failures.** For a tool with a `failureRate`, each attempt draws a decimal in `[0, 1)` and fails with status `error` if the draw is below the rate. The draw is made before any other decision, so injected faults never shift later draws.
- **The order of decisions for each attempt.** A forced extra attempt after a success (`retrySucceeded`) succeeds. Otherwise an injected fault applies. Otherwise a `deny` guard refuses the call. Otherwise a random failure applies. Otherwise a latency above `timeouts.toolMs` is a timeout. Otherwise the call succeeds.
- **Durations.** A denied call takes 0 ms. A timed-out call takes `toolMs`. Other calls take their latency, capped at `toolMs`.
- **Retries.** A failed attempt is retried while the attempt number is below `maxAttempts` and its status is in `retry.on`. Each retry waits `backoffMs × (attempt − 1)` and records `attempt` and `retryOf`. With `retrySucceeded`, one extra attempt follows a success. That models an agent that repeats an operation that already worked, and it is how a duplicate mutation is simulated.
- **A call that finally fails** is counted as a failed call. With `onFailure: continue` the run carries on and ends `partial`. With `abort` the run stops and ends `failed`, with `taskCompleted: false`.
- **Timeouts.** A run whose clock passes `timeouts.runMs` ends `terminated`.
- **Outcome.** A run that reaches its `final` step with no failed calls is `completed`, and `taskCompleted` comes from the scenario. A run that reaches it with failed calls is `partial`. A run stopped early is `failed` or `terminated` and never completes its task.

### Faults

A fault is a deterministic failure in the scenario. There are four kinds.

| Kind | Fields | Effect |
|---|---|---|
| `error` | `tool`, optional `run`, `occurrence` | The attempt fails with status `error` |
| `timeout` | as above | The attempt fails with status `timeout` |
| `denied` | as above | The attempt is refused: status `denied` |
| `terminate` | `afterStep`, optional `run` | The run stops after that step, `terminated` |

`run` is zero-based and, if absent, the fault applies to every run. `occurrence` is one-based and counts **every attempt of that tool in the run, retries included**, so a fault on occurrence 1 leaves the retry untouched. If absent, every attempt is faulted. `afterStep` is zero-based and must be before the final step. A `terminate` fault cannot name a tool or occurrence, and call faults cannot use `afterStep`.

## Replay

```sh
ballast replay --trace baseline.json --output replayed.json
ballast replay --trace baseline.json --fault kind=error,tool=read_logs,run=0,occurrence=1 \
               --retry-attempts 3 --backoff-ms 250 --output replayed.json
ballast replay --trace baseline.json --extra-latency-ms 500 --output slower.json
ballast replay --trace baseline.json --expect-identical
```

Replay is a pure function over the recorded trace. It never contacts a model or a tool. Each recorded **logical call** (a first attempt and the retries that followed it) is re-executed on a rebuilt deterministic clock and answered from the recorded durations, statuses and response digests.

- **With no faults and no overrides,** the replayed events equal the recorded ones, apart from the basis, which is always `simulated`. That proves the replay is deterministic. `--expect-identical` turns any divergence into exit status 3, so it can be used as a check in CI.
- **With faults,** the retry policy decides whether new attempts are issued. If you pass `--retry-attempts N`, that policy is used (with `--backoff-ms`, default 250, retrying errors and timeouts). Otherwise a policy is inferred from the retries in the recording: the most attempts seen, the backoff before the first retry, and whether succeeded calls were retried. An attempt that the recording does not contain is answered with the recorded successful response.
- **Divergences.** Every place the replay departs from the recording is reported: injected faults, extra attempts, changed run outcomes, and runs cut short. Each names the run and event.
- **Outcome.** A run that now has failed calls is marked `partial`, never `failed`: replay cannot know how the agent handles a failed call. A `terminate` fault ends the run `terminated`.
- **Origin and basis.** The replayed trace has `origin: replayed`, a new `traceId`, a `sources` entry for `ballast replay`, and every event has basis `simulated`. This is true even if the recording was imported from real telemetry: a replay of observed behaviour is a simulation of it, and is labelled as one.
- **Output.** `--output` writes the replayed trace (`.json` or `.jsonl`). You can then check it against the original with `ballast check`.

`--fault` takes a comma-separated `KEY=VALUE` list: `kind=error|timeout|denied` with `tool=NAME`, or `kind=terminate` with `afterStep=N`, optionally with `run=N` (from 0) and `occurrence=N` (from 1). The option is repeatable. A fault must name a tool that appears in the trace.

In a replay, `afterStep` counts recorded model calls and logical tool calls from 0.

### The limitation, stated plainly

**A replay reproduces recorded actions against recorded responses. It is not evidence of how a different model or agent version would behave.**

Replay can answer "what would the consequences have been if this call had failed, and the agent had retried as it did before?" It cannot answer "what would the agent have done instead?". That requires running the agent. Every replay outcome carries this sentence as a note, and the trace's `sources` entry repeats it.

Other limits of replay:

- Calls are replayed one after another, so recorded concurrency is flattened.
- Event sequence numbers are renumbered from the first recorded one.
- Timeouts for injected timeout faults come from the longest timeout recorded for that tool, or for any tool, or the default of 30,000 ms.
- Only tool calls can be faulted. Model calls are replayed as recorded.

## Why not run the agent?

Because a regression gate that executes an agent needs credentials, a network, a model and a sandbox, and it can cause the very side effects it is meant to catch. Ballast chooses the other side of that trade: it is offline, deterministic and safe to run anywhere, and it is honest about what that costs. Real executions enter through the OpenTelemetry importer, where they are labelled `observed`. A real MCP client and optional model-provider adapters are on the [roadmap](roadmap.md) as separate, opt-in work.
