//! The `<webview>` element of the original.
//!
//! No browser knows the element but Electron's, so here it is an empty box. It stands where the page goes, and says
//! where that is. The page itself is a [`Webview`](crate::webview_types::Webview).

use dioxus::prelude::*;

/// `rsx!` looks its elements up here. The list of dioxus has no `webview`.
mod dioxus_elements {
    pub mod elements {
        pub mod webview {
            pub const TAG_NAME: &str = "webview";
            pub const NAME_SPACE: Option<&str> = None;
        }
    }

    pub use elements::webview;
}

#[component]
pub fn WebviewBox(src: String, partition: String, takes_input: bool) -> Element {
    let pointer_events = if takes_input { "auto" } else { "none" };
    rsx! {
        webview {
            "src": src,
            "partition": partition,
            // `ALLOW_POPUPS_ATTRIBUTE`
            "allowpopups": "",
            "style": "position: absolute; inset: 0px; width: 100%; height: 100%; pointer-events: {pointer_events};",
            "data-testid": "browser-webview",
        }
    }
}
