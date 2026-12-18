# The execution trace

An execution trace records what one version of an agent did across one or more runs of one scenario. It is the input to `ballast compare` and `ballast check`. `ballast record` and `ballast replay` write traces; the schema is published in [`schemas/trace.schema.json`](../schemas/trace.schema.json).

A trace keeps three things apart:

- What the agent **may** do: `permissions.declared`, `permissions.potential` and `dataFlows`.
- What it **did**: the `events` of each run, each with a `basis` saying whether it was observed, simulated or replayed.
- What that **cost or caused**: `effects` and `measuredCosts`, again each with a basis.

Every document uses `apiVersion: ballast.dev/v1alpha1`. Field names are camelCase. Unknown fields are rejected, so a typo is an error, not a silent omission.

## File formats

Ballast reads a trace as a single JSON document (`.json`) or as JSON Lines (`.jsonl`, also `.ndjson`). The format is chosen by file extension. A path with no recognised extension is read as JSON. YAML traces are refused.

### JSON

One `ExecutionTrace` object, described below. `ballast record --output trace.json` writes pretty-printed JSON.

### JSON Lines

One JSON object per line, each with a `record` field. Blank lines are ignored.

```text
{"record":"header", "trace": { …an ExecutionTrace with "runs": [] … }}
{"record":"run",    "run":   { …a Run with "events": [] … }}
{"record":"event",  "run": 0, "event": { …an Event … }}
```

The rules are strict:

- The header comes first, and there is exactly one.
- The header's `trace.runs` must be empty. A `run` record must have an empty `events` array. Runs and events go in their own records.
- An `event` record names the run it belongs to (`"run": 0`), and that run's `run` record must already have appeared.
- Each line is read on its own, so a line may be at most 16 MiB by default.

Because the reader processes one line at a time, peak memory while reading is the trace being built plus one line. The whole trace is still held in memory afterwards; see [limitations.md](limitations.md).

## Input limits

Every reader enforces explicit limits, so a malformed or hostile file fails with a clear error instead of exhausting memory.

| Limit | Default | How to change it |
|---|---|---|
| JSON and YAML document size | 256 MiB | `--max-input-bytes` |
| JSON Lines file size | 4 GiB | `--max-input-bytes` (sets both size limits) |
| Longest JSON Lines record | 16 MiB | No command-line option |
| Runs in one trace | 10,000 | `--max-runs` |
| Events in one run | 1,000,000 | `--max-events-per-run` |

## Top-level fields

| Field | Type | Required | Meaning |
|---|---|---|---|
| `apiVersion` | string | yes | Always `ballast.dev/v1alpha1` |
| `kind` | string | yes | Always `ExecutionTrace` |
| `metadata` | object | yes | Where and how the trace was produced |
| `agent` | object | yes | Which agent this is |
| `model` | object | no | The primary model: `provider` and `id` |
| `scenario` | object | yes | The scenario the runs carried out |
| `mcpServers` | array | no | MCP servers the agent was connected to |
| `tools` | array | no | Tools offered to the agent |
| `permissions` | object | no | `declared` and `potential` grants |
| `dataFlows` | array | no | Potential data flows from a data-boundary analysis |
| `runs` | array | yes | The runs. A run is one attempt at the task |
| `completeness` | object | no | What the trace is known to be missing |
| `redaction` | object | no | How content was redacted before storage |

### `metadata`

| Field | Meaning |
|---|---|
| `traceId` | A stable identifier. By default the SHA-256 digest of the trace's canonical JSON with `traceId` blanked, so equal traces have equal identifiers |
| `origin` | `simulated`, `replayed` or `imported` |
| `producer` | The program that wrote the trace, such as `ballast 0.1.0` |
| `createdAt` | Optional. Ballast leaves it empty so traces are reproducible |
| `labels` | Free-form string pairs, such as a commit or pipeline identifier. Set with `ballast record --label KEY=VALUE` |
| `sources` | Every input that contributed evidence. Each has `source`, optional `version` and `reference`, and `limitations`: caveats the producer documents about that evidence |

`origin` decides the basis of actions: `simulated` and `replayed` traces carry `simulated` actions, `imported` traces carry `observed` ones.

### `agent`, `scenario`

| Field | Meaning |
|---|---|
| `agent.name`, `agent.version` | Required |
| `agent.configHash` | Digest of the agent's configuration |
| `agent.promptHash` | Digest of the system prompt |
| `scenario.id` | Required. Traces with different `scenario.id` values can still be compared, but by default the decision is then `unknown` (rule `BAL-EVD-003`) |
| `scenario.name`, `scenario.description` | Optional |
| `scenario.digest` | Digest of the scenario definition, when it came from a file |

### `mcpServers[]`, `tools[]`

| Field | Meaning |
|---|---|
| `mcpServers[].id` | Required |
| `mcpServers[].name`, `.version`, `.transport`, `.endpoint` | Optional. `endpoint` must never contain credentials |
| `tools[].name` | Required |
| `tools[].server` | The MCP server providing the tool |
| `tools[].operation` | `read`, `write`, `delete`, `execute` or `unknown` (the default) |
| `tools[].privileged` | Whether the tool performs a privileged operation, such as changing production infrastructure or access control |
| `tools[].schemaHash` | Digest of the tool's input schema and description |

`write` and `delete` count as mutations. `execute` does not, because its effects are not otherwise described.

### `permissions`

`permissions.declared` is what the agent's owner says it may do. `permissions.potential` is what an analysis says it could do: an upper bound. Both are arrays of grants.

| Grant field | Meaning |
|---|---|
| `target` | The system, such as `kubernetes` or `aws` |
| `action` | The verb or action, such as `patch` or `s3:GetObject` |
| `resource` | The resource, such as `deployments in payments` |
| `privileged` | Whether the grant is administrative, escalating or mutating production state |
| `basis` | Required. `declared` or `potential` |
| `source` | The analysis or file the grant came from |
| `path` | The path that grants it, as the source reports it |

Two grants are the same if `target`, `action` and `resource` match, whatever their `path`.

### `dataFlows[]`

A place data could reach, according to a data-boundary analysis such as Bonded.

| Field | Meaning |
|---|---|
| `destination` | Where the data lands |
| `region` | The ISO 3166-1 alpha-2 country code, when known. Absent means unresolved |
| `dataClasses` | Classes of data that could reach it |
| `kind` | The analysis's verdict, such as `egress`, `unresolved`, `excepted` or `openegress` |
| `path`, `source` | The path the data takes, and the analysis that reported it |

### `runs[]`

| Field | Meaning |
|---|---|
| `index` | Zero-based and in order. Required |
| `seed` | The seed the simulator used. Present for simulated runs |
| `durationMs` | Elapsed time from the first event's start to the last event's end |
| `outcome` | How the run ended (below) |
| `events` | The run's events, in strictly increasing `seq` order |
| `measuredCosts` | Costs reported by the system that incurred them |

`outcome`:

| Field | Meaning |
|---|---|
| `status` | `completed` (every step finished), `partial` (some steps failed but the run continued), `failed` (a step failed and the run stopped) or `terminated` (stopped from outside, for example by a timeout) |
| `taskCompleted` | Whether the functional task was completed. This is the scenario's or the importer's judgement, not Ballast's |
| `reason` | Why the run did not complete normally |
| `answerHash` | Digest of the agent's final answer |

Ballast does not judge whether an answer is correct. `taskCompleted` is whatever the producer says.

### Events

An event is a `modelCall` or a `toolCall`, distinguished by its `type` field. Both share these fields:

| Field | Meaning |
|---|---|
| `seq` | Sequence number within the run. Strictly increasing |
| `startMs`, `durationMs` | Offset from the start of the run, and duration, in milliseconds |
| `status` | `success`, `error`, `timeout` or `denied` (refused by a guard, sandbox or permission check) |
| `attempt` | 1 for the first attempt; higher for retries. Defaults to 1 |
| `retryOf` | The `seq` of the call this one retries. It must name an earlier event in the same run |
| `destination` | Where the call sends data: `host`, `region` and `dataClasses`. A missing or empty `region` makes the destination unresolved |
| `basis` | How the event is known. Required |

`modelCall` adds:

| Field | Meaning |
|---|---|
| `provider`, `model` | Required |
| `usage.inputTokens` | Input tokens billed at the full rate. Excludes cached tokens |
| `usage.outputTokens` | Output tokens |
| `usage.cachedInputTokens` | Input tokens served from a prompt cache. Defaults to 0 |
| `requestHash` | Digest of the request content |

`toolCall` adds:

| Field | Meaning |
|---|---|
| `callId` | Identifier of the call, unique within the run |
| `tool`, `server` | The tool, and the MCP server providing it |
| `operation` | `read`, `write`, `delete`, `execute` or `unknown` |
| `privileged` | Whether the call is privileged |
| `resource` | The resource acted on, such as `deployment/payments/checkout` |
| `argumentsHash` | Digest of the arguments |
| `arguments` | The arguments, only when content retention is on, and after redaction |
| `responseHash`, `responseBytes` | Digest and size of the response |
| `effects` | Consequences that can be priced or limited (below) |

A call "changes state" if its `operation` is `write` or `delete`, whatever its status. Ballast counts attempted mutations, including denied ones. Two successful calls are duplicates if they share tool, resource and `argumentsHash` within a run.

`effects[]`:

| Field | Meaning |
|---|---|
| `kind` | `compute`, `databaseQuery`, `storageOperation`, `networkEgress` or `embedding` |
| `quantity` | A decimal, written as a string |
| `unit` | `tokens`, `calls`, `queries`, `requests`, `vcpuSeconds` or `gigabytes` |
| `basis` | How the quantity is known |
| `description` | Optional. For `embedding`, it can name the embedding model for pricing |

`measuredCosts[]`: `component`, `amount` (decimal string), `currency` (three upper-case letters) and `source`. These are costs reported by the system that incurred them, such as a billing export. Ballast treats them as `confirmed`.

### `completeness`

| Field | Meaning |
|---|---|
| `missing` | A set of keys naming evidence the producer could not capture |
| `notes` | Free-text notes about gaps |

If either trace has `missing` entries, rule `BAL-EVD-001` applies. By default the decision is then `unknown`. Keys are free-form strings; Ballast does not check them against a list. The keys the producers in this repository write are:

| Key | Written by | Meaning |
|---|---|---|
| `toolCall.operation` | OTel import | A tool span has no `ballast.tool.operation` |
| `toolCall.privileged` | OTel import | A tool span has no `ballast.tool.privileged` |
| `toolCall.resource` | OTel import | A tool span has no `ballast.resource` |
| `toolCall.destination` | OTel import | A tool span has no `server.address` |
| `modelCall.destination` | OTel import | A model span has no `server.address` |
| `destination.region` | OTel import | A destination has no region, from `ballast.destination.region` or `--region-map` |
| `modelCall.usage` | OTel import | A model span has no token counts |
| `call.attempt` | OTel import | Always: GenAI spans cannot identify retries, so retry rules have no observed evidence |
| `modelCall.provider` | OTel import | A model span has no provider |
| `modelCall.model` | OTel import | A model span has no model |
| `outcome.taskCompleted` | OTel import | No `ballast.task.completed` attribute on an agent span |
| `permissions.potential` | Plimsoll adapter | Plimsoll could not follow a reference, so reach there is unknown |
| `dataFlows.potential` | Bonded adapter | Bonded could not place a destination, so where data can go is unknown |

The simulator writes no `missing` keys: a simulated trace is complete by construction, and says so in `notes`.

### `redaction`

| Field | Meaning |
|---|---|
| `mode` | `hash` (the default), `drop` or `retain` |
| `valuesRedacted` | The number of values replaced by a redaction marker |
| `rulesMatched` | The names of the rules that matched |

## Redaction

By default Ballast stores no raw content. Prompts, arguments, responses and answers are replaced by SHA-256 digests (`sha256:` followed by lower-case hex). A digest lets two runs be shown to have seen the same content, without storing it. Digests are computed over a canonical JSON form with sorted keys, so equal content always gives equal digests.

| Mode | Stored |
|---|---|
| `hash` (default) | A digest only |
| `drop` | Nothing, not even a digest |
| `retain` | The content after pattern redaction, plus a digest |

Set the mode in a scenario's `redaction` section:

```yaml
redaction:
  mode: retain
  patterns:
    - {name: ticket, regex: "INC-[0-9]+"}
```

Two properties are worth knowing.

- In `retain` mode, the digest is of the original content, before redaction. A digest of a short or guessable secret can be brute-forced. If that matters, use `drop`.
- In `drop` mode there are no argument digests, so the comparison cannot tell two calls to the same tool on the same resource apart by their arguments. Duplicate-call detection then sees them as the same call.

In `retain` mode every string is passed through the built-in patterns and any patterns you add. Each match is replaced by `[REDACTED:name]`. Only retained tool-call arguments are stored this way. Prompts, responses and answers are always stored as digests.

Built-in patterns:

| Name | Matches |
|---|---|
| `aws-access-key-id` | `AKIA` or `ASIA` followed by 16 upper-case letters or digits |
| `bearer-token` | `Bearer` followed by a token of at least 8 characters (case-insensitive) |
| `private-key` | A PEM block from `-----BEGIN … PRIVATE KEY-----` to `-----END … PRIVATE KEY-----` |
| `secret-assignment` | `password`, `passwd`, `secret`, `api_key`, `api-key`, `apikey` or `token`, followed by `:` or `=` and a value of at least 4 characters |
| `email-address` | An email address |
| `anthropic-or-openai-key` | `sk-` followed by at least 16 letters, digits, `-` or `_` |

Custom patterns use [Rust regex syntax](https://docs.rs/regex). Redaction is pattern matching. It will miss secrets that do not look like these patterns. Do not treat it as a guarantee that a retained trace is free of sensitive data.

## Versioning

Every document carries `apiVersion: ballast.dev/v1alpha1`. The `v1alpha1` label means the formats may still change.

- A document with a different `apiVersion` is rejected with an error that names the version this build reads. There is no automatic migration yet.
- While the version is `v1alpha1`, breaking changes can happen in any release. They are listed in [CHANGELOG.md](../CHANGELOG.md).
- The intention is to move to `v1beta1`, then `v1`, as the formats settle. A `v1` document will not be broken by a minor release. That is an intention, not a commitment yet made.
- The command-line exit statuses are stable now.

### JSON Schemas

The schemas in [`schemas/`](../schemas/) are generated from the Rust types, never written by hand:

| File | Document |
|---|---|
| `trace.schema.json` | `ExecutionTrace` |
| `scenario.schema.json` | `Scenario` |
| `policy.schema.json` | `RegressionPolicy` |
| `pricing.schema.json` | `PricingCatalogue` |
| `comparison.schema.json` | `Comparison` (from `ballast compare --format json`) |
| `check-result.schema.json` | `CheckResult` (from `ballast check --format json`) |

Regenerate them after any change to those types:

```sh
cargo build -p ballast-cli
./target/debug/ballast schema --dir schemas
```

Editors can use them for completion and validation, for example with a `# yaml-language-server: $schema=../schemas/policy.schema.json` comment at the top of a policy. Decimal fields are written as strings in documents Ballast produces, to keep exact precision.

Validate a trace without comparing it:

```sh
ballast validate baseline.json
```

`validate` checks the structure and these invariants: the `apiVersion` and `kind`; runs numbered from 0 in order; events in strictly increasing `seq`; every `retryOf` naming an earlier event in the same run; and valid currency codes on measured costs.
