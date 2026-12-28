//! What the tests of this crate share.

use std::sync::atomic::{AtomicU8, Ordering};

use kangentic_port_fixtures::{Case, load};
use kangentic_protocol::crypto::random::{RandomError, RandomSource};

pub fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

pub fn hex(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}

/// The argument at `index`, which the recording holds as hex.
pub fn bytes(case: &Case, index: usize) -> Vec<u8> {
    unhex(&case.argument::<String>(index))
}

/// The recorder's `key(start)`: 32 bytes that count up by 7.
pub fn recorded_key(start: usize) -> [u8; 32] {
    std::array::from_fn(|index| u8::try_from((start + index * 7) & 0xff).unwrap())
}

/// Random bytes that count up from 1, as in the recordings.
pub struct CountingRandom(AtomicU8);

impl Default for CountingRandom {
    fn default() -> Self {
        Self(AtomicU8::new(1))
    }
}

impl RandomSource for CountingRandom {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes
            .iter_mut()
            .for_each(|byte| *byte = self.0.fetch_add(1, Ordering::Relaxed));
        Ok(())
    }
}
