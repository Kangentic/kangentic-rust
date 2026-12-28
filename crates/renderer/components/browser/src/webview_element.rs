//! The `<webview>` element of the original.
//!
//! No browser knows the element but Electron's, so here it is an empty box. It stands where the page goes, and says
//! where that is. The page itself is a [`Webview`](crate::webview_types::Webview).

use dioxus::prelude::*;

/// `rsx!` looks its elements up here. The list of dioxus has no `webview`.
mod dioxus_elements {
    pub use dioxus::prelude::dioxus_elements::events;

    pub mod elements {
        pub mod webview {
            pub const TAG_NAME: &str = "webview";
            pub const NAME_SPACE: Option<&str> = None;
        }
    }

    pub use elements::webview;
}

#[component]
pub fn WebviewBox(
    src: String,
    partition: String,
    takes_input: bool,
    onattach: EventHandler<MountedEvent>,
) -> Element {
    let pointer_events = if takes_input { "auto" } else { "none" };
    let style = format!(
        "position: absolute; inset: 0px; width: 100%; height: 100%; pointer-events: {pointer_events};"
    );
    drawn(Attributes {
        src,
        partition,
        plugins: false,
        popups: true,
        style,
        test_id: "browser-webview",
        onattach,
    })
}

/// The attributes of a `<webview>` that the original sets.
pub struct Attributes {
    pub src: String,
    pub partition: String,
    /// `PLUGINS_ATTRIBUTE`
    pub plugins: bool,
    /// `ALLOW_POPUPS_ATTRIBUTE`
    pub popups: bool,
    pub style: String,
    pub test_id: &'static str,
    /// It is in the page.
    pub onattach: EventHandler<MountedEvent>,
}

pub fn drawn(attributes: Attributes) -> Element {
    let Attributes {
        src,
        partition,
        plugins,
        popups,
        style,
        test_id,
        onattach,
    } = attributes;
    rsx! {
        webview {
            onmounted: move |event| onattach.call(event),
            "src": src,
            "partition": partition,
            "plugins": plugins.then_some(""),
            "allowpopups": popups.then_some(""),
            "style": style,
            "data-testid": test_id,
        }
    }
}
