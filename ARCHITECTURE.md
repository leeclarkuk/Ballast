# Architecture

Ballast is a Rust workspace of eight crates, built into one binary, `ballast`. It reads files, computes, and writes files and an exit status. It has no server, no database, no async runtime and no network code.

```text
ballast-cli  ──►  ballast-core
     │              ▲  ▲  ▲  ▲  ▲
     │              │  │  │  │  └── ballast-integrations
     │              │  │  │  └───── ballast-report
     │              │  │  └──────── ballast-policy
     │              │  └─────────── ballast-replay
     │              └────────────── ballast-cost ◄── ballast-diff
     └─► every crate above (the CLI depends on all of them)
```

The data flows in one direction: capture a trace, optionally replay it, compare two traces, evaluate the comparison against a policy, explain the findings, and enforce the decision as an exit status. Every step after capture is a pure function of its inputs, so the same inputs always give the same result.

The full description, including the crate map, key types, determinism and error handling, is in [docs/architecture.md](docs/architecture.md). The reasons for the main choices are recorded in [docs/design-decisions/](docs/design-decisions/).
