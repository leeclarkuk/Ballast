# Contributing to Ballast

Thank you for considering a contribution. Ballast is small, and the process is meant to stay light.

## Process

1. For a bug, open an issue with the command you ran, what you expected and what happened. Attach the smallest trace, scenario or policy that shows it, with any sensitive values removed.
2. For a new feature or a change in behaviour, open an issue first, so we can agree it fits. Ballast has firm principles (below), and it is kinder to find out early.
3. Make your change on a branch and open a pull request. Keep it focused: one change, with tests and with documentation if behaviour changes.
4. CI must pass. A maintainer will review it.

There is no contributor licence agreement and no sign-off requirement. By submitting a contribution you agree that it is licensed under the Apache License, Version 2.0, as set out in section 5 of the [licence](LICENSE).

Please follow the [Code of Conduct](CODE_OF_CONDUCT.md). To report a security problem, follow [SECURITY.md](SECURITY.md) and do not open a public issue.

## Principles that shape every change

- **No live execution.** Ballast does not run agents, call models or tools, or use the network. A change that needs to is a design discussion first. See [ADR 0005](docs/design-decisions/0005-simulation-and-replay-instead-of-live-execution.md).
- **A language model never decides pass or fail.** See [ADR 0004](docs/design-decisions/0004-deterministic-policy-engine.md).
- **Money is decimal.** No floating point for amounts, prices or percentages. A missing price is unpriced, never zero.
- **Never present inferred behaviour as observed.** Every fact carries a basis. If you add a source of facts, decide its basis and record its limitations. See [ADR 0003](docs/design-decisions/0003-evidence-basis-model.md).
- **Unknown is a result.** Missing evidence must lead to `unknown`, not to a quiet pass.
- **Determinism.** The same inputs give the same bytes. No clock, no randomness that is not seeded, no `HashMap` iteration in output.

## Building and testing

You need Rust 1.88 or newer (the minimum supported version, checked in CI), with `rustfmt` and `clippy`.

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
```

The `Makefile` wraps these: `make build`, `make test`, `make lint` (format check and clippy, as CI runs them), `make demo`, `make schema`, `make bench`, `make audit` and `make release`. Run `make help` for the list.

Try the tool:

```sh
cargo run -p ballast-cli -- demo
```

### Lints and conventions

The workspace sets lints for every crate:

- `unsafe` code is forbidden.
- `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` and `dbg!` are denied. They are allowed in tests (`clippy.toml`). Use `?` and return a typed `ballast_core::Error`, with a hint where you can say how to fix the problem. If you must pick a fallback value, pick an empty one, not a plausible wrong one.
- `missing_debug_implementations` is a warning.

Other conventions:

- Match the surrounding style, and run `cargo fmt`.
- Use ordered collections (`BTreeMap`, `BTreeSet`) where the order can reach output.
- Documents reject unknown fields (`deny_unknown_fields`) and use camelCase.
- New dependencies need a reason. See [ADR 0008](docs/design-decisions/0008-dependency-choices.md).
- Write prose, comments and messages in British English: organise, behaviour, licence (noun), catalogue, colour. Keep an engineering tone, without hype or emoji. Rust and command-line identifiers follow ecosystem spellings (`--color`, for example).

## Snapshot tests

Report output is held in snapshot tests using [`insta`](https://insta.rs). The snapshots are in `crates/*/tests/snapshots/`. If you change a renderer deliberately, the snapshot tests will fail and show a diff.

1. Look at the diff. A snapshot change is a change to what users see, so check that every line is intended.
2. Accept it, either way:

   ```sh
   INSTA_UPDATE=always cargo test -p ballast-report     # rewrite the snapshots
   cargo insta review                                    # or review each one (needs cargo-insta)
   ```

   `cargo insta` is a separate tool, installed with `cargo install cargo-insta`.
3. Commit the changed `.snap` files with your change. Do not commit `.snap.new` files.

CI never writes snapshots. A failing snapshot there means one was not committed.

## Regenerating the schemas

The JSON Schemas in `schemas/` are generated from the Rust types and are never edited by hand. After you change a document type (the trace, scenario, policy, pricing catalogue, comparison or check result), regenerate them and commit the result:

```sh
make schema
# or
cargo run -p ballast-cli -- schema --dir schemas
```

CI regenerates the schemas and fails if they differ from the committed ones.

## Adding a policy rule

A rule is a public interface: its identifier appears in reports, SARIF and documentation. Follow this checklist.

1. **Decide the question.** What does the rule compare, and what does it need from the comparison? If the comparison does not carry it yet, add the metric or change first (see step 4).
2. **Add the policy field** to the right section in `crates/ballast-policy/src/model.rs`. Make it an `Option`, use camelCase, document it, and validate its range in `Policy::validate` if it has one. Use `Threshold` for percentage limits, `Num` for decimals and `bool` for `allow…` switches.
3. **Describe the rule.** Add an entry to `RULES` in `crates/ballast-policy/src/rules.rs` with the next free identifier in its family (`BAL-XXX-NNN`), the field path, a title, a category, the severity when it fails, a description and a remediation. Identifiers are never reused.
4. **Supply the data.** If the rule needs a new measurement, add it to `Metrics` or `Change` in `crates/ballast-core/src/compare.rs` and compute it in `crates/ballast-diff`. Decide its basis.
5. **Implement the rule** in `evaluate`, using the helpers (`increase_rule`, `added_rule`, `bool_count_rule`) where they fit. Attach evidence references with the right basis. Handle the cases where the data is missing: they should give `unknown`, not `pass`.
6. **Test it.** Cover pass, fail, warn (if it has levels), unknown and the boundary (a value equal to the limit passes). Check the explanation reads well.
7. **Document it.** Update the table and details in [docs/policies.md](docs/policies.md), the rule count where it is stated (the README, `docs/policies.md` and `docs/architecture.md`), and [CHANGELOG.md](CHANGELOG.md). Add it to an example policy if it belongs there.
8. **Regenerate the schemas**, and update snapshots if reports change.
9. Run `ballast explain` and check your rule is listed and reads clearly.

## Adding an integration

Read [ADR 0007](docs/design-decisions/0007-integrations-consume-documented-json.md) first. An adapter reads documented output, preserves the upstream tool's limitations in its provenance, never guesses a missing fact, and has a test with a small fixture in `fixtures/integrations/`. If the other tool publishes no interface, there is no adapter.

## Documentation

Documentation is part of the change. Check every command you write by running it. Do not invent numbers, features or claims of originality. State limitations as carefully as capabilities. The competitive landscape is in [docs/landscape.md](docs/landscape.md).
