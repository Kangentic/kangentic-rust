//! `session-id.ts`: ids shaped and ordered like the ones OpenCode makes, a newer one first.

use std::sync::{Mutex, PoisonError};

const BASE62: &[u8; 62] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const RANDOM_LENGTH: usize = 14;

/// Makes session ids. The app has one, so two ids of one millisecond differ in their order too.
#[derive(Debug, Default)]
pub struct OpenCodeSessionIds {
    /// The time of the last id, and how many that time has had.
    last: Mutex<(u64, u64)>,
}

impl OpenCodeSessionIds {
    /// `mintOpenCodeSessionId(timestamp)`
    ///
    /// # Errors
    /// When the system has no random numbers.
    pub fn mint(&self, now_ms: u64) -> Result<String, getrandom::Error> {
        let mut random = [0; RANDOM_LENGTH];
        getrandom::fill(&mut random)?;
        Ok(self.mint_with(now_ms, random))
    }

    fn mint_with(&self, now_ms: u64, random: [u8; RANDOM_LENGTH]) -> String {
        let counter = {
            let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
            *last = if last.0 == now_ms {
                (now_ms, last.1 + 1)
            } else {
                (now_ms, 1)
            };
            last.1
        };
        // The bits are turned over, so that a later time sorts first. OpenCode keeps the low 48.
        let time = !now_ms.wrapping_mul(0x1000).wrapping_add(counter) & 0xffff_ffff_ffff;
        let random = random.map(|byte| char::from(BASE62[usize::from(byte) % BASE62.len()]));
        format!("ses_{time:012x}{}", String::from_iter(random))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recordings hold what a random part cannot change. This holds the rest of `opencode-adapter.test.ts`.
    #[test]
    fn writes_letters_and_digits_after_the_time() {
        let ids = OpenCodeSessionIds::default();
        let random = [0, 9, 10, 35, 36, 61, 62, 255, 1, 2, 3, 4, 5, 6];
        assert_eq!(
            ids.mint_with(1_796_494_678_331, random),
            "ses_db892a6c4ffe09AZaz07123456"
        );
        let id = ids.mint(1_796_494_678_331).unwrap();
        assert_eq!((&id[..16], id.len()), ("ses_db892a6c4ffd", 30));
        assert!(id[4..].bytes().all(|byte| byte.is_ascii_alphanumeric()));
    }
}
