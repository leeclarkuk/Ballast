//! Core types for Ballast.
//!
//! This crate owns the vocabulary every other Ballast crate shares:
//!
//! * [`trace`]: the canonical, versioned execution trace.
//! * [`evidence`]: how a fact is known (observed, simulated, estimated …).
//! * [`compare`]: the output of comparing two traces.
//! * [`finding`]: policy outcomes and the overall deployment decision.
//! * [`money`]: currency handling. All monetary values are [`rust_decimal::Decimal`].
//! * [`io`]: bounded, streaming input readers.
//! * [`redact`]: redaction of sensitive content before it is stored.
//!
//! Nothing in this crate performs network access, reads the clock or uses
//! randomness, so everything built on it can be deterministic.

pub mod compare;
pub mod error;
pub mod evidence;
pub mod finding;
pub mod hash;
pub mod io;
pub mod money;
pub mod redact;
pub mod trace;

pub use error::{Error, ExitStatus, Result};

/// The API version of every document Ballast reads or writes.
pub const API_VERSION: &str = "ballast.dev/v1alpha1";

/// The version of this build of Ballast.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A short identification of this producer, written into every document.
pub fn generator() -> String {
    format!("ballast {VERSION}")
}

/// Re-exported so downstream crates use exactly the same decimal type.
pub use rust_decimal::Decimal;
