//! The badge on the Browser button of a task's window and of a Command Terminal.

use kangentic_shared_types::BrowserCrashKind;
use kangentic_ui_common::badges::icon_badge::IconBadgeKind;

/// The badge while a page is on. A page that stopped comes before an agent that drives it, because it answers
/// no call.
#[must_use]
pub const fn browser_badge_kind(crash: Option<BrowserCrashKind>, driving: bool) -> IconBadgeKind {
    match (crash, driving) {
        (Some(_), _) => IconBadgeKind::Problems,
        (None, true) => IconBadgeKind::Running,
        (None, false) => IconBadgeKind::Idle,
    }
}
