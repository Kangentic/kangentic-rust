//! What a toast says of a conversation the agent no longer has: `lib/conversation-expired.ts`.

use kangentic_i18n::t;
use kangentic_shared_types::ConversationExpiredNotice;

use kangentic_ui_hooks::format::datetime::LocalTime;

#[must_use]
pub fn describe_conversation_expired(
    notice: &ConversationExpiredNotice,
    time: &LocalTime,
) -> String {
    let last_active = notice
        .last_active_at
        .as_ref()
        .map_or_else(String::new, |moment| time.format_month_day(moment));
    let task_title = notice.task_title.as_str();
    if last_active.is_empty() {
        t!(
            "\"{taskTitle}\" started fresh because its last conversation expired.",
            taskTitle = task_title
        )
    } else {
        t!(
            "\"{taskTitle}\" started fresh because its conversation from {lastActive} expired.",
            taskTitle = task_title,
            lastActive = last_active
        )
    }
}
