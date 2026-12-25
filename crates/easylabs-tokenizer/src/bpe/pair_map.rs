//! A hash map for pair keys that is much faster than the default hasher.
//!
//! Pair keys are two token ids packed into a `u64`. They are not secret and the map is never
//! iterated to decide anything, so the default hasher's protection against collision attacks
//! buys nothing here; it only costs time in the innermost loops of training and encoding.

use std::{
    collections::HashMap,
    hash::{BuildHasherDefault, Hasher},
};

/// Mixes a `u64` key (the finalizer of SplitMix64).
#[derive(Debug, Default)]
pub(crate) struct PairHasher(u64);

impl Hasher for PairHasher {
    fn finish(&self) -> u64 {
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 = (self.0 ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = value;
    }
}

/// A map from a pair key to a value.
pub(crate) type PairMap<V> = HashMap<u64, V, BuildHasherDefault<PairHasher>>;
