//! The hasher of the tables index reduction builds for itself.
//!
//! Every table in this crate stood on `RandomState`, which is SipHash
//! with keys drawn per process. That is the right default where a key
//! may come from an adversary, and nothing here does: the keys are the
//! names and equation numbers of the model being compiled. SipHash pays
//! for its resistance on every lookup, and reduction looks names up by
//! the hundred million.
//!
//! The hash below is the multiply-and-rotate of rustc's own `FxHasher`,
//! written out here rather than taken as a dependency. Its order of
//! iteration is fixed where `RandomState`'s differed in every process,
//! so nothing that ran before can lean on an order, and the counters of
//! a corpus pair, equal to the digit under the random order, are the
//! witness that nothing does now.
//!
//! `OXIDELICA_STD_HASHER=1` puts SipHash back under the same tables, so
//! that both halves of a pair are measured with one binary.

use std::collections::hash_map::RandomState;
use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher, Hasher};

/// A table keyed by names or equation numbers inside reduction.
pub(in crate::compile) type FxMap<K, V> = HashMap<K, V, FxBuild>;
/// A set of names or equation numbers inside reduction.
pub(in crate::compile) type FxSet<K> = HashSet<K, FxBuild>;

const SEED: u64 = 0x51_7c_c1_b7_27_22_0a_95;

fn std_wanted() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_STD_HASHER").is_some())
}

/// Builds the hasher of one table: the fast one, or SipHash under the
/// switch.
#[derive(Clone)]
pub(in crate::compile) enum FxBuild {
    Fx,
    Std(RandomState),
}

impl Default for FxBuild {
    fn default() -> Self {
        if std_wanted() {
            FxBuild::Std(RandomState::new())
        } else {
            FxBuild::Fx
        }
    }
}

pub(in crate::compile) enum FxState {
    Fx(u64),
    Std(std::collections::hash_map::DefaultHasher),
}

impl BuildHasher for FxBuild {
    type Hasher = FxState;
    fn build_hasher(&self) -> FxState {
        match self {
            FxBuild::Fx => FxState::Fx(0),
            FxBuild::Std(state) => FxState::Std(state.build_hasher()),
        }
    }
}

#[inline]
fn mix(hash: u64, word: u64) -> u64 {
    (hash.rotate_left(5) ^ word).wrapping_mul(SEED)
}

impl Hasher for FxState {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        match self {
            FxState::Fx(hash) => {
                let mut h = *hash;
                let (words, rest) = bytes.as_chunks::<8>();
                for word in words {
                    h = mix(h, u64::from_le_bytes(*word));
                }
                if !rest.is_empty() {
                    let mut word = [0u8; 8];
                    word[..rest.len()].copy_from_slice(rest);
                    h = mix(h, u64::from_le_bytes(word));
                }
                *hash = h;
            }
            FxState::Std(state) => state.write(bytes),
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        match self {
            FxState::Fx(hash) => *hash = mix(*hash, u64::from(i)),
            FxState::Std(state) => state.write_u8(i),
        }
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        match self {
            FxState::Fx(hash) => *hash = mix(*hash, i),
            FxState::Std(state) => state.write_u64(i),
        }
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        match self {
            FxState::Fx(hash) => *hash = mix(*hash, i as u64),
            FxState::Std(state) => state.write_usize(i),
        }
    }
    #[inline]
    fn finish(&self) -> u64 {
        match self {
            FxState::Fx(hash) => *hash,
            FxState::Std(state) => state.finish(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash_of(value: &str) -> u64 {
        let mut state = FxBuild::Fx.build_hasher();
        state.write(value.as_bytes());
        state.write_u8(0xff);
        state.finish()
    }

    #[test]
    fn the_same_name_hashes_the_same_and_its_neighbours_apart() {
        assert_eq!(hash_of("a.b.c"), hash_of("a.b.c"));
        // Names that differ only past the first eight bytes, or only in
        // a trailing short word, must still part.
        assert_ne!(hash_of("transformer.r1"), hash_of("transformer.r2"));
        assert_ne!(hash_of("abcdefgh"), hash_of("abcdefghi"));
    }

    #[test]
    fn a_table_finds_what_it_holds() {
        let mut map: FxMap<String, usize> = FxMap::default();
        for i in 0..1000 {
            map.insert(format!("x[{i}].p.v"), i);
        }
        assert_eq!(map.len(), 1000);
        for i in 0..1000 {
            assert_eq!(map.get(&format!("x[{i}].p.v")), Some(&i));
        }
        assert_eq!(map.get("x[1000].p.v"), None);
    }
}
