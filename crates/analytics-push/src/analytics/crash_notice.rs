//! The one notice that says a crash was reported, shown once a run and only for a report that arrived.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_shared_types::{CrashNotice, CrashNoticeKind};
use serde_json::Value;

use crate::js;
use crate::outside::Clock;

/// How long after the window reloads a crash of its page still explains the reload.
pub const WINDOW_RELOAD_ARM_MS: i64 = 60_000;

/// What a sent report earns. `status_code` is the server's answer, `None` when there was none.
#[must_use]
pub fn crash_notice_from_sent_event(
    event: &Value,
    status_code: Option<u16>,
    window_reload_pending: bool,
) -> Option<CrashNotice> {
    if !status_code.is_some_and(|code| (200..300).contains(&code)) {
        return None;
    }
    if js::text_member(event, "level") != Some("fatal") {
        return None;
    }
    let native_crash = event.get("contexts")?.get("native_crash")?;
    if !native_crash.is_object() && !native_crash.is_array() {
        return None;
    }
    let notice = |kind| CrashNotice {
        kind,
        crashed_at: js::text_member(native_crash, "crash_time").map(str::to_owned),
    };
    if native_crash.get("found_at_startup") == Some(&Value::Bool(true)) {
        let abrupt = js::text_member(native_crash, "previous_run_exit") == Some("abrupt");
        return abrupt.then(|| notice(CrashNoticeKind::App));
    }
    let is_window = event
        .get("tags")
        .and_then(|tags| js::text_member(tags, "event.process"))
        == Some("renderer");
    (window_reload_pending && is_window).then(|| notice(CrashNoticeKind::Window))
}

type OnWaiting = Arc<dyn Fn() + Send + Sync>;

/// Keeps the notice until the window takes it. One for the whole app.
pub struct CrashNoticeHolder {
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    window_reload_armed_at: Option<i64>,
    waiting: Option<CrashNotice>,
    earned: bool,
    on_waiting: Option<OnWaiting>,
}

impl CrashNoticeHolder {
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::default(),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window is reloading after its page went away.
    pub fn arm_window_reload(&self) {
        self.state().window_reload_armed_at = Some(self.clock.now());
    }

    pub fn on_sent_event(&self, event: &Value, status_code: Option<u16>) {
        let mut state = self.state();
        if state.earned {
            return;
        }
        let armed_at = state.window_reload_armed_at;
        let window_reload_pending =
            armed_at.is_some_and(|armed_at| self.clock.now() - armed_at <= WINDOW_RELOAD_ARM_MS);
        let Some(notice) = crash_notice_from_sent_event(event, status_code, window_reload_pending) else {
            return;
        };
        if notice.kind == CrashNoticeKind::Window {
            state.window_reload_armed_at = None;
        }
        state.earned = true;
        state.waiting = Some(notice);
        let on_waiting = state.on_waiting.clone();
        drop(state);
        if let Some(on_waiting) = on_waiting {
            on_waiting();
        }
    }

    /// The notice, once.
    #[must_use]
    pub fn take(&self) -> Option<CrashNotice> {
        self.state().waiting.take()
    }

    /// What to call when a notice starts to wait.
    pub fn set_on_waiting(&self, on_waiting: OnWaiting) {
        self.state().on_waiting = Some(on_waiting);
    }
}
