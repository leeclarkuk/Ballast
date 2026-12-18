# Ballast competitive landscape

## 1. Purpose and method

This document places Ballast among the tools that trace, evaluate, gate, observe and govern AI agents. Its purpose is practical. It shows where Ballast would duplicate work that others already do well, and where it can add something distinct. It is not marketing copy.

**Date of research:** December 2026 (pages fetched on 18 December 2026).

**Method.** For each product we read the vendor's own documentation, its GitHub repository or the specification itself. Where we use news coverage, we cite it as such. We checked licences and repository activity with the GitHub API. Every claim below links to a page we fetched. Where a page could not be fetched, or a claim rests only on secondary coverage, we say so.

**Caveat.** This field changes month by month. Three of the products below changed ownership during 2026, and the OpenTelemetry GenAI conventions moved repository in November 2026. Check the linked sources before you rely on any row in this document.

**Ballast in one paragraph.** Ballast is an Apache-2.0 Rust CLI that runs locally and offline. It compares a *baseline* agent execution trace with a *candidate* trace and reports operational changes: cost (decimal FinOps), new tool calls, duplicate or retried operations, infrastructure mutations, new external data destinations or regions, changes in permission reach, and changes in latency and tokens. A deterministic YAML policy then turns those changes into a `pass`, `warn`, `fail` or `unknown` CI decision, with evidence for each finding. No LLM decides the outcome.

## 2. Summary table

Key: ✔ supported as documented; ◐ partial or indirect; ✘ not found in the documentation we read; ? unverified.

| Product | Category | Primary focus | Agent trace capture | Cost tracking | CI gating | Deterministic policy | Offline / local | Licence |
|---|---|---|---|---|---|---|---|---|
| Promptfoo | Eval and red-team CLI | Prompt, agent and RAG testing; red teaming | ✔ built-in OTLP receiver | ◐ `cost` assertion (per test threshold) | ✔ | ◐ deterministic assertions plus LLM-graded ones | ✔ evals run locally; model calls go to providers | MIT (now part of OpenAI) |
| DeepEval | Eval framework | LLM and agent metrics, pytest-style | ✔ `@observe` tracing | ✘ none found in README | ✔ `deepeval test run` | ◐ mostly LLM-judged metrics; some deterministic | ◐ framework local; judges usually remote | Apache-2.0 |
| LangSmith | Observability and eval platform | Tracing, evals, experiments | ✔ | ✔ price table and manual cost | ◐ via pytest/Vitest/Jest | ◐ code evaluators | ◐ self-host is an Enterprise add-on | Proprietary |
| Braintrust | Eval and observability platform | Experiments, scorers, online scoring | ✔ | ✔ per trace | ✔ `eval-action`, `fail_on_regression` | ◐ score-based, scorers may be LLMs | ? not verified | Proprietary platform; `autoevals` MIT |
| Arize Phoenix | Observability and eval | OTel/OpenInference tracing, evals, experiments | ✔ | ✔ LiteLLM-sourced price table | ◐ via test frameworks | ◐ | ✔ self-host, can run without internet | Elastic License 2.0 |
| UK AISI Inspect AI | Evaluation framework | Model and agent evals, sandboxed | ✔ eval logs | ✔ cost limits from configured prices | ◐ not CI-focused | ◐ scorers may be text match or model-graded | ✔ | MIT |
| AgentReplay (halleylabs) | Trace protocol and replay harness | Turn failed runs into replay tests | ✔ own JSON trace format | ✘ | ✔ `gate` command | ✔ deterministic assertions | ✔ | Unstated (GitHub: NOASSERTION) |
| AgentReplay (agentreplay.dev) | Local desktop observability and evals | Tracing and evaluators | ✔ | ? | ? | ? | ✔ claims 100% local | AGPL-3.0 |
| Recovery-Bench | Research benchmark | Agent recovery from mistakes | n/a | n/a | n/a | n/a | n/a | n/a |
| OTel GenAI semconv | Specification | Telemetry schema for GenAI and agents | Schema only | Token fields only, no cost | n/a | n/a | n/a | Apache-2.0 |
| MCP Inspector | MCP developer tool | Inspecting and debugging MCP servers | ✘ | ✘ | ◐ CLI and JSON output for scripts | ✘ assertions live in your scripts | ✔ | MIT moving to Apache-2.0 |
| mcp-eval (LastMile AI) | MCP eval framework | Testing MCP servers and agents | ✔ OTel-based | ? | ✔ | ◐ tool assertions plus LLM judge | ◐ | Apache-2.0 |
| Invariant Guardrails (Snyk) | Runtime guardrails | Rule-based proxy for LLM and MCP traffic | ◐ inspects traffic | ✘ | ✘ runtime, not CI | ✔ rule language | ◐ | Apache-2.0 |
| Lakera (Check Point) | Runtime AI security | Prompt-attack defence, red teaming | ✘ | ✘ | ✘ | ✘ | ✘ SaaS | Proprietary |
| Credo AI | Governance platform | Registry, risk, compliance policy packs | ✘ | ✘ | ✘ | ◐ governance workflow, not an inline gate | ✘ SaaS | Proprietary |
| Microsoft Agent Governance Toolkit | Runtime policy toolkit | Pre-execution policy enforcement for agents | ◐ | ? | ? | ✔ YAML, Rego, Cedar | ✔ library | MIT |
| Langfuse | Observability platform | Tracing, evals, prompts, gateway | ✔ OTel-native | ✔ model definitions, pricing tiers | ◐ | ◐ | ✔ self-host | MIT core plus `ee/` (owned by ClickHouse) |
| Helicone | Proxy, gateway, observability | Request logging via gateway | ◐ | ◐ | ✘ | ✘ | ? | Apache-2.0 (maintenance mode) |
| OpenLLMetry (Traceloop) | Instrumentation | OTel instrumentation for LLM SDKs | ✔ emits spans | ◐ token attributes | ✘ | ✘ | ✔ | Apache-2.0 |
| Datadog LLM / Agent Observability | Commercial APM | Production agent monitoring | ✔ | ✔ dashboards | ✘ | ✘ | ✘ SaaS | Proprietary |
| Small baseline-diff CLIs (taskgate, agentprdiff, TraceDiff OSS, agent-ci-regression-gate, AgentDiff) | CI regression gates | Baseline vs candidate trace diffs | ✔ own formats, some OTel | ✔ mostly float USD | ✔ | ✔ threshold policies | ✔ | MIT |

The final row was not on our original brief. We added it because a search for "baseline vs candidate agent trace CI gate" found several small projects that overlap directly with Ballast's core loop (see §3.13).

## 3. Products

### 3.1 Promptfoo

Promptfoo is an open-source CLI and library for testing "prompts, agents, and RAGs", with red teaming and vulnerability scanning ([GitHub README](https://github.com/promptfoo/promptfoo)). The README states that it is MIT licensed, that "LLM evals run 100% locally", and that "Promptfoo is now part of OpenAI". OpenAI announced the acquisition on 9 March 2026 and said it plans to integrate Promptfoo into OpenAI Frontier ([OpenAI announcement](https://openai.com/index/openai-to-acquire-promptfoo/)).

Relevant to Ballast:

- **Assertions** ([expected outputs docs](https://www.promptfoo.dev/docs/configuration/expected-outputs/)):
  - `cost` and `latency` threshold checks.
  - Tool-call schema checks: `is-valid-openai-tools-call` and `is-valid-function-call`.
  - `tool-call-f1`.
  - Trajectory assertions: `trajectory:tool-used`, `trajectory:tool-args-match`, `trajectory:tool-sequence` and `trajectory:step-count`.
  - Trace assertions: `trace-span-count`, `trace-span-duration` and `trace-error-spans`.
- **Tracing.** A built-in OTLP receiver listens on 127.0.0.1:4318 and links incoming spans to test cases. Traces are stored in SQLite and pruned after 30 days by default ([tracing docs](https://www.promptfoo.dev/docs/tracing/)).
- **CI.** The CI guide shows `--fail-on-error`, a pass-rate script and a GitHub Action ([CI/CD docs](https://www.promptfoo.dev/docs/integrations/ci-cd/)). Pass/fail comes from test assertions or a pass-rate threshold.
- **Red teaming.** Plugins cover excessive agency, BOLA and BFLA, and scans can run in CI ([red-team docs](https://www.promptfoo.dev/docs/red-team/)).

**Assessment.** Promptfoo is the closest mature tool to Ballast. It already supports deterministic trace and trajectory assertions in CI. However, its unit is a *test case with expected behaviour*, not a *diff between two versions' executions*. We did not find features for decimal cost provenance, data-destination or region changes, or infrastructure-mutation classification.

### 3.2 DeepEval (Confident AI)

DeepEval is an Apache-2.0, pytest-like framework for "unit testing LLM apps". It runs with `deepeval test run` and claims to integrate with any CI/CD environment ([GitHub](https://github.com/confident-ai/deepeval)). Its agent metrics are Task Completion, Tool Correctness, Step Efficiency and Plan Adherence. Tracing through `@observe()` captures "the ordered sequence of model decisions, tool calls, and intermediate steps".

Most of its metrics use an LLM as judge, through G-Eval or the "deterministic LLM-as-a-judge" DAG builder. `ToolCorrectnessMetric` is the exception: it is deterministic unless you pass `available_tools`, in which case an LLM also judges whether the calls were optimal ([Tool Correctness docs](https://deepeval.com/docs/metrics-tool-correctness)). The README does not mention cost tracking.

**Assessment.** DeepEval is an answer-quality and behaviour framework. Ballast should not compete with it.

### 3.3 LangSmith

LangSmith supports offline evaluations ("pre-deployment testing") and online evaluations ("production monitoring"). It compares experiments side by side, supports pairwise evaluators, and offers both code evaluators ("deterministic, rule-based functions") and LLM-as-judge evaluators. Evaluations can run under pytest, Vitest or Jest ([evaluation concepts](https://docs.langchain.com/langsmith/evaluation-concepts)).

Cost is calculated from token counts and a model pricing table, matched on `ls_model_name` and `ls_provider`. Costs are grouped by input, output and other, with subtypes such as cache reads. Manual `total_cost` can be attached to tool runs. Notably, "LangSmith does not reflect updates to the model pricing map in the costs for traces" that were already logged ([cost tracking](https://docs.langchain.com/langsmith/cost-tracking)). Self-hosting is "an add-on to the Enterprise plan" ([self-hosted](https://docs.langchain.com/langsmith/self-hosted)).

*Not fetched:* `docs.langchain.com/langsmith/calculate-token-based-costs` returned 404.

### 3.4 Braintrust

Braintrust records "requests, model and tool calls, outputs, cost, and latency", turns them into datasets, and lets you "compare experiments for improvements and regressions" ([docs home](https://docs.braintrust.dev/)).

In CI, `braintrustdata/eval-action` runs evals on pull requests and posts a comment with the results. With `fail_on_regression: true`, the step fails when `bt eval` reports *score* regressions against a baseline experiment. Metric regressions are only exposed as an output, which you must gate yourself ([run in CI](https://docs.braintrust.dev/evaluate/run-in-ci)).

**Assessment.** Braintrust gates on regressions in eval scores. Ballast gates on changes in operational behaviour. These are related but different. We did not verify Braintrust's self-hosting or hybrid options.

### 3.5 Arize Phoenix

Phoenix is built on OpenTelemetry, with OpenInference instrumentation. It runs as a single container on SQLite or PostgreSQL and "can work without internet access". It supports evaluators, experiments and CI tests through pytest, Vitest or Jest ([GitHub](https://github.com/Arize-ai/phoenix)). The repository LICENSE is Elastic License 2.0, so Phoenix is source-available rather than OSI open source.

Cost is calculated when spans are ingested, using prices from LiteLLM's model price list, which is refreshed about daily. Costs are not recalculated when prices change. Agent and tool spans carry no cost of their own. The calculation uses OpenInference attributes such as `llm.token_count.prompt` and `llm.model_name` ([cost tracking](https://arize.com/docs/phoenix/tracing/how-to-tracing/cost-tracking)).

### 3.6 UK AISI Inspect AI

Inspect is the UK AI Security Institute's MIT-licensed evaluation framework ([docs](https://inspect.aisi.org.uk/), [GitHub](https://github.com/UKGovernmentBEIS/inspect_ai)). An evaluation is built from tasks, solvers and scorers. Agents include a `react()` agent and external agents such as Claude Code and Codex CLI. Tools can be MCP tools, and sandboxes include Docker and Kubernetes.

- **Limits.** Inspect enforces message, token, time, working-time, turn and cost limits. Cost is "computed from token usage and model cost data" supplied through `set_model_cost()` or `--model-cost-config`, in dollars per million tokens, with fields for input, output and cache read and write ([setting limits](https://inspect.aisi.org.uk/setting-limits.html)). The page does not state the numeric precision.
- **Caching.** Model responses are cached on model, configuration, message history, epoch and tools. The docs describe this as a route to "increased determinism" ([caching](https://inspect.aisi.org.uk/caching.html)).

**Assessment.** Inspect is a capability and safety evaluation harness, not a CI diff gate. Its eval logs could be a useful source of traces for Ballast to import, but we have not verified the log schema.

*Not fetched:* `inspect.aisi.org.uk/errors-and-limits.html` returned only a redirect stub.

### 3.7 AgentReplay (ambiguous)

The name is ambiguous. We found at least two unrelated projects with it, plus several similarly named packages ([search results included](https://pypi.org/project/agentrr/0.1.0a1/) `agentrr` and others).

- **halleylabs/agentreplay** ([GitHub](https://github.com/anzal1/agentreplay); the URL redirects to `halleylabs/agentreplay`). This is "a language-neutral trace protocol and replay harness for production AI agents".
  - It stores runs as `agentreplay.trace.v1` JSON.
  - Commands include `agentreplay diff` (baseline vs candidate) and `gate`.
  - Deterministic assertions include `tool_called`, `tool_not_called`, `requires_approval`, `tool_order`, `arg_matches`, `max_tool_calls`, `side_effect_exists` and `redaction_applied`.
  - It describes itself as "an installable alpha". It had 3 stars and its last push was in October 2026. We found no cost features.
  - **Conceptually, this is the closest project to Ballast that we found.**
- **agentreplay/agentreplay** ([Product Hunt](https://www.producthunt.com/products/agentreplay)). This is an AGPL-3.0 Rust/Tauri desktop app for local observability and evals, with "20+ evaluators". We did not review its features in depth.

### 3.8 RecoveryBench

We could not find a product called "RecoveryBench". The nearest match is **Recovery-Bench**, a research benchmark by Tan, Lin, Sen and Zaharia, presented at a NeurIPS 2025 workshop ([NeurIPS page](https://neurips.cc/virtual/2025/122490)). It tests whether agents can recover when they start from the environment and action history of a failed attempt. It is built on Terminal-Bench tasks and originated at Letta.

Letta's blog post ([letta.com/blog/recovery-bench](https://www.letta.com/blog/recovery-bench)) returned HTTP 403, so the Letta attribution and the Terminal-Bench basis come from search snippets and are **unverified**. Recovery-Bench measures model capability. It is not a CI tool, so it does not compete with Ballast. Do not confuse it with RecoverBench, a separate robotics benchmark.

### 3.9 OpenTelemetry GenAI semantic conventions

**Where the spec lives now.** The GenAI pages on opentelemetry.io now say "This page has moved and is no longer maintained in this repository" ([old spans page](https://opentelemetry.io/docs/specs/semconv/gen-ai/gen-ai-spans/)). The conventions now live in a separate repository, [open-telemetry/semantic-conventions-genai](https://github.com/open-telemetry/semantic-conventions-genai). Its first standalone release, **v0.1.0**, was published on **21 November 2026** ([releases](https://github.com/open-telemetry/semantic-conventions-genai/releases)). The release notes list changes since semantic-conventions v1.41.0 and say v0.1.0 depends on semantic-conventions v1.45.0. The generated span docs link to upstream v1.46.0.

**Status.** The [docs README](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/README.md) is marked **"Status: Development"**, and so is every span, metric and event table we read. In `model/gen-ai/registry.yaml` we counted 142 `stability: development` entries and no `stability: stable` entries. The project's guidance is to use a schema URL of the form `https://opentelemetry.io/schemas/semconv-genai-dev/X.Y.Z-dev` ([README](https://github.com/open-telemetry/semantic-conventions-genai)). **Nothing in the GenAI namespace is stable.** Expect further breaking renames.

**Span types in v0.1.0** ([registry spans directory](https://github.com/open-telemetry/semantic-conventions-genai/tree/main/docs/gen-ai/registry/spans)):

- `gen_ai.client.inference` (kind CLIENT)
- `gen_ai.execute_tool` (INTERNAL; span name `{gen_ai.operation.name} {gen_ai.tool.name}`)
- `gen_ai.client.invoke_agent` (CLIENT)
- `gen_ai.invoke_agent.internal` (INTERNAL)
- `gen_ai.create_agent.client`
- `gen_ai.plan.internal`
- `gen_ai.retrieval`
- `gen_ai.memory.client`
- `gen_ai.client.embeddings`

**Attribute names Ballast should map.** These come from the [client inference span](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.client.inference.md), [execute tool span](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.execute_tool.md), [client invoke agent span](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.client.invoke_agent.md) and [internal invoke agent span](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.invoke_agent.internal.md).

| Concept | Attribute | Requirement level (inference span unless noted) |
|---|---|---|
| Operation name | `gen_ai.operation.name` | Required. Values in the registry: `chat`, `generate_content`, `text_completion`, `embeddings`, `retrieval`, `create_agent`, `invoke_agent`, `execute_tool`, `invoke_workflow`, `plan` |
| Provider | `gen_ai.provider.name` | Required. Replaces the deprecated `gen_ai.system`; the value `mistral_ai` was renamed `mistral` |
| Request model | `gen_ai.request.model` | Conditionally required, if available |
| Response model | `gen_ai.response.model` | Recommended |
| Response id | `gen_ai.response.id` | Recommended |
| Finish reasons | `gen_ai.response.finish_reasons` | Recommended |
| Input tokens | `gen_ai.usage.input_tokens` | Recommended |
| Output tokens | `gen_ai.usage.output_tokens` | Recommended |
| Cache read tokens | `gen_ai.usage.cache_read.input_tokens` | Recommended when available and non-zero |
| Cache write tokens | `gen_ai.usage.cache_write.input_tokens` | Recommended; **renamed from** `gen_ai.usage.cache_creation.input_tokens` in v0.1.0 |
| Reasoning tokens | `gen_ai.usage.reasoning.output_tokens` | Recommended when non-zero. Per-modality variants such as `gen_ai.usage.text.input_tokens` and `gen_ai.usage.audio.output_tokens` also exist |
| Tool name | `gen_ai.tool.name` | Required on `gen_ai.execute_tool` |
| Tool call id | `gen_ai.tool.call.id` | Conditionally required on `gen_ai.execute_tool` |
| Tool type / description | `gen_ai.tool.type`, `gen_ai.tool.description` | Recommended |
| Tool arguments / result | `gen_ai.tool.call.arguments`, `gen_ai.tool.call.result` | Opt-in |
| Agent name | `gen_ai.agent.name` | Conditionally required. Also replaces `gen_ai.workflow.name` |
| Agent id | `gen_ai.agent.id` | Conditionally required on `gen_ai.client.invoke_agent`; **removed from internal agent spans** |
| Agent version | `gen_ai.agent.version` | Client invoke-agent span only; removed from the internal span |
| Conversation id | `gen_ai.conversation.id` | Conditionally required |
| Server address / port | `server.address` / `server.port` | Recommended / conditionally required if address set (upstream attributes) |
| Error | `error.type` | Conditionally required on error |
| Content | `gen_ai.input.messages`, `gen_ai.output.messages`, `gen_ai.system_instructions`, `gen_ai.tool.definitions` (plus `_ref` variants for external storage) | Opt-in |

**Metrics changes.** The `gen_ai.client.token.usage` histogram and its `gen_ai.token.type` attribute were replaced by `gen_ai.client.inference.operation.input_tokens` and `.output_tokens`. A new family covers per-usage token counts, for example `gen_ai.client.inference.usage.cache_read.input_tokens` ([client inference doc](https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/client-inference.md)). The old opentelemetry.io attribute registry still lists `gen_ai.system` as deprecated in favour of `gen_ai.provider.name` ([registry page](https://opentelemetry.io/docs/specs/semconv/registry/attributes/gen-ai/)).

**What the spec does not cover.** It defines no cost or price attribute. It also has no notion of a data destination, a region, or whether a tool call mutates state. All three are central to Ballast. The repository also contains MCP and A2A conventions, which we did not review in detail.

**Implication for Ballast.** An OTel importer should accept both pre-split names (`gen_ai.system`, `cache_creation`) and v0.1.0 names. It should record which convention version it detected. It should also treat token fields as *reported*, since all of them are "Recommended" rather than required.

### 3.10 MCP testing tools

- **MCP Inspector** ([GitHub](https://github.com/modelcontextprotocol/inspector)). This is the official MCP developer tool, with a web UI, TUI and CLI. Its repository description reads "Deterministic testing tools for MCP servers". The CLI is "scriptable … for automation, CI", but assertions happen in your own shell script, for example with `--format json` and `jq`. Its licence is moving from MIT to Apache-2.0.
- **mcp-eval** by LastMile AI ([PyPI](https://pypi.org/project/mcpevals/), [GitHub](https://github.com/lastmile-ai/mcp-eval)). An Apache-2.0, pytest-style framework with tool assertions such as `Expect.tools.was_called`, LLM judges and OTel-derived metrics. The last push was in November 2025.
- **mcp-evals** by mclenhard ([GitHub](https://github.com/mclenhard/mcp-evals)). An MIT npm package and GitHub Action in which an LLM grades each evaluation on a 1–5 scale.

These tools test whether an MCP server works and whether a model uses its tools. They do not compare the operational consequences of two agent versions.

### 3.11 Agent governance and guardrails

- **Invariant Guardrails** ([GitHub](https://github.com/invariantlabs-ai/invariant)). An Apache-2.0 proxy that applies "Python-inspired matching rules" to LLM and MCP traffic. Rules can express tool-to-tool data flows, such as `(call: ToolCall) -> (call2: ToolCall)`. Snyk acquired Invariant Labs in June 2025 ([Snyk announcement](https://snyk.io/news/snyk-acquires-invariant-labs-to-accelerate-agentic-ai-security-innovation)). The repository was last pushed in January 2026.
- **Lakera.** Check Point announced on 16 September 2025 that it would acquire Lakera. It described Lakera's offerings as pre-deployment AI red teaming and runtime "AI Agent Security" ([press release](https://www.checkpoint.com/press-releases/check-point-acquires-lakera-to-deliver-end-to-end-ai-security-for-enterprises/)). We did not verify that the deal closed. These are runtime security products.
- **Credo AI** ([site](https://www.credo.ai/)). Provides an AI registry, risk intelligence, a "Policy Engine" with packs for the EU AI Act, NIST AI RMF and ISO 42001, and agent registration. The site describes a governance and monitoring workflow, not an inline gate.
- **Microsoft Agent Governance Toolkit** ([announcement](https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit/), [GitHub](https://github.com/microsoft/agent-governance-toolkit)). Released under MIT in April 2026. Its components include Agent OS, a stateless engine that applies policy before each action and accepts "YAML rules, OPA Rego, and Cedar", plus Agent Mesh (identity), Agent Runtime, Agent SRE and Agent Compliance. The post also mentions a semantic intent classifier, which is not purely deterministic.

**Assessment.** These products enforce policy *at runtime, on each action*, or manage governance paperwork. Ballast applies policy *before deployment, to the difference between two versions*. The two approaches complement each other. A Ballast finding such as "the candidate gained a new write tool" is a natural input to a runtime policy review.

### 3.12 Observability backends and instrumentation

- **Langfuse** ([GitHub](https://github.com/langfuse/langfuse)). Describes itself as an open-source AI engineering platform "built on OpenTelemetry" that you can self-host. Its LICENSE is MIT outside `ee/` directories, with copyright held by ClickHouse, Inc. ClickHouse announced the acquisition on 16 January 2026 ; Langfuse says "There are no planned changes to licensing" and that self-hosting remains supported ([Langfuse announcement](https://langfuse.com/blog/announcing-acquisition)). Cost tracking uses model definitions with regex matching and conditional pricing tiers. Ingested cost takes priority over inferred cost. Langfuse warns that usage keys must not overlap, or cached tokens are counted twice ([token and cost tracking](https://langfuse.com/docs/observability/features/token-and-cost-tracking)).
- **Helicone** ([docs](https://docs.helicone.ai/)). An OpenAI-compatible gateway with request logging, licensed Apache-2.0. Mintlify acquired it, and on 3 March 2026 announced: "Helicone will continue operating in maintenance mode" ([Mintlify](https://www.mintlify.com/blog/mintlify-acquires-helicone)). Reports of a second sale to Experiential Labs in December 2026 appear only in search-result snippets (e.g. [Dealroom](https://dealroom.co/news/179168-experiential-labs-acquires-llm-observability-startup-helicone), not fetched) and are **unverified**. Helicone's own post (`helicone.ai/blog/joining-mintlify`) returned 404.
- **OpenLLMetry / Traceloop** ([GitHub](https://github.com/traceloop/openllmetry)). Apache-2.0 OTel instrumentation for LLM providers, vector databases and frameworks, which exports to many backends. The README says "Our semantic conventions are now part of OpenTelemetry!".
- **Datadog** ([docs](https://docs.datadoghq.com/llm_observability/)). Now titled Agent Observability. It provides traces in which spans represent agent decisions, plus cost and latency dashboards and automated "Insights". Datadog says it supports OTel GenAI conventions v1.37 and later ([blog](https://www.datadoghq.com/blog/llm-otel-semantic-convention/)).

**Assessment.** These products are where traces *live*. Ballast should consume their exports and should not try to become a backend.

### 3.13 Small baseline-vs-candidate CI gates (direct overlap)

We found several MIT-licensed Python projects from late 2026, each with few or no stars, that implement parts of Ballast's core loop:

- **taskgate** ([GitHub](https://github.com/randhirk/taskgate)). "Fail CI when an AI agent task costs more, calls more tools, or repeats a mutation." It has a `duplicate-mutation` rule keyed on idempotency keys, `budget-*` and `regression-*` checks, an `unpriced-usage` warning, and a TOML policy. Cost is a `cost_usd` field. This is very close to Ballast's duplicate-operation and cost checks.
- **agentprdiff** ([PyPI](https://pypi.org/project/agentprdiff/)). Snapshot baselines committed to git, with deltas for cost, latency and tool sequence. Graders include `cost_lt_usd`. An optional `semantic()` grader uses an LLM judge and quietly falls back to keyword matching unless `--strict-judge` is set. `check` exits 1 on regression. Version 0.5.0 was released in August 2026.
- **TraceDiff OSS** ([GitHub](https://github.com/233333hi/tracediff-oss)). An offline baseline-vs-candidate diff over JSONL or OTel GenAI spans, with an LCS tool-sequence diff, a tool allow-list and token and latency caps. Created December 2026.
- **agent-ci-regression-gate** ([GitHub](https://github.com/bkrajeshbk1996/agent-ci-regression-gate)). Checks cost, retries and p99 latency against a JSON baseline. Exit codes are 0, 1 and 2. Accepts OTel JSON exports.
- **AgentDiff** ([GitHub](https://github.com/kerrshift/agentdiff)). Compares trajectories, detects identical repeated calls and cost spikes, and offers `--fail-on-regression`.

**Assessment.** "Diff two agent traces and fail CI on cost or tool changes" is **not a new idea**. Several people arrived at it independently in 2026. None of these projects is established yet. From their READMEs, we did not find decimal cost with provenance, data-destination or region analysis, permission-reach diffs, evidence-quality labels, or an explicit `unknown` outcome.

## 4. What is well served

- **Trace capture and storage.** Langfuse, Phoenix, LangSmith, Braintrust, Datadog and OpenLLMetry all capture agent spans well, mostly through OTel. Ballast should not build collectors, a UI or storage.
- **Answer-quality evaluation.** DeepEval, Promptfoo, LangSmith, Braintrust and Inspect offer rich metric libraries, LLM judges, datasets and experiment comparison.
- **Score-regression gating in CI.** Braintrust's `fail_on_regression`, Promptfoo's pass-rate gates and DeepEval's pytest runs cover "did quality drop?".
- **Single-run tool assertions.** Promptfoo's `trajectory:*`, DeepEval's Tool Correctness, mcp-eval's `Expect.tools.*` and AgentReplay's deterministic assertions cover "did this run call the right tools?".
- **Production cost dashboards.** LangSmith, Langfuse, Phoenix, Braintrust and Datadog all price tokens and roll costs up.
- **Runtime enforcement and adversarial testing.** Invariant, the Microsoft AGT, Lakera/Check Point and Promptfoo red teaming cover this.
- **Governance workflow and compliance mapping.** Credo AI and the AGT Agent Compliance component cover this.

## 5. What remains underserved

The following gaps reflect the documentation we read, not exhaustive testing. "We did not find" means exactly that.

1. **Operational and consequence regression between agent versions.** The established platforms compare versions by *eval score*. The small CLIs in §3.13 compare cost, tool sequence and latency. We did not find a tool that groups differences by *consequence class* (spend, mutation, data movement, privilege) and attaches evidence to each finding.
2. **Decimal cost accounting with provenance.** The platforms we read compute cost from a price table: LangSmith's pricing map, Langfuse's model definitions, Phoenix's LiteLLM list, Inspect's `--model-cost-config`. None of the pages we read states the numeric precision. Several apply prices *at ingestion* and do not recalculate when prices change (LangSmith, Phoenix). We did not find documentation that records, *per finding*, which price-table version and which token source (reported or estimated) produced a figure. The small CLIs use float USD fields.
3. **Changes in data destination or region.** Neither the OTel GenAI conventions nor any product we reviewed flags "the candidate now sends data to a new host or region". `server.address` exists, but nothing turns it into a policy concept. Invariant's data-flow rules come closest, but they work at runtime on tool-to-tool flows rather than as a diff between versions.
4. **Infrastructure-mutation diffs.** Some tools offer assertions that a given tool was or was not called, and taskgate detects duplicate mutations. We did not find classification of tool calls as infrastructure mutations (create, delete, scale, permission change) compared between versions.
5. **Evidence-quality labelling.** We did not find tools that label each finding by how well it is evidenced (for example observed, inferred or missing) and that return `unknown` when the evidence is insufficient. Most tools return pass or fail, or a score.
6. **A deterministic, non-LLM gate as a design guarantee.** Deterministic assertions exist in Promptfoo, AgentReplay, the AGT and the small CLIs. However, several major frameworks mix in LLM judges by default, and agentprdiff quietly falls back from an LLM judge to keyword matching. A gate that *guarantees* no model in the decision path, and says so in its output, is uncommon in what we read.

## 6. Where Ballast differentiates, and where it should not compete

### Differentiate on

- **Two-trace operational diff by consequence class.** Cost, new tools, duplicates and retries, infrastructure mutations, new destinations and regions, permission reach, latency and tokens.
- **Decimal cost with provenance.** Every figure should carry its price source, price-table version, token source and rounding rule.
- **Four-valued outcome.** `pass`, `warn`, `fail` and `unknown`, where `unknown` is a first-class result when evidence is missing, not a silent pass.
- **Evidence on every finding.** Span or event references and an evidence-quality label.
- **Local, offline, single binary.** A Rust CLI with no network access, suitable for air-gapped CI.
- **Deterministic YAML policy.** Reviewable in code review and reproducible byte for byte.

### Should not compete on

- **Answer-quality evaluation, LLM judges or datasets.** Leave these to DeepEval, Promptfoo, Braintrust, LangSmith and Inspect.
- **Trace collection, storage or dashboards.** Leave these to Langfuse, Phoenix, Datadog and LangSmith.
- **Runtime interception or blocking.** Leave this to Invariant, the Microsoft AGT and Lakera/Check Point.
- **Red teaming and adversarial generation.** Leave this to Promptfoo.
- **Governance registries and compliance mapping.** Leave these to Credo AI.
- **MCP server conformance testing.** Leave this to MCP Inspector and mcp-eval.

### Interoperate

- **OTel import.** Ingest OTLP JSON or file exports using the `gen_ai.*` attributes in §3.9. Support both pre-split (≤ v1.41) and v0.1.0 names, record the detected convention version, and treat `server.address` as a destination signal.
- **Consume platform exports.** Read trace exports from Langfuse, Phoenix (OpenInference `llm.token_count.*`), LangSmith and Braintrust through adapters. Read Promptfoo's SQLite traces, Inspect eval logs and AgentReplay `agentreplay.trace.v1` files, subject to verifying their schemas.
- **Emit for others.** Produce machine-readable findings (JSON, and SARIF if useful) that Braintrust or Promptfoo CI steps, PR comments or runtime policy engines can consume. Possibly emit Rego or Cedar fragments for the AGT, which would need investigation.
- **Sit beside eval tools.** A typical pipeline could run Promptfoo or DeepEval for "is it still correct?" and Ballast for "is it still operationally acceptable?".

## 7. Honest caveats

- We have not shown that Ballast's approach is original. Several 2026 projects (§3.13, §3.7) implement baseline-vs-candidate agent trace diffs with CI gates. Ballast's case rests on the *combination* described in §6 and on its execution, not on the idea itself.
- Every "we did not find" in this document means "not in the pages we read on 18 December 2026". Products may have features that are undocumented, newer than our reading, or behind a login.
- We did not install or run any of these tools. All findings come from documentation.
- **Unverified items:**
  - The Letta origin and Terminal-Bench basis of Recovery-Bench (blog returned 403).
  - Whether Check Point's acquisition of Lakera closed.
  - Helicone's December 2026 sale to Experiential Labs.
  - Braintrust's self-hosting options.
  - The licence of halleylabs/agentreplay.
  - Whether the Microsoft AGT can be used as a CI gate.
  - The trace or log schemas of Inspect and Promptfoo for import.
- **Pages that failed:**
  - `docs.langchain.com/langsmith/calculate-token-based-costs` (404)
  - `inspect.aisi.org.uk/errors-and-limits.html` (redirect stub)
  - `letta.com/blog/recovery-bench` (403)
  - `helicone.ai/blog/joining-mintlify` (404)
  - The opentelemetry.io GenAI pages, which are now "moved" stubs.
- **OTel stability.** The OTel GenAI conventions are in Development, and v0.1.0 already renamed attributes (cache write, provider values, workflow → agent). Any attribute names Ballast hard-codes will drift.
- **Secondary sources.** Product capability claims, such as Microsoft's latency figures and Promptfoo's "100% locally", are the vendors' own.

## 8. Sources

**OpenTelemetry**
- https://opentelemetry.io/docs/specs/semconv/gen-ai/
- https://opentelemetry.io/docs/specs/semconv/gen-ai/gen-ai-spans/
- https://opentelemetry.io/docs/specs/semconv/gen-ai/gen-ai-agent-spans/
- https://opentelemetry.io/docs/specs/semconv/registry/attributes/gen-ai/
- https://github.com/open-telemetry/semantic-conventions-genai
- https://github.com/open-telemetry/semantic-conventions-genai/releases
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/README.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/client-inference.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.client.inference.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.execute_tool.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.client.invoke_agent.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/docs/gen-ai/registry/spans/gen_ai.invoke_agent.internal.md
- https://github.com/open-telemetry/semantic-conventions-genai/blob/main/model/gen-ai/registry.yaml

**Evaluation and testing**
- https://github.com/promptfoo/promptfoo
- https://openai.com/index/openai-to-acquire-promptfoo/
- https://www.promptfoo.dev/docs/configuration/expected-outputs/
- https://www.promptfoo.dev/docs/integrations/ci-cd/
- https://www.promptfoo.dev/docs/tracing/
- https://www.promptfoo.dev/docs/red-team/
- https://github.com/confident-ai/deepeval
- https://deepeval.com/docs/metrics-tool-correctness
- https://docs.langchain.com/langsmith/evaluation-concepts
- https://docs.langchain.com/langsmith/cost-tracking
- https://docs.langchain.com/langsmith/self-hosted
- https://docs.braintrust.dev/
- https://docs.braintrust.dev/evaluate/run-in-ci
- https://github.com/Arize-ai/phoenix
- https://arize.com/docs/phoenix/tracing/how-to-tracing/cost-tracking
- https://inspect.aisi.org.uk/
- https://inspect.aisi.org.uk/setting-limits.html
- https://inspect.aisi.org.uk/caching.html
- https://github.com/UKGovernmentBEIS/inspect_ai

**Replay, benchmarks and diff gates**
- https://github.com/anzal1/agentreplay (redirects to halleylabs/agentreplay)
- https://www.producthunt.com/products/agentreplay
- https://pypi.org/project/agentrr/0.1.0a1/
- https://neurips.cc/virtual/2025/122490
- https://www.letta.com/blog/recovery-bench (403, not read)
- https://github.com/randhirk/taskgate
- https://pypi.org/project/agentprdiff/
- https://github.com/233333hi/tracediff-oss
- https://github.com/bkrajeshbk1996/agent-ci-regression-gate
- https://github.com/kerrshift/agentdiff

**MCP**
- https://github.com/modelcontextprotocol/inspector
- https://pypi.org/project/mcpevals/
- https://github.com/lastmile-ai/mcp-eval
- https://github.com/mclenhard/mcp-evals

**Governance and guardrails**
- https://github.com/invariantlabs-ai/invariant
- https://snyk.io/news/snyk-acquires-invariant-labs-to-accelerate-agentic-ai-security-innovation
- https://www.checkpoint.com/press-releases/check-point-acquires-lakera-to-deliver-end-to-end-ai-security-for-enterprises/
- https://www.credo.ai/
- https://opensource.microsoft.com/blog/2026/04/02/introducing-the-agent-governance-toolkit/
- https://github.com/microsoft/agent-governance-toolkit

**Observability**
- https://github.com/langfuse/langfuse
- https://langfuse.com/blog/announcing-acquisition
- https://langfuse.com/docs/observability/features/token-and-cost-tracking
- https://docs.helicone.ai/
- https://www.mintlify.com/blog/mintlify-acquires-helicone
- https://dealroom.co/news/179168-experiential-labs-acquires-llm-observability-startup-helicone (search result only, not fetched)
- https://github.com/traceloop/openllmetry
- https://docs.datadoghq.com/llm_observability/
- https://www.datadoghq.com/blog/llm-otel-semantic-convention/
