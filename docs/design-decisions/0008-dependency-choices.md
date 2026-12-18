# ADR 0008: Dependency choices

Status: Accepted
Date: 2026-12-18

## Context

Every dependency is code that runs in a gate other people trust, and it is a supply-chain risk, a compile-time cost and a future maintenance task. Ballast reads untrusted files, so parsers and their configuration matter most. It also aims to be a small, fast, offline binary. The workspace manifest declares every dependency once.

## Decision

Runtime dependencies, with the reason for each:

| Crate | Use | Notes |
|---|---|---|
| `clap` 4 | Command-line parsing | Derive API. Default features are off. We enable only what we use: `std`, `derive`, `help`, `usage`, `error-context`, `suggestions`, `env` and `wrap_help` |
| `serde`, `serde_json` | Data model and JSON | `serde_json` with `preserve_order`, so documents keep a stable field order |
| `serde_yaml_ng` 0.10 | YAML for scenarios, policies and catalogues | A maintained fork. We do not use `serde_yaml`, whose author deprecated and archived it |
| `schemars` 1 | JSON Schemas generated from the Rust types | The schemas in `schemas/` are generated, never hand-written, so they cannot disagree with the code. The `rust_decimal1` feature describes decimals |
| `rust_decimal` | Exact decimal arithmetic | `std` and `serde-str` only. See [ADR 0002](0002-decimal-money-no-floating-point.md) |
| `thiserror` 2 | The error type | Derives `Display` and `Error` for `ballast_core::Error`. No more than that |
| `regex` | Redaction patterns | Used only in `ballast-core`. Default features off: `std`, `unicode-perl` and `unicode-case`. Rust's regex engine does not backtrack catastrophically, which matters when user-supplied patterns run over untrusted text |
| `sha2` | Content digests | The digest is the SHA-256 of canonical JSON. The hex encoding is a few lines of our own code |

Development dependencies: `insta` (snapshot tests, with JSON), `proptest` (property tests), `assert_cmd` and `predicates` (testing the binary), `tempfile`, and `criterion` (benchmarks).

We chose not to depend on the following:

- **`tokio` or any async runtime.** Ballast does no network or concurrent I/O. See [architecture.md](../architecture.md).
- **`tracing` or `log`.** A command-line tool that prints its own, deliberate messages needs no logging framework, and the libraries have nothing to log. Verbosity is `--verbose` and `--quiet`, and warnings are returned as data (caveats, notes), not written to a global sink.
- **`anyhow`.** Every error carries a category, a hint and an exit status, which a typed error does and an opaque one does not. `thiserror` gives us that without losing the structure.
- **`chrono` or `time`.** Ballast does not read the clock for a result, and traces carry no timestamps by default. A date library would have nothing to do, and would invite us to put a timestamp into output that must be reproducible.
- **`rand`.** The simulator needs reproducibility across versions and platforms, not statistical quality or secrecy. SplitMix64 is a few lines of integer arithmetic. A change to an external crate's algorithm could silently change every simulated trace, and with it every digest.
- **`hex`, `itertools` and similar small helpers.** Not needed.

Anything added later needs a reason in a pull request, a check of its licence, maintenance and transitive dependencies, and the audit in CI (`cargo audit`) must pass.

## Consequences

- The dependency tree stays small and easy to review.
- The supply-chain surface is limited to a handful of well-known crates.
- We own a small amount of code (the generator, the hex encoding, the glob matcher) that others would import. It is covered by tests, and cheaper to keep than to track upstream.
- `serde_yaml_ng` is a fork. If it stalls, we may need to move again. YAML parsing is confined to `ballast-core::io`, so a change would be local.
- `schemars` and `rust_decimal` are on major versions that may change. The generated schemas are checked into the repository, so any change in them is visible in review.
- If Ballast later needs network access, for a real MCP client, we will need an HTTP stack and probably an async runtime. That would be a new decision, confined to the feature that needs it.
