//! Random bytes, behind a trait so a test can choose them.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the system gave no random bytes: {0}")]
pub struct RandomError(pub String);

/// Where keys, tokens and nonces come from.
pub trait RandomSource: Send + Sync {
    /// Fills `bytes` completely.
    ///
    /// # Errors
    /// When there are no random bytes to be had. `bytes` must not be used then.
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError>;
}

/// The operating system's random bytes, or the browser's in a window's page.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRandom;

impl RandomSource for SystemRandom {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        getrandom::fill(bytes).map_err(|error| RandomError(error.to_string()))
    }
}

/// `N` random bytes.
///
/// # Errors
/// When `random` has none.
pub fn random_array<const N: usize>(random: &dyn RandomSource) -> Result<[u8; N], RandomError> {
    let mut bytes = [0; N];
    random.fill(&mut bytes)?;
    Ok(bytes)
}
