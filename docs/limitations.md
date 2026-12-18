# Limitations

Ballast is early software (version 0.1.0, document version `v1alpha1`). This page lists what it cannot do, what it assumes, and where its results are weaker than they may look. Read it before you rely on a result to block, or to allow, a deployment.

## What a result means

### Simulation is scripted, not a model

The simulator reproduces what a scenario says an agent does. It contains no model and runs no agent. A simulated regression is a regression you described. A simulated pass means the behaviour you described is acceptable to the policy. Neither is evidence of how a live agent behaves. Every simulated trace and every report says so.

Real agent behaviour enters Ballast only through the OpenTelemetry importer, as `observed` evidence. Even that is a record of one set of executions, not a guarantee about the next.

### Replay is not a prediction

Replay reproduces recorded actions against recorded responses. It can show what a failure would have cost if the agent had retried as it did before. It cannot show what a different model, a different prompt or a different agent version would do. A replay of observed traffic produces `simulated` evidence, and is labelled as such. See [replay.md](replay.md).

### No live execution

Ballast never executes an agent, calls a model, invokes a tool or contacts a server. This is a safety property, and also a limit: it cannot find a regression that only appears when the real thing runs.

### No real MCP client

Ballast has no MCP client. It records MCP servers and tools as data on a trace. It does not connect to a server, list its tools, or check that a tool's schema matches what the trace says. A real MCP integration is on the [roadmap](roadmap.md).

### Ballast does not judge answers

Ballast does not evaluate whether an agent's answer is correct, relevant or safe. `taskCompleted` is whatever the scenario or importer says. A candidate can be cheaper, faster and wrong, and Ballast will pass it. Use an evaluation tool for that. See [landscape.md](landscape.md).

### Small samples

Ballast compares per-run averages. With few runs, a difference may be noise. Latency percentiles (p50 and p95) are reported only with at least 20 runs, using the nearest-rank method; with fewer, they are left out with a note and the mean is used. Policies can set `spec.evidence.minimumRuns`, which defaults to 1. Ballast does no significance testing. Statistical evaluation is on the roadmap.

## Cost

- **Prices are synthetic unless you supply your own.** The built-in catalogue is invented for the demo. Its figures mean nothing for budgeting.
- **No currency conversion.** Every price in a catalogue is in one currency, and a measured cost in another is reported as unpriced. A policy in a different currency to the catalogue is an error.
- **Failed calls are assumed billed.** Failed, timed-out and denied model and tool calls are priced as if charged. That is conservative, and overstates cost for providers that do not bill failures.
- **Estimates, not bills.** Costs are quantities multiplied by catalogue prices. They exclude anything the catalogue does not list. Unlisted items are reported as unpriced, not as zero.
- **The catalogue is not versioned against providers.** Ballast does not track provider price changes. You maintain the catalogue.
- **Cached tokens** need an explicit cached price, or they are unpriced.

## Imports

### OpenTelemetry

- **OTLP/JSON only.** OTLP/protobuf is not read.
- **No retries.** GenAI spans do not identify retries, so every imported call is `attempt: 1`. Retry rules cannot see retries in imported traces.
- **Limited failure detail.** Only the span's error status is read. Timeouts and denials look like errors.
- **Tool privilege, resource, operation, destination region and task completion are not in standard GenAI spans.** They come from optional `ballast.*` attributes or `--region-map`, or they stay unknown. A default policy returns `unknown` (exit status 4) for an import that lacks them. This is deliberate.
- **Cached tokens.** The importer reads `gen_ai.usage.input_tokens` as including cached tokens, as the v0.1.0 conventions require. Cache-write tokens are priced at the normal input rate, and instrumentation that omits cache reads (such as `opentelemetry-instrumentation-openai-v2` 2.4b0) leads to full-rate pricing of every input token. See [integrations.md](integrations.md#cached-tokens).
- **The conventions are in Development status.** Attribute names may change, and the importer may need to change with them. It does not read `cache_write` or reasoning-token attributes, and it does not record the convention version it detected.
- **Only exported spans.** Dropped or sampled-out spans are invisible. A trace built from sampled spans may under-count.
- **A 100,000-span limit** applies to one import by default; raise it with `--max-spans`.
- **Retries cannot be observed** in GenAI spans. Imported traces list `call.attempt` as missing, which makes the retry rules (BAL-BEH-003 and BAL-BEH-006) `unknown`. The gap does not count against `spec.evidence.incomplete`, so a gate on observed evidence without retry rules can pass.
- **Content is not imported.** Prompts and responses are not read.

### Plimsoll, Bonded and Lift

- **Plimsoll shows only reach beyond intent.** It does not report an agent's total reach, so the permissions Ballast attaches are the excess. An agent within its declared intent produces nothing.
- **Bonded and Lift results are upper bounds.** They describe what could happen according to manifests or RBAC, and may include paths that are never used. Bonded reads manifests only and cannot see what they do not state. Lift covers Kubernetes RBAC only.
- **Lift cannot attach a clean subject.** Lift reports nothing for a subject with no findings, so Ballast cannot tell that from a typing mistake and refuses it.
- **Potential is not performed.** Policies that fail on expanded reach or new potential flows say the candidate *could* do more. They do not say it did.
- **Formats are read tolerantly but not exhaustively tested.** Each adapter is tested against real output from one upstream commit (see [the real-output fixtures](../fixtures/integrations/upstream/README.md)) and against small synthetic fixtures for edge cases. It has not been verified against every released version of the upstream tools. A new upstream finding kind or severity is an error until Ballast is updated.
- **Gantry has no integration.** It publishes no interface to read.

## Evidence and policy

- **Evidence is only as good as its source.** `observed` means it came from spans a real run emitted. It does not mean Ballast saw the run.
- **The weakest basis wins.** A finding that rests on a mixture of `observed` and `estimated` facts is labelled `estimated`.
- **Mutations are attempts.** A state-changing call counts whatever its status. A denied call still counts as an attempted mutation. That is intentional, because intent to mutate is the regression, but a team may read it as a false positive.
- **Duplicate detection depends on argument digests.** In `drop` redaction mode there are no digests, and calls to the same tool on the same resource look identical.
- **Digests of retained content are of the original.** In `retain` mode the stored digest is of the content before redaction, so a short secret can be recovered from its digest by guessing.
- **Redaction is pattern matching.** The built-in patterns catch common secret shapes only. They are not a guarantee that retained content is free of sensitive data.
- **Percent thresholds and zero baselines.** A percentage from a zero baseline is undefined. Ballast then fails (if a `fail` limit exists) or warns, whatever the size of the change.
- **Warnings do not block** unless you pass `--fail-on-warn`.

## Scale and memory

- **Traces are held in memory.** Ballast reads a whole trace, and comparison holds two of them. JSON Lines reading is streamed line by line, so peak memory while reading is the trace plus one line, but the complete trace is still built in memory afterwards, and the simulator and replay engine also build whole traces before writing.
- **Explicit limits** stop runaway input: 256 MiB per JSON or YAML document, 4 GiB per JSON Lines file, 16 MiB per JSON Lines record, 10,000 runs per trace and 1,000,000 events per run. There is also a 20,000,000-event total per trace (`--max-total-events`), which bounds simulated scenarios before they run, and a 100,000-span limit for OpenTelemetry imports (`--max-spans`). Document size, run and event limits have command-line options (`--max-input-bytes`, `--max-runs`, `--max-events-per-run`); the 16 MiB record limit does not.
- **No large-trace optimisation yet.** Reading a JSON Lines event looks its run up by a linear search, so a trace with very many runs and events will be slow before it is large. Measure before relying on traces near the limits. See [roadmap.md](roadmap.md).
- **The HTML report** is a single document built in memory. Very large results produce very large reports.

## Platforms and environment

- **Windows has not been tested locally.** The CI matrix includes Windows, but at the time of writing Ballast has not been run by hand on it. Treat Windows support as unproven until the matrix has run green.
- **Minimum supported Rust version is 1.88**, checked in CI. Older compilers are unsupported.
- **Binaries, not crates.** Release binaries for five platforms are on the [releases page](https://github.com/leeclarkuk/Ballast/releases). The crates are not published to crates.io (`publish = false`).
- **Terminal output** assumes UTF-8. Colour is never the only signal, and `NO_COLOR` is honoured.

## Stability

- **`v1alpha1`.** The document formats may change in any release until they reach `v1`. There is no migration tool, and a document with another `apiVersion` is rejected.
- **Stable now:** the command-line exit statuses (0 to 4) and rule identifiers (`BAL-…`), which are intended to stay stable.
- **Not stable:** terminal output and the exact wording of explanations. Parse the JSON, not the terminal.

## Known cosmetic issues

- Percentages in terminal comparisons can be very large when a quantity was tiny at baseline.
