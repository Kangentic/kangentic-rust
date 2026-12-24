use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::window::{Maximize, Minimize};
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MINUS, SQUARE, X};

use super::app::use_pop_out_app;

/// The class of a bar that moves the window. On macOS it leaves room for the system's own buttons.
#[must_use]
pub const fn os_title_bar_class(is_mac: bool) -> &'static str {
    if is_mac {
        "os-title-bar pl-20"
    } else {
        "os-title-bar"
    }
}

/// The buttons of a window. macOS draws its own.
#[component]
pub fn PopOutWindowControls(
    /// Closes this window unless it says otherwise.
    on_close: Option<Callback>,
) -> Element {
    let app = use_pop_out_app();
    if app.is_mac {
        return VNode::empty();
    }
    let minimize = {
        let app = app.clone();
        use_callback(move |()| drop(app.ask(Minimize {})))
    };
    let maximize = {
        let app = app.clone();
        use_callback(move |()| drop(app.ask(Maximize {})))
    };
    let close = {
        let app = app.clone();
        use_callback(move |()| match on_close {
            Some(on_close) => on_close(()),
            None => app.close_this_window(),
        })
    };
    let minimize_button = Box::new(move |tip: Vec<Attribute>| {
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| minimize(()),
                class: "p-1.5 hover:bg-surface-hover rounded text-fg-muted hover:text-fg transition-colors",
                "aria-label": t!("Minimize"),
                ..tip,
                Icon { icon: MINUS, size: 16.0 }
            }
        }
    });
    let maximize_button = Box::new(move |tip: Vec<Attribute>| {
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| maximize(()),
                class: "p-1.5 hover:bg-surface-hover rounded text-fg-muted hover:text-fg transition-colors",
                "aria-label": t!("Maximize"),
                ..tip,
                Icon { icon: SQUARE, size: 14.0 }
            }
        }
    });
    let close_button = Box::new(move |tip: Vec<Attribute>| {
        rsx! {
            button {
                r#type: "button",
                onclick: move |_| close(()),
                class: "p-1.5 hover:bg-red-600 rounded text-fg-muted hover:text-white transition-colors",
                "aria-label": t!("Close"),
                "data-testid": "popout-close",
                ..tip,
                Icon { icon: X, size: 16.0 }
            }
        }
    });
    rsx! {
        div { class: "flex items-center gap-1 flex-shrink-0",
            {app.screens.tooltip(t!("Minimize"), minimize_button)}
            {app.screens.tooltip(t!("Maximize"), maximize_button)}
            {app.screens.tooltip(t!("Close"), close_button)}
        }
    }
}
