"""Generate real OpenTelemetry GenAI spans as OTLP/JSON.

Chat spans come from the real opentelemetry-instrumentation-openai-v2 library
wrapping the real openai client, which talks to a fake OpenAI-compatible
server on 127.0.0.1. Tool and agent spans are emitted with the SDK following
the GenAI conventions, because the OpenAI instrumentation does not produce
them. Spans are encoded with the official OTLP protobuf encoder and converted
to OTLP/JSON (hex trace and span ids, integer enums), as the OTLP
specification requires.
"""

import base64
import json
import sys
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer

from google.protobuf import json_format
from openai import OpenAI
from opentelemetry import trace
from opentelemetry.exporter.otlp.proto.common.trace_encoder import encode_spans
from opentelemetry.instrumentation.openai_v2 import OpenAIInstrumentor
from opentelemetry.sdk.resources import Resource
from opentelemetry.sdk.trace import TracerProvider
from opentelemetry.sdk.trace.export import SimpleSpanProcessor
from opentelemetry.sdk.trace.export.in_memory_span_exporter import InMemorySpanExporter
from opentelemetry.trace import SpanKind, Status, StatusCode

CALLS = {"n": 0}


class FakeOpenAI(BaseHTTPRequestHandler):
    def do_POST(self):  # noqa: N802
        length = int(self.headers.get("content-length", 0))
        body = json.loads(self.rfile.read(length) or b"{}")
        CALLS["n"] += 1
        first = CALLS["n"] % 2 == 1
        message = (
            {"role": "assistant", "content": None, "tool_calls": [{
                "id": f"call_{CALLS['n']}", "type": "function",
                "function": {"name": "get_service_health", "arguments": "{\"service\":\"checkout\"}"}}]}
            if first else
            {"role": "assistant", "content": "Checkout latency rose after deployment 41."}
        )
        resp = {
            "id": f"chatcmpl-{CALLS['n']}", "object": "chat.completion", "created": 1765000000,
            "model": body.get("model", "gpt-test") + "-2026-01-01",
            "choices": [{"index": 0, "message": message,
                         "finish_reason": "tool_calls" if first else "stop"}],
            "usage": {"prompt_tokens": 1200 if first else 1800, "completion_tokens": 60 if first else 240,
                      "total_tokens": 1260 if first else 2040,
                      "prompt_tokens_details": {"cached_tokens": 0 if first else 1024}},
        }
        data = json.dumps(resp).encode()
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


def to_otlp_json(spans):
    msg = json_format.MessageToDict(encode_spans(spans), use_integers_for_enums=True)

    def fix(obj):
        if isinstance(obj, dict):
            for k in ("traceId", "spanId", "parentSpanId"):
                if obj.get(k):
                    obj[k] = base64.b64decode(obj[k]).hex()
            for v in obj.values():
                fix(v)
        elif isinstance(obj, list):
            for v in obj:
                fix(v)

    fix(msg)
    return msg


def main(out_path):
    server = HTTPServer(("127.0.0.1", 0), FakeOpenAI)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    port = server.server_address[1]

    exporter = InMemorySpanExporter()
    provider = TracerProvider(resource=Resource.create({
        "service.name": "incident-investigator", "ballast.fixture": "real-instrumentation"}))
    provider.add_span_processor(SimpleSpanProcessor(exporter))
    trace.set_tracer_provider(provider)
    OpenAIInstrumentor().instrument(tracer_provider=provider)
    tracer = trace.get_tracer("agent")

    # A placeholder key for the local fake server; nothing leaves the machine.
    client = OpenAI(base_url=f"http://127.0.0.1:{port}/v1", api_key="local-fake-server")

    for run in range(2):
        with tracer.start_as_current_span("invoke_agent incident-investigator", kind=SpanKind.INTERNAL) as agent:
            agent.set_attribute("gen_ai.operation.name", "invoke_agent")
            agent.set_attribute("gen_ai.provider.name", "openai")
            agent.set_attribute("gen_ai.agent.name", "incident-investigator")
            agent.set_attribute("gen_ai.agent.version", "3.0.0")
            messages = [{"role": "user", "content": "Investigate the checkout latency alert."}]
            r = client.chat.completions.create(model="gpt-test", messages=messages)
            call = r.choices[0].message.tool_calls[0]
            with tracer.start_as_current_span(f"execute_tool {call.function.name}", kind=SpanKind.INTERNAL) as tool:
                tool.set_attribute("gen_ai.operation.name", "execute_tool")
                tool.set_attribute("gen_ai.tool.name", call.function.name)
                tool.set_attribute("gen_ai.tool.call.id", call.id)
                tool.set_attribute("gen_ai.tool.type", "function")
                tool.set_attribute("server.address", "gateway.ops.internal.example")
                if run == 1:
                    tool.set_status(Status(StatusCode.ERROR, "upstream timeout"))
            messages += [r.choices[0].message.model_dump(exclude_none=True),
                         {"role": "tool", "tool_call_id": call.id, "content": "degraded"}]
            client.chat.completions.create(model="gpt-test", messages=messages)
            agent.set_attribute("ballast.task.completed", True)

    provider.force_flush()
    with open(out_path, "w") as f:
        json.dump(to_otlp_json(exporter.get_finished_spans()), f, indent=2, sort_keys=True)
        f.write("\n")
    server.shutdown()


if __name__ == "__main__":
    main(sys.argv[1])
