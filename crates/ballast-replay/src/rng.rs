//! A tiny deterministic pseudo-random number generator.
//!
//! The simulator needs reproducible randomness, not statistical quality or
//! secrecy, so it uses SplitMix64 rather than an external crate. The same
//! seed always yields the same sequence on every platform, because only
//! integer arithmetic is involved.

use ballast_core::Decimal;

/// The number of distinct values a draw from `[0, 1)` can take: 2^53.
const UNIT_SCALE: u64 = 1 << 53;

/// SplitMix64: a 64-bit generator with a single word of state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Creates a generator from a seed.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A decimal in `[0, 1)`, built from 53 random bits with integer
    /// arithmetic only, so the result never depends on floating point.
    pub fn next_unit(&mut self) -> Decimal {
        let bits = self.next_u64() >> 11;
        Decimal::from(bits) / Decimal::from(UNIT_SCALE)
    }

    /// `base` varied by up to plus or minus `percent` per cent, inclusive.
    /// The result is never negative and never overflows. A `percent` above
    /// 100 is treated as 100. No random bits are consumed when there is
    /// nothing to vary.
    pub fn jitter(&mut self, base: u64, percent: u32) -> u64 {
        let percent = u128::from(percent.min(100));
        let spread = u128::from(base) * percent / 100;
        if spread == 0 {
            return base;
        }
        let offset = u128::from(self.next_u64()) % (2 * spread + 1);
        let value = u128::from(base) - spread + offset;
        u64::try_from(value).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn known_first_values_for_seed_zero() {
        // Reference values for SplitMix64 seeded with 0.
        let mut rng = SplitMix64::new(0);
        assert_eq!(rng.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(rng.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn unit_draws_are_below_one() {
        let mut rng = SplitMix64::new(7);
        for _ in 0..1000 {
            let d = rng.next_unit();
            assert!(d >= Decimal::ZERO && d < Decimal::ONE);
        }
    }

    #[test]
    fn zero_jitter_consumes_nothing() {
        let mut a = SplitMix64::new(3);
        let b = a.clone();
        assert_eq!(a.jitter(500, 0), 500);
        assert_eq!(a.jitter(0, 50), 0);
        assert_eq!(a, b);
    }

    proptest! {
        #[test]
        fn same_seed_same_sequence(seed in any::<u64>()) {
            let mut a = SplitMix64::new(seed);
            let mut b = SplitMix64::new(seed);
            for _ in 0..32 {
                prop_assert_eq!(a.next_u64(), b.next_u64());
            }
            prop_assert_eq!(a.next_unit(), b.next_unit());
        }

        #[test]
        fn jitter_stays_within_bounds(seed in any::<u64>(), base in 0u64..10_000_000, pct in 0u32..=150) {
            let mut rng = SplitMix64::new(seed);
            let v = rng.jitter(base, pct) as u128;
            let spread = u128::from(base) * u128::from(pct.min(100)) / 100;
            prop_assert!(v >= u128::from(base) - spread);
            prop_assert!(v <= u128::from(base) + spread);
        }
    }
}
