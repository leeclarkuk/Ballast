# ADR 0007: Integrations consume documented JSON outputs only

Status: Accepted
Date: 2026-12-18

## Context

Ballast complements Plimsoll (what an agent can reach beyond its declared intent), Bonded (where data can go) and Lift (effective Kubernetes RBAC permissions), and it needs real executions from systems instrumented with OpenTelemetry. The first three are separate projects, written in Go, with their own release cycles. Gantry, a Rust library for LLM applications, has so far published only a one-line README.

An adapter can be built in several ways: link the other project's code, run its binary and parse its output, call a service, or read a file of its documented output. Linking couples Ballast's build to another project's internals. Running a binary requires it to be installed and makes Ballast execute programs. A service call needs a network, which Ballast does not use.

## Decision

An adapter reads a file of the other tool's documented JSON output (`plimsoll check -o json`, `bonded check -o json`, `lift scan -o json`, OTLP/JSON). Ballast does not link to those projects, run them or call them. Specifically:

- Upstream formats are read tolerantly: unknown fields are ignored so a new field upstream does not break Ballast. Required fields are checked, and a missing one is an error with a hint.
- An unrecognised `kind` or severity is an error that says to update Ballast, rather than being skipped, because skipping would silently drop evidence.
- Everything an adapter produces carries a basis (`potential` for the three analyses, `observed` for OpenTelemetry) and a provenance entry. The provenance records the **limitations the upstream tool documents**, so they travel with the evidence into every report.
- When an upstream tool says it could not follow a reference or place a destination, the adapter marks the trace incomplete instead of guessing.
- Where no interface exists, there is no adapter. The `gantry` module in `ballast-integrations` is an empty placeholder. An adapter will not be written against an interface that has not been published.

## Consequences

- Ballast builds and runs with none of the other tools installed, and has no runtime dependency on them.
- The adapters are as accurate as the documented output. A change in an upstream output format may require a Ballast release. The fixtures we test with are small and synthetic, and we have not verified every released upstream version.
- Ballast reports what the upstream analysis says, with its caveats. It does not improve on it. Plimsoll shows only reach beyond intent, Bonded and Lift give upper bounds, and Ballast cannot make those stronger.
- The user runs the other tools and passes their output in. That fits CI, where those tools often already run.
- OpenTelemetry's GenAI conventions are still in Development, so the importer will need to follow changes in them.
