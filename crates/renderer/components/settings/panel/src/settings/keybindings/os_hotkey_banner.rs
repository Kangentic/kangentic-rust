use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::TRIANGLE_EXCLAMATION_POINT;

use crate::settings::settings_card::CardTile;

/// Says that another program may take a shortcut first.
#[component]
pub fn OsHotkeyBanner(action: Option<Element>, status: Option<Element>) -> Element {
    rsx! {
        CardTile { class: "flex items-center gap-3", test_id: "os-hotkey-banner",
            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 16.0, class: "text-yellow-400 flex-shrink-0" }
            div { class: "min-w-0 flex-1 space-y-1.5",
                p { class: "text-sm text-fg-muted",
                    {t!("Your OS and other apps can claim a hotkey first. If one does nothing here, try another combination.")}
                }
                {status}
            }
            if let Some(action) = action {
                div { class: "flex-shrink-0", {action} }
            }
        }
    }
}
