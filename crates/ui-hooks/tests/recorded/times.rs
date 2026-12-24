//! Dates and times, and the texts that hold one, in two time zones.

use jiff::tz::TimeZone;
use kangentic_i18n::{Locale, RelativeStyle, msg};
use kangentic_shared_types::ConversationExpiredNotice;
use kangentic_ui_hooks::account_toasts::{
    describe_account_refused_waiting, describe_account_switch_result, describe_account_switched,
    describe_accounts_all_full, describe_accounts_following, describe_plan_still_refused,
};
use kangentic_ui_hooks::conversation_expired::describe_conversation_expired;
use kangentic_ui_hooks::datetime::{LocalTime, Moment};
use serde_json::{Value, json};

use crate::check;

const ZONES: [(&str, &str); 2] = [("", "UTC"), ("-new-york", "America/New_York")];
/// The time the recordings hold the clock at: 2026-10-04T12:00:00Z.
const NOW: f64 = 1_791_115_200_000.0;

fn local_time(zone: &str) -> LocalTime {
    LocalTime {
        now: NOW,
        zone: TimeZone::get(zone).unwrap(),
        locale: Locale::En,
    }
}

fn moment(value: &Value) -> Moment<'_> {
    match value {
        Value::String(text) => text.into(),
        Value::Number(number) => number.as_f64().into(),
        _ => Moment::Missing,
    }
}

#[test]
fn shows_a_moment_in_every_form() {
    for (suffix, zone) in ZONES {
        check(&format!("times{suffix}"), |case| {
            let (value, code, at): (Value, String, String) =
                (case.argument(0), case.argument(1), case.argument(2));
            let at: jiff::Timestamp = at.parse().unwrap();
            let locale = Locale::from_code(&code).unwrap();
            let time = LocalTime {
                now: at.as_millisecond() as f64,
                locale,
                ..local_time(zone)
            };
            // The one that reads the clock itself.
            let recorded = LocalTime {
                locale,
                ..local_time(zone)
            };
            // The original had no translations while it was recorded.
            let ago = |style| {
                let text = time.format_time_ago_as(moment(&value), style);
                if text == msg!("just now").in_language(locale) {
                    "just now".to_owned()
                } else {
                    text
                }
            };
            let value = moment(&value);
            json!({
                "dateTime": time.format_date_time(value),
                "shortDateTime": time.format_short_date_time(value),
                "monthDayTime": time.format_month_day_time(value),
                "monthDay": time.format_month_day(value),
                "date": time.format_date(value),
                "numericDate": time.format_numeric_date(value),
                "time": time.format_time(value),
                "shortTime": time.format_short_time(value),
                "clockTime": time.format_clock_time(value),
                "publishTime": time.format_publish_time(value),
                "relativeTime": recorded.format_relative_time(value),
                "timeAgo": ago(RelativeStyle::Long),
                "narrowTimeAgo": ago(RelativeStyle::Narrow),
            })
        });
    }
}

#[test]
fn compares_two_moments() {
    for (suffix, zone) in ZONES {
        let time = local_time(zone);
        check(&format!("time-pairs{suffix}"), |case| {
            let (first, second): (Value, Value) = (case.argument(0), case.argument(1));
            let (first, second) = (moment(&first), moment(&second));
            json!({
                "sameDay": time.is_same_local_day(first, second),
                "between": time.format_duration_between(first, second),
            })
        });
    }
}

#[test]
fn measures_the_widest_relative_time() {
    check("relative-time-samples", |case| {
        let locale = Locale::from_code(&case.argument::<String>(0)).unwrap();
        LocalTime {
            locale,
            ..local_time("UTC")
        }
        .relative_time_samples()
    });
}

#[test]
fn says_what_happened_to_an_account() {
    for (suffix, zone) in ZONES {
        let time = local_time(zone);
        check(&format!("account-toasts{suffix}"), |case| {
            let title: Option<String> = case.argument(2);
            let title = title.as_deref();
            let text = match case.argument::<String>(0).as_str() {
                "switched" => describe_account_switched(&case.argument(1), title),
                "refusedWaiting" => describe_account_refused_waiting(title),
                "stillRefused" => describe_plan_still_refused(&case.argument(1)),
                "following" => describe_accounts_following(&case.argument(1)),
                "allFull" => describe_accounts_all_full(&case.argument(1), &time),
                _ => {
                    let (variant, text) = describe_account_switch_result(&case.argument(1));
                    return json!({ "title": text.title, "message": text.message, "variant": variant });
                }
            };
            json!(text)
        });
    }
}

#[test]
fn says_that_a_conversation_expired() {
    for (suffix, zone) in ZONES {
        let time = local_time(zone);
        check(&format!("conversation-expired{suffix}"), |case| {
            let notice = ConversationExpiredNotice {
                project_id: "p".to_owned(),
                task_id: "t".to_owned(),
                task_title: "Fix login".to_owned(),
                last_active_at: case.argument(0),
            };
            describe_conversation_expired(&notice, &time)
        });
    }
}

/// `LocalTime::now` asks the computer, so only its parts can be compared.
#[test]
fn reads_the_clock() {
    let before = jiff::Timestamp::now().as_millisecond() as f64;
    let time = LocalTime::now();
    assert!(time.now >= before && time.now <= before + 60_000.0);
    assert_eq!(time.format_time_ago(time.now - 120_000.0), "2 minutes ago");
}
