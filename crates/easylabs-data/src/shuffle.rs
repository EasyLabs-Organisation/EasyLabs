//! Deterministic randomness: the same seed gives the same order on every machine.

use crate::keys::Key;
use sha2::{Digest, Sha256};

/// SplitMix64: a small generator whose whole state is one number.
pub(crate) struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// A generator that starts from `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// The next number.
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    /// A number below `bound`, each equally likely; 0 for a bound of 0.
    pub(crate) fn below(&mut self, bound: u64) -> u64 {
        if bound == 0 {
            return 0;
        }
        // Numbers below the threshold would make small results a little more likely.
        let threshold = bound.wrapping_neg() % bound;
        loop {
            let value = self.next_u64();
            if value >= threshold {
                return value % bound;
            }
        }
    }
}

/// A number derived from a purpose and some numbers, so that different uses of one seed do
/// not draw the same numbers.
pub(crate) fn derive(purpose: &str, numbers: &[u64]) -> u64 {
    let mut hasher = Sha256::new();
    hasher.update(purpose.as_bytes());
    for number in numbers {
        hasher.update(number.to_le_bytes());
    }
    let digest = hasher.finalize();
    let mut bytes = [0; 8];
    for (slot, byte) in bytes.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    u64::from_le_bytes(bytes)
}

/// The order in which the reader hands out `len` entries in `epoch`: a shuffle of
/// `0..len` drawn from `seed` and `epoch` (Fisher and Yates).
pub(crate) fn permutation(len: usize, seed: u64, epoch: u64) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut generator = SplitMix64::new(derive("easylabs-data/shuffle", &[seed, epoch]));
    for index in (1..len).rev() {
        let other = usize::try_from(generator.below(index as u64 + 1)).unwrap_or(index);
        order.swap(index, other);
    }
    order
}

/// The rank of a unit in a split drawn from `seed`: units with the smallest ranks go to the
/// validation part. It depends only on the seed and the content of the unit, not on where
/// the unit stands in the file.
pub(crate) fn rank(seed: u64, key: &Key) -> u64 {
    let mut hasher = Sha256::new();
    hasher.update(b"easylabs-data/split");
    hasher.update(seed.to_le_bytes());
    hasher.update(key);
    let digest = hasher.finalize();
    let mut bytes = [0; 8];
    for (slot, byte) in bytes.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    u64::from_le_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generator_gives_the_published_splitmix64_numbers() {
        let mut generator = SplitMix64::new(1234567);
        assert_eq!(generator.next_u64(), 6457827717110365317);
        assert_eq!(generator.next_u64(), 3203168211198807973);
    }

    #[test]
    fn a_permutation_holds_every_index_once_and_depends_on_seed_and_epoch() {
        let order = permutation(100, 5, 0);
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..100).collect::<Vec<_>>());
        assert_eq!(order, permutation(100, 5, 0));
        assert_ne!(order, permutation(100, 5, 1));
        assert_ne!(order, permutation(100, 6, 0));
        assert!(permutation(0, 1, 1).is_empty());
        assert_eq!(permutation(1, 1, 1), [0]);
    }

    #[test]
    fn below_stays_below_the_bound() {
        let mut generator = SplitMix64::new(9);
        for bound in [1, 2, 3, 7, 1000, u64::MAX] {
            for _ in 0..100 {
                assert!(generator.below(bound) < bound);
            }
        }
        assert_eq!(generator.below(0), 0);
    }
}
