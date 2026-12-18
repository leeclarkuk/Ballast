//! Deterministic scenario simulator and trace replay engine for Ballast.
//!
//! * [`Scenario`] describes what an agent does, step by step, with the faults
//!   to inject.
//! * [`simulate`] turns a scenario into an execution trace without calling any
//!   model or tool.
//! * [`replay`] re-executes a recorded trace against its recorded responses,
//!   optionally injecting faults, and reports where the replay diverged.
//!
//! Neither engine reads the clock, uses the network or touches the file
//! system; both are pure functions of their inputs.

mod replay;
mod rng;
mod scenario;
mod simulate;

pub use replay::{Divergence, ReplayOptions, ReplayOutcome, replay};
pub use rng::SplitMix64;
pub use scenario::{
    AgentSpec, EffectSpec, Execution, Fault, FaultKind, FinalStep, Guard, ModelSpec, ModelStep,
    OnFailure, ResponseSpec, RetryOn, RetryPolicy, SCENARIO_KIND, Scenario, ScenarioMetadata, Step,
    StepKind, Timeouts, ToolSpec,
};
pub use simulate::simulate;

/// The JSON Schema of the scenario document, for editors and validation.
pub fn scenario_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Scenario)).unwrap_or_default()
}
