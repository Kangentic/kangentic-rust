//! Opens a file's diff in a window of its own: `open-file-window.ts`.

use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_i18n::t;
use kangentic_shared_domain::pop_out::{PopOutChangesFileSeed, pop_out_surface};
use kangentic_shared_types::{PopOutChangesFileParams, PopOutDescriptor, PopOutKind};
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::caught;

/// Asks for the window, and tells of a refusal through `add_toast`.
pub async fn open_changes_file_window(
    core: &Core,
    add_toast: impl FnOnce(NewToast),
    params: PopOutChangesFileParams,
    seed: Option<&PopOutChangesFileSeed>,
) {
    let message = pop_out::Open {
        descriptor: PopOutDescriptor::ChangesFile(params),
        seed: seed.and_then(|seed| serde_json::to_value(seed).ok()),
    };
    match core.request(&message).await {
        Ok(true) => {}
        Ok(false) => {
            let max_instances = pop_out_surface(PopOutKind::ChangesFile)
                .max_instances
                .unwrap_or(0);
            add_toast(NewToast::timed(
                ToastVariant::Info,
                t!("Window limit reached"),
                t!(
                    "{maxInstances, plural, one {# file diff window is open. Close it to open another.} other {# file diff windows are open. Close one to open another.}}",
                    maxInstances = max_instances
                ),
            ));
        }
        Err(failure) => {
            let fallback = t!("The window could not be created.");
            let fields = ipc_failure_toast_fields_or(&caught(failure), Some(&fallback), None);
            let title = t!("Couldn't open file diff");
            add_toast(NewToast {
                reported: fields.reported,
                ..NewToast::timed(ToastVariant::Error, title, fields.message)
            });
        }
    }
}
