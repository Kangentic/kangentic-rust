//! The Command Terminal's glyph, in the color of what its terminals do.

use dioxus::prelude::*;
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

pub(crate) const fn tone_name(tone: CommandTerminalTone) -> &'static str {
    match tone {
        CommandTerminalTone::Rest => "rest",
        CommandTerminalTone::Thinking => "thinking",
        CommandTerminalTone::Idle => "idle",
    }
}

#[component]
pub fn CommandTerminalIcon(
    tone: CommandTerminalTone,
    #[props(default)] show_plus: bool,
    #[props(default = 20.0)] size: f64,
    #[props(into)] test_id: String,
) -> Element {
    let (mark, class) = match tone {
        CommandTerminalTone::Thinking => (ActivityMarkName::TerminalWorking, "text-active"),
        CommandTerminalTone::Idle => (ActivityMarkName::TerminalIdle, "text-attention"),
        CommandTerminalTone::Rest => (ActivityMarkName::TerminalIdle, ""),
    };
    let mark = if show_plus {
        ActivityMarkName::TerminalNew
    } else {
        mark
    };
    rsx! {
        ActivityMark {
            mark,
            size,
            class,
            "data-testid": test_id,
            "data-activity": tone_name(tone),
            "data-plus": if show_plus { "true" } else { "false" },
        }
    }
}
