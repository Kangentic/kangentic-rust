//! What the app says after it started: that it crashed before, or draws without the graphics card.

use futures_util::FutureExt;
use futures_util::future::ready;
use jiff::{Timestamp, tz::TimeZone};
use kangentic_shared_types::CrashNotice;
use kangentic_ui_app::app::crash_notice::*;
use kangentic_ui_app::app::gpu_notice::*;
use serde_json::Value;

use crate::check;

#[test]
fn crash_notices() {
    for (fixture, time_zone) in [
        ("crash-notice-toast", "America/New_York"),
        ("crash-notice-toast-tokyo", "Asia/Tokyo"),
    ] {
        let time_zone = TimeZone::get(time_zone).unwrap();
        check(fixture, |case| {
            let notice: CrashNotice = case.argument(0);
            let now: Timestamp = case.argument::<String>(1).parse().unwrap();
            crash_notice_toast(&notice, now, &time_zone, |crashed_at| {
                assert_eq!(Some(crashed_at), notice.crashed_at.as_deref());
                "CLOCK".to_owned()
            })
        });
    }
    check("show-waiting-crash-notice", |case| {
        let answer = match case.argument::<Value>(0) {
            Value::String(message) => Err(message),
            notice => Ok(serde_json::from_value::<Option<CrashNotice>>(notice).unwrap()),
        };
        let mut shown: Vec<String> = Vec::new();
        let show = |notice: &CrashNotice| {
            let toast =
                crash_notice_toast(notice, Timestamp::UNIX_EPOCH, &TimeZone::UTC, str::to_owned);
            shown.push(toast.title);
        };
        show_waiting_crash_notice(ready(answer), show)
            .now_or_never()
            .unwrap();
        shown
    });
}

#[test]
fn gpu_notice() {
    check("resolve-gpu-notice", |case| {
        resolve_gpu_notice(case.argument::<Option<_>>(0).as_ref())
    });
}
