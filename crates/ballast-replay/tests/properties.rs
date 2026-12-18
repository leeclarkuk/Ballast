#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use ballast_core::trace::Event;
use ballast_replay::{ReplayOptions, replay, simulate};
use common::{BASIC, scenario};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn random_scenarios_simulate_to_valid_traces(
        seed in any::<u64>(),
        runs in 1u32..6,
        jitter in 0u32..=100,
        attempts in 1u32..5,
        backoff in 0u64..500,
        rate in 0u32..=100,
        retry_succeeded in any::<bool>(),
    ) {
        let mut s = scenario(BASIC);
        // The example's fault targets run 4, which a short scenario lacks.
        s.faults.clear();
        s.execution.seed = seed;
        s.execution.runs = runs;
        s.execution.latency_jitter_percent = jitter;
        s.execution.retry.max_attempts = attempts;
        s.execution.retry.backoff_ms = backoff;
        s.execution.retry.retry_succeeded = retry_succeeded;
        for t in &mut s.tools {
            if t.name == "read_logs" {
                t.failure_rate = ballast_core::Decimal::from(rate) / ballast_core::Decimal::from(100);
            }
        }
        let trace = simulate(&s).unwrap();
        prop_assert!(trace.validate("trace").is_ok());
        prop_assert_eq!(trace.runs.len(), runs as usize);
        for run in &trace.runs {
            let seqs: Vec<u64> = run.events.iter().map(Event::seq).collect();
            prop_assert!(seqs.windows(2).all(|w| w[0] < w[1]));
            let mut clock = 0;
            for e in &run.events {
                prop_assert!(e.start_ms() >= clock);
                clock = e.start_ms() + e.duration_ms();
            }
            prop_assert_eq!(run.duration_ms, clock);
        }
        // Determinism, and replay without faults reproduces the recording.
        let again = simulate(&s).unwrap();
        prop_assert_eq!(&again, &trace);
        let out = replay(&trace, &ReplayOptions::default()).unwrap();
        prop_assert_eq!(&out.trace.runs, &trace.runs);
        prop_assert!(out.divergences.is_empty());
    }
}
