use dioxus::prelude::*;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;

use crate::outside::use_outside;

/// Why the app did not start again, under the buttons of the window's error page.
#[component]
pub fn RootRestartFailure(error: CaughtError) -> Element {
    let outside = use_outside();
    rsx! {
        p { class: "text-sm text-fg-muted max-w-md text-center", "data-testid": "root-error-restart-failure",
            {outside.as_sentence(&outside.describe_ipc_error(&error))}
        }
    }
}
