# Thin wrappers over cargo. Run `make help` for the list.
CARGO ?= cargo
BALLAST ?= $(CARGO) run --locked -q -p ballast-cli --

.PHONY: help build test lint fmt-check clippy demo schema bench audit release

help:
	@echo "build    build the workspace (debug)"
	@echo "test     run every test"
	@echo "lint     fmt-check and clippy, as CI runs them"
	@echo "demo     run the offline demonstration"
	@echo "schema   regenerate schemas/ from the Rust types"
	@echo "bench    run the benchmarks"
	@echo "audit    audit dependencies against RustSec (needs cargo-audit)"
	@echo "release  build the optimised binary at target/release/ballast"

build:
	$(CARGO) build --workspace --locked

test:
	$(CARGO) test --workspace --locked

lint: fmt-check clippy

fmt-check:
	$(CARGO) fmt --all --check

clippy:
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings

demo:
	$(BALLAST) demo

schema:
	$(BALLAST) schema --dir schemas

bench:
	$(CARGO) bench --workspace

audit:
	$(CARGO) audit

release:
	$(CARGO) build --release --locked -p ballast-cli
	@echo "built target/release/ballast"
