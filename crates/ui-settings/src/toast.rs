//! The toast of a request that failed.

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;

/// `{ title, ...ipcFailureToastFields(error), variant: 'error' }`
pub(crate) fn failure_toast(title: String, error: &CaughtError) -> NewToast {
    let fields = ipc_failure_toast_fields(error);
    NewToast {
        reported: fields.reported,
        ..NewToast::timed(ToastVariant::Error, title, fields.message)
    }
}
