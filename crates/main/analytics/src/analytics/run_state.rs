//! What the machine and the window were doing, as fixed words on every error report.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use indexmap::IndexMap;

use super::focus_clock::FocusClock;
use super::run_uptime::RunUptime;
use crate::outside::Platform;
use crate::words::words;

/// The tags of a report, in order.
pub type Tags = IndexMap<String, String>;

words! {
    /// Whether the app holds off macOS's App Nap.
    AppNapActivityState {
        Held = "held",
        None = "none",
        Unsupported = "unsupported",
        Failed = "failed",
    }
}

/// The main window. One that is gone reads the same as no window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowReading {
    pub is_destroyed: bool,
    pub is_minimized: bool,
    pub is_visible: bool,
}

/// A window or a system call that could not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the state could not be read")]
pub struct Unreadable;

/// Where the window's state comes from.
pub trait RunStateSource: Send + Sync {
    /// # Errors
    /// When the window cannot answer.
    fn main_window(&self) -> Result<Option<WindowReading>, Unreadable>;

    /// # Errors
    /// When the focus cannot be read.
    fn app_focused(&self) -> Result<bool, Unreadable>;
}

/// The two readings the browser code keeps: how long since the computer woke, and how far its processor
/// is held down.
pub trait MachineReadings: Send + Sync {
    fn since_wake_bucket(&self, now: i64) -> String;
    fn cpu_speed_limit_bucket(&self) -> String;
}

type AppNapSource = Arc<dyn Fn() -> Result<AppNapActivityState, Unreadable> + Send + Sync>;
type ThermalSource = Arc<dyn Fn() -> Result<String, Unreadable> + Send + Sync>;

const THERMAL_STATES: [&str; 5] = ["nominal", "fair", "serious", "critical", "unknown"];

/// Reads the state when a report is made. One for the whole app.
pub struct RunState {
    pub focus: Arc<FocusClock>,
    uptime: Arc<RunUptime>,
    machine: Box<dyn MachineReadings>,
    sources: Mutex<Sources>,
}

#[derive(Default, Clone)]
struct Sources {
    window: Option<Arc<dyn RunStateSource>>,
    app_nap: Option<AppNapSource>,
    app_nap_process_failed: bool,
    thermal: Option<ThermalSource>,
}

impl RunState {
    #[must_use]
    pub fn new(
        focus: Arc<FocusClock>,
        uptime: Arc<RunUptime>,
        machine: Box<dyn MachineReadings>,
    ) -> Self {
        Self {
            focus,
            uptime,
            machine,
            sources: Mutex::default(),
        }
    }

    fn sources(&self) -> MutexGuard<'_, Sources> {
        self.sources.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_source(&self, source: Option<Arc<dyn RunStateSource>>) {
        self.sources().window = source;
    }

    /// Taking the source away also forgets a failure another process reported.
    pub fn set_app_nap_source(&self, source: Option<AppNapSource>) {
        let mut sources = self.sources();
        sources.app_nap_process_failed &= source.is_some();
        sources.app_nap = source;
    }

    /// Another process of the app could not hold off App Nap.
    pub fn note_app_nap_process_failure(&self) {
        self.sources().app_nap_process_failed = true;
    }

    /// Only macOS says how hot it runs.
    pub fn register_thermal_source(&self, source: ThermalSource, platform: Platform) {
        self.sources().thermal = (platform == Platform::MacOs).then_some(source);
    }

    /// Whether the app has been in the background since `since`.
    #[must_use]
    pub fn unfocused_since(&self, since: i64) -> bool {
        let sources = self.sources().clone();
        sources.focused_now() == Some(false)
            && self.focus.last_blur_at().is_none_or(|blur| blur <= since)
    }

    /// The tags for a report made at `now`.
    #[must_use]
    pub fn tags(&self, now: i64) -> Tags {
        // Copied, so no source is asked while the lock is held.
        let sources = self.sources().clone();
        let focused_now = sources.focused_now();
        let focused_word = match focused_now {
            None => "unknown",
            Some(true) => "yes",
            Some(false) => "no",
        };
        let since_wake = self.machine.since_wake_bucket(now);
        let cpu_speed_limit = self.machine.cpu_speed_limit_bucket();
        let tags = [
            ("since_wake", since_wake.as_str()),
            ("cpu_speed_limit", cpu_speed_limit.as_str()),
            ("run_uptime", self.uptime.current_bucket(now)),
            ("main_window", sources.main_window()),
            ("app_focused", focused_word),
            (
                "background_for",
                self.focus.background_for_bucket(now, focused_now),
            ),
            (
                "focused_for",
                self.focus.focused_for_bucket(now, focused_now),
            ),
            ("app_nap_activity", sources.app_nap().as_str()),
        ];
        let thermal = sources
            .thermal_state()
            .map(|state| ("thermal_state", state));
        tags.into_iter()
            .chain(thermal)
            .map(|(name, word)| (name.to_owned(), word.to_owned()))
            .collect()
    }
}

impl Sources {
    fn main_window(&self) -> &'static str {
        match self.window.as_ref().map(|source| source.main_window()) {
            None | Some(Err(Unreadable)) => "unknown",
            Some(Ok(None)) => "none",
            Some(Ok(Some(window))) => match window {
                WindowReading {
                    is_destroyed: true, ..
                } => "none",
                WindowReading {
                    is_minimized: true, ..
                } => "minimized",
                WindowReading {
                    is_visible: true, ..
                } => "visible",
                _ => "hidden",
            },
        }
    }

    fn focused_now(&self) -> Option<bool> {
        self.window.as_ref()?.app_focused().ok()
    }

    fn app_nap(&self) -> AppNapActivityState {
        match &self.app_nap {
            None => AppNapActivityState::Unsupported,
            Some(_) if self.app_nap_process_failed => AppNapActivityState::Failed,
            Some(read) => read().unwrap_or(AppNapActivityState::Failed),
        }
    }

    fn thermal_state(&self) -> Option<&'static str> {
        let state = self.thermal.as_ref()?();
        let known = state.ok().and_then(|state| {
            THERMAL_STATES
                .into_iter()
                .find(|known| *known == state.as_str())
        });
        Some(known.unwrap_or("unknown"))
    }
}
