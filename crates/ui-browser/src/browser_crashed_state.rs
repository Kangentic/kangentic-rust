use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::BrowserCrashKind;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ROTATE_CCW, TRIANGLE_ALERT};

/// What covers a page whose process is gone. The toolbar and the notes under it still work.
///
/// An agent can crash a page, so nothing in here takes the keyboard.
#[component]
pub fn BrowserCrashedState(kind: BrowserCrashKind, onreload: EventHandler<()>) -> Element {
    rsx! {
        div {
            // z-20: over the annotation bar, which has nothing to mark now.
            class: "absolute inset-0 z-20 flex flex-col items-center justify-center gap-4 px-6 bg-surface",
            "data-testid": "browser-pane-crashed",
            "data-crash-kind": kind.as_str(),
            div { class: "p-4 rounded-full bg-warning/10 border border-warning/30 text-warning",
                Icon { icon: TRIANGLE_ALERT, size: 32.0, stroke_width: 1.5 }
            }
            div { class: "flex flex-col items-center gap-1.5 text-center",
                h3 { class: "text-base font-semibold text-fg", {t!("This page stopped")} }
                p { class: "text-xs text-fg-muted",
                    if kind == BrowserCrashKind::OutOfMemory {
                        {t!("It ran out of memory.")}
                    } else {
                        {t!("It crashed.")}
                    }
                }
            }
            button {
                r#type: "button",
                onclick: move |_| onreload.call(()),
                class: "flex items-center gap-1.5 px-3 py-2 text-xs font-medium text-accent-on bg-accent-emphasis hover:bg-accent rounded transition-colors",
                "data-testid": "browser-pane-crashed-reload",
                Icon { icon: ROTATE_CCW, size: 14.0 }
                {t!("Reload", context: "Action")}
            }
        }
    }
}
