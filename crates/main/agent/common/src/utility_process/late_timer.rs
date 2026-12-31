//! `late-timer.ts`: how late a timer fired, which tells a busy main process from a silent worker.

use kangentic_shared_types::text_enum;

/// A timer this late measured the process it ran in, not the one it waited for.
pub const MAIN_TIMER_LATE_MS: f64 = 5_000.0;

text_enum! {
    /// `LateTimerBucket`
    pub enum LateTimerBucket {
        OnTime = "on_time",
        OneToFiveSeconds = "1-5s",
        FiveToThirtySeconds = "5-30s",
        ThirtySecondsOrMore = "30s+",
    }
}

/// `lateTimerBucket(lateMs)`
#[must_use]
pub fn late_timer_bucket(late_ms: f64) -> LateTimerBucket {
    if late_ms < 1_000.0 {
        LateTimerBucket::OnTime
    } else if late_ms <= MAIN_TIMER_LATE_MS {
        LateTimerBucket::OneToFiveSeconds
    } else if late_ms < 30_000.0 {
        LateTimerBucket::FiveToThirtySeconds
    } else {
        LateTimerBucket::ThirtySecondsOrMore
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_each_lateness_as_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "late-timer-bucket") {
            case.assert_returns(&late_timer_bucket(case.argument(0)));
        }
    }
}
