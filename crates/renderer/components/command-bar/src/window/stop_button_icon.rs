//! The glyph of the button that stops a terminal.

use dioxus::prelude::*;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CIRCLE_STOP, LOADER_CIRCLE};

/// The slot stays while the glyph in it changes, so a press that began on one glyph still ends as a click.
#[component]
pub fn StopButtonIcon(is_thinking: bool, is_idle: bool, stopping: bool) -> Element {
    rsx! {
        IconSlot { size: 20.0,
            if stopping {
                Icon { icon: LOADER_CIRCLE, size: 18.0, class: "animate-spin" }
            } else if is_thinking {
                ActivityMark {
                    mark: ActivityMarkName::ControlStopWorking,
                    size: 20.0,
                    class: "text-active",
                }
            } else if is_idle {
                ActivityMark {
                    mark: ActivityMarkName::ControlStopIdle,
                    size: 20.0,
                    class: "text-attention",
                }
            } else {
                Icon { icon: CIRCLE_STOP, size: 18.0 }
            }
        }
    }
}
