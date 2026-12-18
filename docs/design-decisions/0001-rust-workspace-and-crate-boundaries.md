# ADR 0001: Rust workspace and crate boundaries

Status: Accepted
Date: 2026-12-18

## Context

Ballast has several distinct jobs: define the shared data model, price a trace, simulate and replay executions, compare two traces, apply a policy, render reports, import other tools' output, and provide a command-line interface. These jobs have different dependencies and different risks. The policy engine decides whether a deployment is blocked, so it must be easy to test in isolation and must not pull in anything that could make its answer vary. The renderers handle untrusted text and are the most likely place for an escaping bug. The adapters depend on formats owned by other projects, which will change.

A single crate would compile quickly at first, but it would let any module reach any other, so the dependency direction would be enforced only by habit.

An earlier plan had a separate `ballast-trace` crate for the execution trace, in addition to the core types.

## Decision

We use a Cargo workspace of eight crates, with a one-way dependency structure:

- `ballast-core`: the trace, evidence, comparison and finding types, money, bounded I/O, redaction, digests, errors and exit statuses.
- `ballast-cost`: the pricing catalogue and cost engine (depends on core).
- `ballast-replay`: the scenario, simulator and replay engine (core).
- `ballast-diff`: metrics and comparison (core, cost).
- `ballast-policy`: the policy document, rules and decision (core).
- `ballast-report`: the renderers (core).
- `ballast-integrations`: the adapters (core).
- `ballast-cli`: the binary, which depends on all the others.

Only `ballast-cli` is a binary. No library crate depends on it, and no library crate other than `diff` depends on another library crate besides `core`.

We merged `ballast-trace` into `ballast-core`. The trace is the vocabulary every other crate shares: the comparison types are defined in terms of it, and findings in terms of the comparison. A separate crate that every other crate, including core, would have to depend on is core by another name, and splitting it only adds a crate boundary to cross.

Workspace-level lints apply to every crate: `unsafe_code` is forbidden, and `unwrap`, `expect`, `panic`, `todo`, `unimplemented` and `dbg!` are denied (allowed in tests through `clippy.toml`). Dependencies are declared once in the workspace manifest, so versions cannot drift between crates.

## Consequences

- The policy engine can be tested with hand-built comparisons, the renderers with hand-built results, and each adapter with a JSON string. None of them needs a trace from disk.
- The compiler enforces the architecture: a renderer cannot call the policy engine, because it does not depend on it.
- A change to `ballast-core` rebuilds everything. Core therefore changes carefully, and it is the largest crate.
- Eight crates are more files and manifests than one. We accept that cost for the isolation.
- None of the crates is published yet (`publish = false`). The boundaries are internal, so they can still move. If a crate is published later, its public surface becomes a commitment and will need review.
