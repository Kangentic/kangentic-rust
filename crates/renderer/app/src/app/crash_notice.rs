//! The one toast after a crash.

use std::fmt::Display;

use jiff::{Timestamp, tz::TimeZone};
use kangentic_i18n::t;
use kangentic_shared_types::{CrashNotice, CrashNoticeKind};

use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};

fn is_same_local_day(value: &str, now: Timestamp, time_zone: &TimeZone) -> bool {
    let day = |moment: Timestamp| time_zone.to_datetime(moment).date();
    value.parse().is_ok_and(|value| day(value) == day(now))
}

/// The toast. It names the time only for a crash today, in the user's time zone.
///
/// `format_clock_time` is the app's own (`src/renderer/lib/datetime.ts`), and gives empty for a time it
/// cannot read.
#[must_use]
pub fn crash_notice_toast(
    notice: &CrashNotice,
    now: Timestamp,
    time_zone: &TimeZone,
    format_clock_time: impl Fn(&str) -> String,
) -> TimedToastInput {
    let (title, message) = match notice.kind {
        CrashNoticeKind::Window => (
            t!("The window crashed and reloaded"),
            t!("Your agents kept running."),
        ),
        CrashNoticeKind::App => {
            let crashed_today = notice.crashed_at.as_deref();
            let crashed_today =
                crashed_today.filter(|value| is_same_local_day(value, now, time_zone));
            let crashed_at = crashed_today.map(format_clock_time).unwrap_or_default();
            let message = if crashed_at.is_empty() {
                t!("The last run ended in a crash.")
            } else {
                t!(
                    "The last run ended in a crash at {crashedAt}.",
                    crashedAt = crashed_at
                )
            };
            (t!("Kangentic crashed"), message)
        }
    };
    TimedToastInput {
        title,
        message: Some(message),
        variant: ToastVariant::Info,
        reported: Some(true),
    }
}

/// Shows the notice the main process kept, once. `take` asks for it, and `show` puts the toast up.
pub async fn show_waiting_crash_notice<Error: Display>(
    take: impl Future<Output = Result<Option<CrashNotice>, Error>>,
    show: impl FnOnce(&CrashNotice),
) {
    match take.await {
        Ok(Some(notice)) => show(&notice),
        Ok(None) => {}
        Err(error) => tracing::warn!("[CRASH-NOTICE] Could not read the crash notice: {error}"),
    }
}
