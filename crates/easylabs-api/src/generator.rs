//! The random number generator every seeded value of EasyLabs comes from.

/// A small generator of random numbers (SplitMix64) with a state of one `u64`.
///
/// It is the same on every machine, and its whole state fits a checkpoint. Initial
/// parameter values, the random operations of [`Ops`](crate::Ops) and the probe points of
/// the acceptance check all draw from it, so that a run depends on its seed and on nothing
/// else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generator {
    state: u64,
}

impl Generator {
    /// A generator that starts from `seed`.
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// A generator for the stream called `name` under `seed`.
    ///
    /// Two names give unrelated streams. A value drawn for a name therefore does not depend
    /// on how many values were drawn for other names, or in which order: parameters are
    /// seeded by their name, not by the position of their node in a file.
    pub fn for_name(seed: u64, name: &str) -> Self {
        let mut generator = Self::new(seed);
        for byte in name.bytes() {
            generator.state = generator.next_u64() ^ u64::from(byte);
        }
        generator
    }

    /// Continues a generator from a state that [`Generator::state`] returned.
    pub fn from_state(state: u64) -> Self {
        Self { state }
    }

    /// The whole state, for a checkpoint.
    pub fn state(&self) -> u64 {
        self.state
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    /// A number in `[0, 1)`, uniformly distributed, from the top 24 bits.
    pub fn unit(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    /// A number in `[low, high)`, uniformly distributed, for finite `low < high`.
    ///
    /// The number is computed in `f32`. Where the width of the range passes the largest
    /// `f32`, or rounding reaches `high`, which the range excludes, it is computed again in
    /// `f64` and held below `high`; every other number is the one `f32` gives.
    pub fn uniform(&mut self, low: f32, high: f32) -> f32 {
        let unit = self.unit();
        let value = low + (high - low) * unit;
        if value.is_finite() && value < high {
            return value;
        }
        let wide = f64::from(low) + (f64::from(high) - f64::from(low)) * f64::from(unit);
        (wide as f32).min(high.next_down())
    }

    /// A normally distributed number with the given mean and standard deviation.
    ///
    /// Computed with the Box-Muller transform from two uniform numbers. The transform uses
    /// logarithm and cosine of the platform's mathematics library, so the last bit may
    /// differ between platforms; on one platform the stream repeats exactly.
    pub fn normal(&mut self, mean: f32, deviation: f32) -> f32 {
        // `1 - unit` lies in (0, 1], so the logarithm is finite.
        let radius = (-2.0 * f64::from(1.0 - self.unit()).ln()).sqrt();
        let angle = std::f64::consts::TAU * f64::from(self.unit());
        mean + deviation * (radius * angle.cos()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::Generator;

    #[test]
    fn the_same_seed_gives_the_same_stream() {
        let mut first = Generator::new(7);
        let mut second = Generator::new(7);
        let mut other = Generator::new(8);
        let drawn: Vec<u64> = (0..4).map(|_| first.next_u64()).collect();
        assert_eq!(drawn, (0..4).map(|_| second.next_u64()).collect::<Vec<_>>());
        assert_ne!(drawn, (0..4).map(|_| other.next_u64()).collect::<Vec<_>>());
    }

    #[test]
    fn the_first_values_are_those_of_splitmix64() {
        // Reference values of SplitMix64 for the seed 0.
        let mut generator = Generator::new(0);
        assert_eq!(generator.next_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(generator.next_u64(), 0x6E78_9E6A_A1B9_65F4);
    }

    #[test]
    fn streams_by_name_are_unrelated_and_repeatable() {
        let mut weight = Generator::for_name(1, "l1/weight");
        let mut again = Generator::for_name(1, "l1/weight");
        let mut bias = Generator::for_name(1, "l1/bias");
        let value = weight.next_u64();
        assert_eq!(value, again.next_u64());
        assert_ne!(value, bias.next_u64());
    }

    #[test]
    fn a_generator_continues_from_its_state() {
        let mut generator = Generator::new(3);
        generator.next_u64();
        let mut continued = Generator::from_state(generator.state());
        assert_eq!(generator.next_u64(), continued.next_u64());
    }

    #[test]
    fn uniform_numbers_stay_in_their_range() {
        let mut generator = Generator::new(11);
        for _ in 0..1000 {
            let unit = generator.unit();
            assert!((0.0..1.0).contains(&unit));
            let value = generator.uniform(-2.0, 3.0);
            assert!((-2.0..3.0).contains(&value));
        }
    }

    #[test]
    fn uniform_numbers_stay_below_an_adjacent_bound_and_within_the_widest_range() {
        let mut generator = Generator::new(0);
        // The range from a number to the next holds only that number.
        for low in [1.0f32, -1.0, 0.0, 1e-38, -3e38, 1e30, f32::MAX.next_down()] {
            for _ in 0..1000 {
                assert_eq!(generator.uniform(low, low.next_up()), low, "{low}");
            }
        }
        // The width of this range passes the largest f32.
        let values: Vec<f32> = (0..1000)
            .map(|_| generator.uniform(-f32::MAX, f32::MAX))
            .collect();
        assert!(
            values
                .iter()
                .all(|value| (-f32::MAX..f32::MAX).contains(value))
        );
        assert!(values.iter().any(|value| *value < -1e38));
        assert!(values.iter().any(|value| *value > 1e38));
    }

    #[test]
    fn normal_numbers_have_the_asked_mean_and_deviation() {
        let mut generator = Generator::new(5);
        let values: Vec<f64> = (0..20_000)
            .map(|_| f64::from(generator.normal(1.0, 2.0)))
            .collect();
        assert!(values.iter().all(|value| value.is_finite()));
        let mean = values.iter().sum::<f64>() / values.len() as f64;
        let variance = values
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / values.len() as f64;
        assert!((mean - 1.0).abs() < 0.06, "mean {mean}");
        assert!(
            (variance.sqrt() - 2.0).abs() < 0.06,
            "deviation {}",
            variance.sqrt()
        );
    }
}
