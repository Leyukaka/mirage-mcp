//! Deterministic decoy generator (xoshiro256** seeded by SplitMix64).
//!
//! This is not a CSPRNG and it is not a source of canaries.
//! [`SeededRng::MAY_MINT_CANARIES`] is `false`. [`crate::ports::CanaryIssuer`]
//! must read operating-system entropy and must not call this type. The
//! `rand` crate is intentionally not a dependency of the domain: a ChaCha
//! adapter would be easy to mistake for a CSPRNG, which this port is not.
//!
//! The algorithm is the public-domain xoshiro256** generator of Blackman
//! and Vigna. It is used only to build fabricated tool output.

use std::fmt;
use std::sync::Mutex;

use crate::ports::Rng;

/// FNV-1a 64-bit offset basis.
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
/// FNV-1a 64-bit prime.
const FNV_PRIME: u64 = 1_099_511_627_821;

/// Seeded decoy stream.
///
/// Two values built with the same seed produce the same sequence.
/// [`Self::seed`] does not change when the stream advances, so a strategy
/// can derive a per-secret child without making one call depend on another.
/// Children are still decoys. Do not mint a canary from a child either.
pub struct SeededRng {
    seed: u64,
    state: Mutex<Xoshiro256>,
}

impl SeededRng {
    /// Always `false`.
    ///
    /// [`crate::ports::CanaryIssuer`] must ignore this generator. Flipping
    /// the constant would make session tripwires predictable.
    pub const MAY_MINT_CANARIES: bool = false;

    /// Builds a generator from `seed`.
    ///
    /// `seed` is not a secret. Callers (the composition root, from PR3)
    /// pass an explicit value; this crate does not read operating-system
    /// entropy.
    #[must_use]
    pub fn from_seed(seed: u64) -> Self {
        let mut mixer = seed;
        let mut words = [0u64; 4];
        for word in &mut words {
            *word = splitmix64(&mut mixer);
        }
        // xoshiro256** is stuck when every word is zero. SplitMix64 does not
        // produce that state; the guard keeps a broken seeder from looping.
        if words.iter().all(|word| *word == 0) {
            words[0] = 1;
        }
        Self {
            seed,
            state: Mutex::new(Xoshiro256 { words }),
        }
    }

    /// Original seed. Drawing values does not change it.
    ///
    /// The seed is public on purpose: this stream is predictable. It must
    /// not be reused as a canary.
    #[must_use]
    pub fn seed(&self) -> u64 {
        self.seed
    }

    /// Independent decoy stream for `label`. Does not advance `self`.
    ///
    /// The same label on two generators with the same seed matches. A
    /// different label diverges. The result is still not a canary source.
    #[must_use]
    pub(crate) fn labeled(&self, label: &str) -> Self {
        Self::from_seed(mix_label(self.seed, label))
    }

    fn with_state<T>(&self, body: impl FnOnce(&mut Xoshiro256) -> T) -> T {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        body(&mut guard)
    }
}

impl Rng for SeededRng {
    fn next_u64(&self) -> u64 {
        self.with_state(Xoshiro256::next_u64)
    }

    fn fill_bytes(&self, dest: &mut [u8]) {
        // Draw from the inner state directly. Calling [`Rng::next_u64`] here
        // would lock the mutex twice and deadlock.
        self.with_state(|state| {
            for chunk in dest.chunks_mut(8) {
                let bytes = state.next_u64().to_le_bytes();
                let width = chunk.len();
                chunk.copy_from_slice(&bytes[..width]);
            }
        });
    }
}

impl fmt::Debug for SeededRng {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SeededRng")
            .field("seed", &self.seed)
            .finish_non_exhaustive()
    }
}

/// xoshiro256** state. `words` must not be all zeros.
struct Xoshiro256 {
    words: [u64; 4],
}

impl Xoshiro256 {
    fn next_u64(&mut self) -> u64 {
        let result = self.words[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
        let mixed = self.words[1] << 17;
        self.words[2] ^= self.words[0];
        self.words[3] ^= self.words[1];
        self.words[1] ^= self.words[2];
        self.words[0] ^= self.words[3];
        self.words[2] ^= mixed;
        self.words[3] = self.words[3].rotate_left(45);
        result
    }
}

fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    mixed ^ (mixed >> 31)
}

fn mix_label(seed: u64, label: &str) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in seed.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash ^= 0xff;
    for byte in label.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_sequence_and_a_different_seed_diverges() {
        let left = SeededRng::from_seed(42);
        let right = SeededRng::from_seed(42);
        for _ in 0..8 {
            assert_eq!(left.next_u64(), right.next_u64());
        }
        assert_ne!(
            SeededRng::from_seed(42).next_u64(),
            SeededRng::from_seed(43).next_u64()
        );
    }

    #[test]
    fn seed_one_matches_xoshiro256starstar() {
        let rng = SeededRng::from_seed(1);
        let mut got = [0u64; 4];
        for slot in &mut got {
            *slot = rng.next_u64();
        }
        assert_eq!(
            got,
            [
                0xb3f2_af6d_0fc7_10c5,
                0x853b_5596_4736_4cea,
                0x92f8_9756_082a_4514,
                0x642e_1c7b_c266_a3a7,
            ]
        );
    }

    #[test]
    fn seed_zero_is_not_a_stuck_stream() {
        assert_eq!(SeededRng::from_seed(0).next_u64(), 0x99ec_5f36_cb75_f2b4);
        assert_eq!(SeededRng::from_seed(2).next_u64(), 0x1a28_690d_a8a8_d057);
    }

    #[test]
    fn fill_bytes_matches_little_endian_draws() {
        let rng = SeededRng::from_seed(4);
        let other = SeededRng::from_seed(4);
        let mut wide = [0u8; 8];
        rng.fill_bytes(&mut wide);
        assert_eq!(wide, other.next_u64().to_le_bytes());

        let partial_rng = SeededRng::from_seed(4);
        let mut partial = [0u8; 3];
        partial_rng.fill_bytes(&mut partial);
        assert_eq!(partial, wide[..3]);
    }

    #[test]
    fn seed_is_stable_when_the_stream_advances() {
        let rng = SeededRng::from_seed(7);
        assert_eq!(rng.seed(), 7);
        let _ = rng.next_u64();
        assert_eq!(rng.seed(), 7);
    }

    #[test]
    fn labeled_streams_do_not_advance_the_parent() {
        let parent = SeededRng::from_seed(11);
        let first = parent.labeled("aws-secret").next_u64();
        let _ = parent.next_u64();
        let second = parent.labeled("aws-secret").next_u64();
        assert_eq!(first, second);
        assert_ne!(first, parent.labeled("aws-access-key").next_u64());
        assert_eq!(parent.seed(), 11);
    }

    #[test]
    fn generator_must_not_mint_canaries() {
        const { assert!(!SeededRng::MAY_MINT_CANARIES) };
    }

    #[test]
    fn manifest_has_no_randomness_crate() {
        let manifest = include_str!("../Cargo.toml");
        for needle in [
            "rand_core",
            "rand_chacha",
            "getrandom",
            "chacha20",
            "\"rand\"",
        ] {
            assert!(!manifest.contains(needle), "{needle}");
        }
    }
}
