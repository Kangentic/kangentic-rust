//! Tells of an update that is ready to install, once for each version.

use kangentic_i18n::t;
use kangentic_shared_types::{ConfigPatch, UpdateInstallAnswer, UpdatePhase};
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};
use kangentic_ui_hooks::update_notices::{
    NewUpdateToast, NewUpdateToastState, new_update_toast_decision,
};
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastPatch, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::start;
use kangentic_ui_utils_board::open::ToastActionIcon;
use serde_json::{Map, Value};

use crate::frame::{Frame, use_frame};

/// Saves which versions the person knows of. A failure is only reported.
fn remember(frame: &Frame, seen: Map<String, Value>, operation: &'static str) {
    let saved = frame.host.update_config(ConfigPatch(seen));
    let reports = frame.clone();
    let work = async move {
        if let Err(error) = saved.await {
            reports.host.report_failure("config", operation, &error);
        }
    };
    drop(start(|rest| frame.host.spawn(rest), work));
}

fn is_set(version: &Option<String>) -> Option<&String> {
    version.as_ref().filter(|version| !version.is_empty())
}

fn close_toast(frame: &Frame) {
    let shown = frame.updater.get().new_update_toast_id.clone();
    if let Some(id) = shown {
        frame.toasts.set(|toasts| toasts.dismiss_toast(&id));
        frame
            .updater
            .set(|state| state.set_new_update_toast_id(None));
    }
}

/// The same restart as on the Updates page, which opens only to show that agents still work. A question that failed
/// leaves the toast for another try. So does one that asks for a password: whoever cancels it keeps the app open, and is
/// never told of this version again.
fn restart(frame: &Frame) {
    let (asked, here) = (frame.host.restart_to_update(), frame.clone());
    frame.host.spawn(Box::pin(async move {
        let Some(answer) = asked.await else {
            return;
        };
        let asks_for_password = here.updater.get().status.password_required;
        if answer == UpdateInstallAnswer::Restarting && asks_for_password {
            return;
        }
        close_toast(&here);
        if answer == UpdateInstallAnswer::Waiting {
            here.updater.set(|state| state.open_page());
        }
    }));
}

/// Shows the toast, or has the one that is up name the new version.
fn tell(frame: &Frame, version: &str, asks_for_password: bool) {
    let message = t!("Version {version} is ready to install.", version = version);
    let restarts = frame.clone();
    let action = ToastAction {
        label: t!("Restart to update"),
        icon: Some(if asks_for_password {
            ToastActionIcon::Lock
        } else {
            ToastActionIcon::Update
        }),
        tip: asks_for_password.then(|| t!("Asks for your password")),
        on_click: Callback::new(move || restart(&restarts)),
    };
    let shown = frame.updater.get().new_update_toast_id.clone();
    if let Some(id) = shown.filter(|id| frame.toasts.get().is_shown(id)) {
        frame.toasts.set(|toasts| {
            toasts.update_toast(
                &id,
                ToastPatch {
                    message: Some(message),
                    action: Some(action),
                    ..ToastPatch::default()
                },
            );
        });
        return;
    }
    let (opens, forgets) = (frame.updater.clone(), frame.updater.clone());
    let id = frame.host.add_toast(NewToast {
        on_open: Some(Callback::new(move || {
            opens.set(|state| state.open_page());
        })),
        stay: ToastStay::Persistent {
            action: Some(action),
            on_dismiss: Some(Callback::new(move || {
                forgets.set(|state| state.set_new_update_toast_id(None));
            })),
        },
        ..NewToast::persistent(
            ToastVariant::Info,
            t!("A new update to Kangentic is available"),
            message,
            None,
        )
    });
    frame
        .updater
        .set(|state| state.set_new_update_toast_id(Some(id)));
}

/// `useUpdateToasts`. One component calls it, the layout around every page.
pub fn use_update_toasts() {
    let frame = use_frame();
    let (config_loading, last_seen) = use_store(&frame.configs, |state| {
        (
            state.loading,
            state.config.last_seen_release_notes_version.clone(),
        )
    });
    let (phase, pending_version, asks_for_password, page_open, landing) =
        use_store(&frame.updater, |state| {
            let status = &state.status;
            (
                status.phase,
                status.version.clone(),
                status.password_required,
                state.page_open,
                state.landing,
            )
        });

    let tells = frame.clone();
    use_effect_with(
        (
            config_loading,
            landing,
            last_seen,
            (page_open, asks_for_password),
            pending_version.clone(),
            phase,
        ),
        move |(config_loading, landing, last_seen, shown, pending_version, phase)| {
            let (page_open, asks_for_password) = *shown;
            let told = tells.memory.told_pending_version.borrow().clone();
            let decision = new_update_toast_decision(NewUpdateToastState {
                config_loading: *config_loading,
                phase: Some(*phase),
                pending_version: pending_version.as_deref(),
                last_seen_release_notes_version: told.as_ref().unwrap_or(last_seen),
                page_open,
                landing: *landing,
            });
            let version = is_set(pending_version).filter(|_| decision != NewUpdateToast::None)?;
            tells
                .memory
                .told_pending_version
                .replace(Some(version.clone()));
            if decision == NewUpdateToast::Toast {
                tell(&tells, version, asks_for_password);
            }
            let seen = [(
                "lastSeenReleaseNotesVersion".to_owned(),
                version.clone().into(),
            )];
            remember(&tells, seen.into_iter().collect(), "seen_update_version");
            None
        },
    );

    // The page says it all, so the toast goes when it opens. The button of a blocked update would do nothing.
    let closes = frame.clone();
    let is_over = page_open || phase == UpdatePhase::Blocked;
    use_effect_with(is_over, move |is_over| {
        if *is_over {
            close_toast(&closes);
        }
        None
    });

    // The app opened on the Updates page, and the person went on to the board.
    use_effect_with(
        (landing, page_open, pending_version, phase),
        move |(landing, page_open, pending_version, phase)| {
            if !landing || *page_open {
                return None;
            }
            let app_version = frame.configs.get().app_version.clone();
            let is_downloaded = matches!(phase, UpdatePhase::Ready | UpdatePhase::Waiting);
            let told = is_set(pending_version).filter(|_| is_downloaded);
            if told.is_some() {
                frame.memory.told_pending_version.replace(told.cloned());
            }
            frame.updater.set(|state| state.end_landing());
            let mut seen = Map::new();
            for (key, version) in [
                ("lastWhatsNewShownVersion", app_version.as_ref()),
                ("lastSeenReleaseNotesVersion", told),
            ] {
                if let Some(version) = version {
                    seen.insert(key.to_owned(), version.clone().into());
                }
            }
            remember(&frame, seen, "seen_installed_version");
            frame.host.focus_top_board_terminal();
            None
        },
    );
}
