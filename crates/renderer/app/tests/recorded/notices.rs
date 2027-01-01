//! What the toasts of accounts, expired conversations and Stop scripts say, in two time zones where they hold a time.

use std::rc::Rc;

use jiff::tz::TimeZone;
use kangentic_i18n::Locale;
use kangentic_shared_types::ConversationExpiredNotice;
use kangentic_ui_app::app::account_toasts::{
    describe_account_refused_waiting, describe_account_switch_result, describe_account_switched,
    describe_accounts_all_full, describe_accounts_following, describe_plan_still_refused,
};
use kangentic_ui_app::app::conversation_expired::describe_conversation_expired;
use kangentic_ui_app::app::conversation_expired_toast::{
    ConversationExpiredWindow, show_conversation_expired_notices,
};
use kangentic_ui_app::app::stop_script_toast::stop_script_failure_body;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_utils_board::page::Spawn as _;
use serde_json::json;

use crate::check;
use crate::play::{FakeWindow, maybe_text, play};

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

impl ConversationExpiredWindow for FakeWindow {
    fn take_conversation_expired(
        &self,
        project_id: &str,
    ) -> Answer<Vec<ConversationExpiredNotice>> {
        self.call("tasks.takeConversationExpired", &[json!(project_id)])
    }
}

#[test]
fn tells_of_expired_conversations() {
    check("conversation-expired-notices", |case| {
        let window = Rc::new(FakeWindow::default());
        window.project.replace(Some("project-1".to_owned()));
        json!(play(
            &window,
            &case.argument::<Vec<_>>(0),
            |name, values| match name {
                "show" => {
                    let shows = Rc::clone(&window) as Rc<dyn ConversationExpiredWindow>;
                    let shown =
                        show_conversation_expired_notices(&shows, values[0].as_str().unwrap());
                    let notes = Rc::clone(&window);
                    window.spawn(Box::pin(async move {
                        shown.await;
                        notes.note(json!(["over"]));
                    }));
                }
                "project" => {
                    window.project.replace(maybe_text(&values[0]));
                }
                other => unreachable!("no step {other}"),
            }
        ))
    });
}

#[test]
fn says_why_a_stop_script_failed() {
    check("stop-script-failure-body", |case| {
        stop_script_failure_body(&case.argument::<String>(0), &case.argument(1))
    });
}
