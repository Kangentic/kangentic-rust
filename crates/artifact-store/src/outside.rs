//! What this crate asks of the computer: the time and random bytes.

use std::sync::Arc;

use jiff::Timestamp;
use kangentic_agent_common::clock::Clock;
use kangentic_mobile_protocol::crypto::random::RandomSource;
use kangentic_shared_domain::js::to_iso_string;

use crate::error::{Result, failed};

/// The clock and the random bytes, which a test chooses.
#[derive(Clone)]
pub struct Machine {
    pub clock: Arc<dyn Clock>,
    pub random: Arc<dyn RandomSource>,
}

impl Machine {
    /// `Date.now()`
    pub(crate) fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// `new Date().toISOString()`
    pub(crate) fn now(&self) -> String {
        to_iso_string(Timestamp::from_millisecond(self.now_ms()).unwrap_or_default())
    }

    /// `randomBytes(N)`
    pub(crate) fn random<const N: usize>(&self) -> Result<[u8; N]> {
        let mut bytes = [0; N];
        self.random
            .fill(&mut bytes)
            .map_err(|error| failed(&error.to_string()))?;
        Ok(bytes)
    }

    /// `randomBytes(N).toString('hex')`
    pub(crate) fn random_hex<const N: usize>(&self) -> Result<String> {
        Ok(hex(&self.random::<N>()?))
    }
}

/// `bytes.toString('hex')`
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
