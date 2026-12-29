//! What the app asks of the operating system while agents run (`src/main/platform/`).
//!
//! - [`AppNapHolder`] keeps macOS from slowing the app down while an agent works.
//! - [`StayAwakeHolder`] keeps the computer from going to sleep while an agent runs.
//! - `LoginManager` hears on Linux that the computer sleeps, wakes or shuts down.
//! - [`show_minimized_inactive`] opens a window on the taskbar without taking the focus.
//!
//! The system calls are in one file per system. The first two are behind a trait, and a test over a real message bus plays
//! the login manager.

mod app_nap;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
mod login_manager;
#[cfg(target_os = "macos")]
mod macos;
mod minimized;
mod stay_awake;
#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use tokio::runtime::Handle;

pub use app_nap::{
    ACTIVITY_OPTIONS, ACTIVITY_REASON, AppNapActivity, AppNapActivityState, AppNapCalls,
    AppNapCheckOutcome, AppNapCheckRequester, AppNapCheckResult, AppNapFailureStage, AppNapHolder,
    AppNapReporter, AppNapSelfChecks, AppNapSwitch, AppNapToken, CHECK_TIMEOUT, MirroredAppNap,
    ProcessAppNapState, TAIL, app_nap_reporter, attach_app_nap,
};
#[cfg(target_os = "linux")]
pub use login_manager::{LoginManager, LoginNews};
pub use minimized::{MinimizableWindow, show_minimized_inactive};
pub use stay_awake::{
    HOLD_RELEASED, HOLD_STARTED, Hold, PlainBlocker, PowerRequest, PowerRequestBlocker,
    PowerRequests, PowerSaveBlocker, STAY_AWAKE_REASON, StayAwake, StayAwakeBlocker,
    StayAwakeBlockerState, StayAwakeFailureStage, StayAwakeHolder, StayAwakeReporter,
    attach_stay_awake, stay_awake_reporter,
};

/// A call of the operating system that failed. The text is fixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NativeCallError(pub &'static str);

impl NativeCallError {
    fn caught(self) -> CaughtError {
        CaughtError {
            name: Some("Error".to_owned()),
            message: self.0.to_owned(),
            ..CaughtError::default()
        }
    }
}

/// The App Nap calls of this system. None anywhere but on macOS.
#[must_use]
pub fn system_app_nap() -> Option<Box<dyn AppNapCalls>> {
    #[cfg(target_os = "macos")]
    return Some(Box::new(macos::ProcessActivities));
    #[cfg(not(target_os = "macos"))]
    None
}

/// The blocker for this system (`createStayAwakeBlocker`). `runtime` does the waiting on macOS and Linux, where
/// another process answers.
#[must_use]
pub fn system_stay_awake_blocker(
    runtime: Handle,
    reporter: StayAwakeReporter,
) -> Box<dyn StayAwakeBlocker> {
    #[cfg(windows)]
    {
        let _ = runtime;
        let fallback = Box::new(PlainBlocker::new(Box::new(windows::ExecutionRequired)));
        Box::new(PowerRequestBlocker::new(
            Box::new(windows::SystemRequired),
            fallback,
            reporter,
        ))
    }
    #[cfg(not(windows))]
    {
        let _ = reporter;
        Box::new(PlainBlocker::new(Box::new(AskingBlocker(runtime))))
    }
}

/// Asks in the background, and gives the answer back once the hold is dropped. A hold that is dropped before the
/// answer came is given back as soon as it is there.
#[cfg(not(windows))]
struct AskingBlocker(Handle);

#[cfg(not(windows))]
impl PowerSaveBlocker for AskingBlocker {
    fn start(&self) -> Hold {
        let (hold, dropped) = tokio::sync::oneshot::channel::<()>();
        self.0.spawn(async move {
            #[cfg(target_os = "linux")]
            if let Some(inhibitor) = linux::inhibit().await {
                let _ = dropped.await;
                inhibitor.release().await;
            }
            #[cfg(target_os = "macos")]
            if let Ok(Some(assertion)) =
                tokio::task::spawn_blocking(macos::prevent_idle_sleep).await
            {
                let _ = dropped.await;
                // It logs a refusal itself, and macOS lets go when the app ends.
                let _ =
                    tokio::task::spawn_blocking(move || macos::allow_idle_sleep(assertion)).await;
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos")))]
            drop(dropped);
        });
        Box::new(hold)
    }
}
