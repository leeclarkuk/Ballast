# Real upstream output

These files are the unedited JSON output of the real tools, run on each
project's own demonstration manifests. The adapter tests read them, so a
change in an upstream format is caught here rather than in a pipeline.

| File | Produced by | Command | Upstream commit |
| --- | --- | --- | --- |
| `plimsoll-demo.json` | [Plimsoll](https://github.com/leeclarkuk/Plimsoll) | `plimsoll check -f examples/demo -o json` (exit 2: `triage` exceeds its intent, `triage-safe` is within it) | `16ed217b4666` (2026-12-11) |
| `bonded-demo.json` | [Bonded](https://github.com/leeclarkuk/Bonded) | `bonded check -f examples/demo -o json` (exit 2: `rag-leaky` leaves GB, `rag-london` stays inside) | `2cf5dbd1722b` (2026-12-11) |
| `lift-e2e.json` | [Lift](https://github.com/leeclarkuk/Lift) | `lift scan -f testdata/e2e/rbac.yaml -o json` (exit 0) | `8a607b279b44` (2026-12-11) |
| `otel-openai-v2.json` | `opentelemetry-instrumentation-openai-v2` 2.4b0 (with `opentelemetry-util-genai` 0.4b0, `opentelemetry-sdk` 1.46.2, `openai` 3.73.0) | `python generate-otel.py otel-openai-v2.json` | PyPI releases named here |

Each Go binary was built from that commit with `go build`.

`otel-openai-v2.json` holds two agent runs. Its chat spans come from the real
OpenAI instrumentation wrapping the real `openai` client, which called a fake
OpenAI-compatible server on 127.0.0.1, so no model or API key was involved.
The `invoke_agent` and `execute_tool` spans are emitted with the SDK by
[`generate-otel.py`](generate-otel.py), because the OpenAI instrumentation does
not produce them. The official OTLP protobuf encoder produced the spans, and
the script converts them to OTLP/JSON (hex identifiers, integer enums).

What the real instrumentation showed, and Ballast now relies on:

- It sets the deprecated `gen_ai.system`, not `gen_ai.provider.name`.
- It sets no `server.address` on chat spans, so the model destination is
  recorded as missing.
- It does not emit `gen_ai.usage.cache_read.input_tokens`, even when the
  provider reports cached tokens. All input tokens are then priced at the full
  rate: an over-estimate, never an under-estimate. To refresh a file,
build the tool at a newer commit, run the same command from its repository
root, and update the commit in this table. The synthetic fixtures one
directory up exercise edge cases that the demonstrations do not.
