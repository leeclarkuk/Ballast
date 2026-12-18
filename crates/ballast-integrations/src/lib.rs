//! Adapters for Plimsoll, Bonded, Lift and OpenTelemetry GenAI spans.
//!
//! Each adapter reads another tool's JSON output and turns it into evidence
//! on a Ballast [`Trace`](ballast_core::trace::Trace), with its
//! [`Basis`](ballast_core::evidence::Basis) and
//! [`Provenance`](ballast_core::evidence::Provenance). Upstream formats are
//! read tolerantly: unknown fields are ignored, but required fields are
//! checked.
//!
//! | Module | Reads | Produces | Basis |
//! |--------|-------|----------|-------|
//! | [`plimsoll`] | `plimsoll check -o json` | potential permissions beyond an agent's intent | potential |
//! | [`bonded`] | `bonded check -o json` | potential data flows out of a boundary | potential |
//! | [`lift`] | `lift scan -o json` | potential Kubernetes RBAC permissions of a subject | potential |
//! | [`otel`] | OTLP/JSON GenAI spans | a whole trace of observed model and tool calls | observed |
//! | [`gantry`] | nothing | nothing: no upstream interface exists | n/a |
//!
//! What is **not** supported:
//!
//! * Plimsoll shows only reach beyond intent, not total reach.
//! * Plimsoll, Bonded and Lift results are upper bounds, not actions.
//! * Retries, tool privilege, tool resources, destination regions and task
//!   completion cannot be read from standard GenAI spans; they come from the
//!   optional `ballast.*` attributes, or stay unknown and are listed in
//!   `completeness.missing`.
//! * OTLP/protobuf is not read; export OTLP/JSON.
//! * Gantry has no tracing interface yet.

mod common;

pub mod bonded;
pub mod lift;
pub mod otel;
pub mod plimsoll;

/// Gantry ("LLM applications in Rust, built from parts you can swap").
///
/// There is no adapter. Gantry's repository contains only a README and
/// publishes no tracing or execution-record interface to read, so any
/// adapter would have to guess at its format. This module is a placeholder:
/// it has no functions, and an adapter will be added when Gantry documents
/// an interface. Until then, instrument a Gantry application with
/// OpenTelemetry GenAI spans and use [`otel`].
pub mod gantry {}
