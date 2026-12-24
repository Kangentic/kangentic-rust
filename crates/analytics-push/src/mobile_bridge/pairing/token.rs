//! The one-time token a QR code carries.

use std::fmt;

use kangentic_mobile_protocol::crypto::random::{RandomError, RandomSource, random_array};

pub const PAIRING_TOKEN_TTL_MS: i64 = 10 * 60 * 1000;

/// Whoever has the token can pair until it is used or too old.
#[derive(Clone, PartialEq, Eq)]
pub struct PairingToken {
    pub token: [u8; 32],
    pub created_at: i64,
    pub expires_at: i64,
    pub consumed: bool,
}

/// Leaves the token out, so it cannot reach a log.
impl fmt::Debug for PairingToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairingToken")
            .field("expires_at", &self.expires_at)
            .field("consumed", &self.consumed)
            .finish_non_exhaustive()
    }
}

impl PairingToken {
    /// # Errors
    /// When the system has no random bytes.
    pub fn mint(random: &dyn RandomSource, now: i64) -> Result<Self, RandomError> {
        Ok(Self {
            token: random_array(random)?,
            created_at: now,
            expires_at: now + PAIRING_TOKEN_TTL_MS,
            consumed: false,
        })
    }

    #[must_use]
    pub const fn is_valid(&self, now: i64) -> bool {
        !self.consumed && now < self.expires_at
    }
}
