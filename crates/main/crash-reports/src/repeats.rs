//! Counts a failure that comes over and over, and says when the count is worth a write.

use std::time::{Duration, Instant};

/// The count is written at the powers of two, and else this often.
const COUNT_EVERY: Duration = Duration::from_secs(1);

/// How often a failure came after its first time.
#[derive(Debug, Default)]
pub struct Repeats {
    times: u64,
    written: Option<(u64, Instant)>,
}

impl Repeats {
    /// For a failure whose first time counts too.
    #[must_use]
    pub const fn after_one() -> Self {
        Self {
            times: 1,
            written: None,
        }
    }

    /// It came again. The count, when it is to be written now.
    pub fn again(&mut self) -> Option<u64> {
        self.times += 1;
        let is_time = self
            .written
            .is_none_or(|(_, at)| at.elapsed() >= COUNT_EVERY);
        (is_time || self.times.is_power_of_two()).then(|| self.write())
    }

    /// The count at the end of a run, when the one that was written is no longer right.
    pub fn last(&mut self) -> Option<u64> {
        let written = self.written.map_or(0, |(written, _)| written);
        (written != self.times).then(|| self.write())
    }

    fn write(&mut self) -> u64 {
        self.written = Some((self.times, Instant::now()));
        self.times
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_writes_seldom_and_the_end_has_the_right_count() {
        let mut repeats = Repeats::default();
        let written: Vec<u64> = (0..1000).filter_map(|_| repeats.again()).collect();
        assert!(
            written.starts_with(&[1, 2, 4, 8]) && written.len() < 20,
            "{written:?}"
        );
        assert_eq!(repeats.last(), Some(1000));
        assert_eq!(repeats.last(), None);
        assert_eq!(Repeats::default().last(), None);
        assert_eq!(Repeats::after_one().last(), Some(1));
    }
}
