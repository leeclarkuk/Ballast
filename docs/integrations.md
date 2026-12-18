# Integrations

Ballast turns other tools' output into evidence on a trace. Every adapter:

- reads the other tool's **documented JSON output** from a file. It does not run the tool, call its API or link to its code. See [ADR 0007](design-decisions/0007-integrations-consume-documented-json.md);
- reads upstream formats tolerantly: unknown fields are ignored, but required fields are checked and a missing one is an error;
- gives every item a basis and a provenance entry (`source`, `reference` and the **limitations the upstream tool documents**), which stay in the trace and in reports;
- marks the trace incomplete (`completeness.missing`) where the upstream tool said it could not follow a reference or place a destination.

| Adapter | Reads | Produces | Basis | Command-line flags |
|---|---|---|---|---|
| Plimsoll | `plimsoll check -o json` | Potential permissions beyond an agent's intent | `potential` | `--plimsoll FILE --plimsoll-agent NAME` |
| Bonded | `bonded check -o json` | Potential data flows out of a boundary | `potential` | `--bonded FILE [--bonded-boundary NAME]` |
| Lift | `lift scan -o json` | Potential Kubernetes RBAC permissions of one subject | `potential` | `--lift FILE --lift-subject SUBJECT` |
| OpenTelemetry GenAI | OTLP/JSON spans | A whole trace of model and tool calls | `observed` | `--otel FILE` |
| Gantry | Nothing | Nothing | n/a | n/a |

The Plimsoll, Bonded and Lift flags attach evidence to a trace you are recording from a scenario or an import. They can be combined:

```sh
ballast record --scenario scenarios/candidate.yaml \
               --plimsoll plimsoll.json --plimsoll-agent payments/triage \
               --bonded bonded.json --bonded-boundary rag-london/uk-only \
               --lift lift.json --lift-subject ServiceAccount/mcp-tools/ops-tools \
               --label commit=abc123 \
               --output candidate.json
```

What the attached evidence does to a decision: potential permissions feed `BAL-PRM-001` and `BAL-PRM-002`, and potential data flows feed `BAL-DAT-005`. Nothing else reads them. See [policies.md](policies.md).

**Every upstream result here is an upper bound or a description of reach, not a record of what an agent did.** A policy that fails on expanded reach is saying the candidate *could* do more. It is not saying the candidate *did*.

## How Ballast complements these tools

Ballast does not replace any of them.

- **Plimsoll** declares what an agent should be able to do and works out, from manifests, what it can really reach in Kubernetes and AWS. It answers "does this agent exceed its stated intent?" for one configuration. Ballast takes that result for the baseline and the candidate and answers "did the reach change between versions, alongside cost, behaviour and data?".
- **Bonded** follows every path data can take out of a stack, from manifests, and fails if one ends outside the allowed regions. It answers "where *can* data go?". Ballast adds "where did data go in these runs?" from the trace's destinations, and compares the two versions.
- **Lift** works out who can effectively do what in a Kubernetes cluster, following escalation paths. It answers "what can this identity really do?". Ballast carries one subject's findings on the trace so a change between versions is a policy question.
- **OpenTelemetry** is how real executions reach Ballast. Tools that collect and display traces keep that job; Ballast imports an export and compares two of them. See [landscape.md](landscape.md).

Plimsoll, Bonded and Lift analyse configuration. Ballast compares behaviour and consequences. A gate can use both.

## Plimsoll

Command: `ballast record --plimsoll FILE --plimsoll-agent NAME`. `NAME` is `Agent/payments/triage` or `payments/triage`. If the report has no such agent, Ballast lists the agents it does have.

Read from `plimsoll check -o json` (`Report{agents[], warnings}`, `Result{agent, intent, withinIntent, violations}`, `Violation{kind, target, summary, path, escalated}`).

| Plimsoll | Becomes |
|---|---|
| `kind: Excess` or `Denied` | One permission grant |
| `kind: Unresolved` | An entry noted on the trace, and `permissions.potential` is marked incomplete |
| Any other `kind` | An error. The adapter reads only these three kinds |
| `target` | `target` (such as `kubernetes` or `aws`) |
| `summary` | `action`, verbatim |
| The last ` → ` segment of `path` | `resource`. `unspecified` when `path` is empty |
| `Denied`, `escalated`, or a summary naming cluster-admin, AWS admin or IAM write | `privileged: true` |
| `path` | `path`, verbatim |

Grants have basis `potential` and source `plimsoll`. Plimsoll lists the same reach once for each path; Ballast keeps one grant per `target:action resource`, and a grant is privileged if any duplicate was.

**Limitations preserved on the trace:**

- Plimsoll reports **only reach that exceeds the agent's declared intent**, not its total reach. An agent within its intent produces no grants, however much it can do. The permissions on the trace are therefore the *excess*, not the whole.
- Plimsoll's AWS reach is an upper bound (see Plimsoll's own README).

## Bonded

Command: `ballast record --bonded FILE [--bonded-boundary NAME]`. The boundary may be `DataBoundary/<namespace>/<name>`, `<namespace>/<name>` or the bare name if it is unambiguous. It may be omitted only if the report holds exactly one boundary.

Read from `bonded check -o json` (`Report{boundaries[], warnings}`, `Result{boundary, findings}`, `Finding{kind, data, to, where, summary, path[], reason}`).

| Bonded finding | Becomes |
|---|---|
| `kind` (`Egress`, `Unresolved`, `Excepted`, `OpenEgress`) | `kind`, lower-cased |
| `to` | `destination` |
| `where` | `region`: the ISO country code (below) |
| `data` | `dataClasses` |
| `path` | `path`, joined with ` → `, followed by `[placed: <where>]` and, for an exception, `[reason: <reason>]` |

`where` is Bonded's location text: `aws/us-east-1 (US)`, a bare country code such as `US`, a cloud region with no country such as `aws/ap-east-1`, `EU`, or `any region`. The region is taken from the parenthesised country code, or from a bare two-letter upper-case code. `EU`, `any region`, a region with no country, and an absent `where` (always the case for `Unresolved` and `OpenEgress`) give no region, which Ballast treats as unresolved. The raw text is kept in `path`.

Every finding becomes a flow, including `Excepted` ones. Any `Unresolved` finding marks `dataFlows.potential` incomplete.

**Limitations preserved on the trace:**

- Bonded's result is an upper bound. It assumes every workload holds every class of data and removes a path only on proof, so it can report a path a stack never uses.
- Bonded reads manifests only. It cannot see what the manifests do not state, such as a bucket name built at runtime, and it never looks anything up on the network.

## Lift

Command: `ballast record --lift FILE --lift-subject SUBJECT`. The subject is as Lift names it, such as `ServiceAccount/mcp-tools/ops-tools`.

Read from `lift scan -o json` (`Report{cluster, summary, findings, warnings}`).

| Lift finding | Becomes |
|---|---|
| `target` equal to the subject | Selected |
| `suppressed` present | Excluded |
| (fixed) | `target: kubernetes` |
| `ruleID` | `action` |
| `title` and `namespace` | `resource`: `<title> (<namespace>)`, or `<title> (cluster-wide)` |
| `severity` `high` or `critical`, or `escalated` | `privileged: true` |
| The first of `paths` | `path` |

Findings that Lift marks as not new against its own baseline are still imported: a baselined grant is still reach. An unknown severity is an error.

**Limitations preserved on the trace:**

- Lift reports what Kubernetes RBAC grants, not what the agent did.
- Lift reads only the manifests or cluster it was given, and covers Kubernetes RBAC only, not AWS or other systems.
- Lift reports only subjects that have findings. A subject with no findings is absent from the report, so it cannot be told apart from a mistyped name. Ballast treats that as an error and lists the subjects it does find. A clean subject therefore cannot be attached.

## OpenTelemetry GenAI spans

Command: `ballast record --otel FILE --output trace.json`, with `--agent-name`, `--agent-version`, `--scenario-id` (default `imported`) and `--region-map HOST=CC` (repeatable).

### Input

The input is OTLP/JSON: the JSON encoding of an `ExportTraceServiceRequest` (`resourceSpans[].scopeSpans[].spans[]`), as written by the OpenTelemetry Collector's file exporter or an OTLP/HTTP JSON endpoint. A file with one request per line is also accepted. Identifiers are hex strings; timestamps and 64-bit integers can be decimal strings or numbers.

**OTLP/protobuf is not read.** Export OTLP/JSON. Duplicate spans (same `traceId` and `spanId`) are ignored and counted in a completeness note. The import is limited to 100,000 spans by default, and fails with an error beyond that; raise the limit with `--max-spans`. Every import needs `--scenario-id`, so that traces of different tasks are never compared as if they were the same.

### Conventions status

The attribute names follow the OpenTelemetry GenAI semantic conventions, which are in **Development** status: nothing in the GenAI namespace is stable. The conventions now live in the `open-telemetry/semantic-conventions-genai` repository; the importer was written against v0.1.0. Expect attribute renames. Ballast records the limitation on every imported trace: "OpenTelemetry GenAI semantic conventions are in Development status and may change." See [landscape.md](landscape.md) for the research behind this choice.

### Mapping

One run is built for each distinct `traceId`, ordered by the earliest span start, then by `traceId`. Events are ordered by start time, then `spanId`, and numbered from 0. `startMs` is relative to the run's earliest span of any kind. Every event has basis `observed`, and the trace has origin `imported`.

| `gen_ai.operation.name` | Becomes |
|---|---|
| `chat`, `text_completion`, `generate_content`, `embeddings` | A model call |
| `execute_tool` | A tool call |
| `invoke_agent` | The run's outcome and the agent identity. Not an event |
| Anything else, or absent | Ignored, and counted in a completeness note |

| Attribute | Becomes |
|---|---|
| `gen_ai.provider.name` (else the deprecated `gen_ai.system`) | `modelCall.provider` |
| `gen_ai.response.model` (else `gen_ai.request.model`) | `modelCall.model` |
| `gen_ai.usage.input_tokens` | `usage.inputTokens`, less cached tokens (below) |
| `gen_ai.usage.output_tokens` | `usage.outputTokens` |
| `gen_ai.usage.cache_read.input_tokens` | `usage.cachedInputTokens` |
| `gen_ai.tool.name` (else the span name after `execute_tool `) | `toolCall.tool` |
| `gen_ai.tool.call.id` (else the span id) | `toolCall.callId` |
| `server.address` | `destination.host`. `server.port` is not kept |
| `gen_ai.agent.name`, `gen_ai.agent.version` | The agent identity, unless the command-line options override them |
| Span `status.code` 2 or `STATUS_CODE_ERROR` | Call status `error` |

The status codes accepted are 0, 1, 2 and the `STATUS_CODE_*` names. A model span with a missing provider, model or usage is imported and listed as missing. If the agent's name or version is in neither the spans nor the options, the import fails and says which option to pass.

Not read: `gen_ai.usage.cache_write.input_tokens` and its pre-release spelling `cache_creation`, reasoning-token and per-modality counts, `gen_ai.conversation.id`, `server.port`, `error.type`, and the opt-in content attributes. The importer does not record which convention version it detected. Only the one status code distinguishes an error: a timeout or a denial cannot be told from an error.

### Cached tokens

Ballast's own `inputTokens` field means input tokens billed at the full rate, excluding cached ones, because cached tokens have their own price. The importer records `input_tokens − cache_read.input_tokens`.

This follows the conventions, confirmed against the specification at semantic-conventions-genai v0.1.0 (`model/gen-ai/registry.yaml`):

- `gen_ai.usage.input_tokens` "SHOULD include cached tokens and input tokens of all modalities".
- `gen_ai.usage.cache_read.input_tokens` and `gen_ai.usage.cache_write.input_tokens` each "SHOULD be included in `gen_ai.usage.input_tokens`".
- For Anthropic, whose API reports cached tokens separately, instrumentations "MUST" add them to compute `gen_ai.usage.input_tokens` (`docs/anthropic/README.md`).

Three consequences are recorded on the trace rather than hidden:

- **Cache writes** stay in `inputTokens` and are priced at the normal input rate. A provider that charges a premium for cache writes is under-estimated; the trace notes when cache writes occurred. The pre-v0.1.0 name `gen_ai.usage.cache_creation.input_tokens` is also read.
- **Inconsistent counts.** If cache reads exceed `input_tokens`, the instrumentation evidently reported input without the cache, against the conventions. The importer cannot recover the true figure, so it lists `modelCall.usage` as missing and the cost becomes unknown.
- **Instrumentation that omits cache reads.** `opentelemetry-instrumentation-openai-v2` 2.4b0 sets no `cache_read` attribute even when the provider reports cached tokens (see [the real-output fixture](../fixtures/integrations/upstream/README.md)). Every input token is then priced at the full rate, an over-estimate rather than an under-estimate.

### Ballast extension attributes

GenAI spans say nothing about what a tool does or where it sends data, and the conventions define no cost, region or mutation attribute. These **Ballast-specific, optional** attributes fill the gap. They are not part of the OpenTelemetry conventions.

| Attribute | On | Meaning |
|---|---|---|
| `ballast.tool.operation` | `execute_tool` | `read`, `write`, `delete` or `execute` |
| `ballast.tool.privileged` | `execute_tool` | Boolean |
| `ballast.resource` | `execute_tool` | The resource acted on |
| `ballast.destination.region` | Any call with `server.address` | ISO 3166-1 alpha-2 country code |
| `ballast.data.classes` | Any call with `server.address` | An array, or a comma-separated string |
| `ballast.task.completed` | `invoke_agent` | Boolean |

An invalid value (for example a region that is not a two-letter code) is an error. A destination's region can also come from `--region-map HOST=CC`, matched case-insensitively on the host.

### What stays unknown

Anything the spans do not state is recorded as unknown, never guessed, and named in `completeness.missing`: `toolCall.operation`, `toolCall.privileged`, `toolCall.resource`, `toolCall.destination`, `modelCall.destination`, `destination.region`, `modelCall.usage`, `modelCall.provider`, `modelCall.model`, `outcome.taskCompleted`, and always `call.attempt`, because retries cannot be identified from GenAI spans. Missing token usage also makes the trace's cost unknown rather than zero.

By default a missing key makes `BAL-EVD-001` return `unknown` (exit status 4). In practice, an import from plain GenAI spans, with no `ballast.*` attributes, will not pass a default policy. That is intentional: the policy cannot tell whether a tool mutated state. Either add the attributes at the source, use `--region-map` for regions, or set `spec.evidence.incomplete` to `warn` or `ignore` knowing what you give up.

Other limits of the import:

- **GenAI spans do not identify retries**, so every call is recorded as `attempt: 1`. Rules about retries cannot see retries in imported traces.
- A run is `failed` when an `invoke_agent` span has an error status, `partial` when only a model or tool call failed, and `completed` otherwise. `taskCompleted` comes from `ballast.task.completed`; without it, it is `false` and listed as missing.
- Only exported spans are seen. Dropped, sampled-out and unexported spans are absent.
- A tool called with conflicting operations has its operation recorded as unknown.
- Prompts and responses are never read, even if the spans carry them. The import stores no content.

## Gantry

Gantry describes itself as "LLM applications in Rust, built from parts you can swap". Its repository contains only a one-line README. It publishes no tracing or execution-record interface, so there is nothing for an adapter to read, and Ballast does not guess at a format.

**No Gantry integration exists.** The `gantry` module in `ballast-integrations` is an empty placeholder. Until Gantry documents an interface, instrument a Gantry application with OpenTelemetry GenAI spans and use the OpenTelemetry importer.

## Other projects in the same family

Ballast has no integration with Stevedore (which converts a Docker Compose file into Kubernetes manifests) or the AWS Emulator Arena (which publishes how AWS emulator workflows behave). Stevedore's output is the kind of manifest Plimsoll, Lift and Bonded read, so it can feed them; that is outside Ballast.

## Fixtures and testing

Two kinds of fixture test the adapters. [`fixtures/integrations/upstream/`](../fixtures/integrations/upstream/README.md) holds unedited real output: Plimsoll, Bonded and Lift run on their own demonstrations at recorded commits, and spans from the real OpenTelemetry OpenAI instrumentation. Small synthetic fixtures in [`fixtures/integrations/`](../fixtures/integrations/) cover edge cases those demonstrations do not. Ballast has not been verified against the output of every released version of Plimsoll, Bonded or Lift. If an upstream format changes, a required field going missing is an error, and an unknown `kind` or severity is an error with a message saying to update Ballast.
