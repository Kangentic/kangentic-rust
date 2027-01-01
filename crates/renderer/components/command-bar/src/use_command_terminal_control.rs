//! The buttons that show and hide the panel: what they say, and their glyph.

use dioxus::prelude::*;
use kangentic_i18n::t;
pub use kangentic_ui_board::open::CommandTerminalControl;
use kangentic_ui_common::badges::icon_slot::IconSlot;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::LOADER_CIRCLE;
use kangentic_ui_stores_board::sessions::select_command_terminal_summary;

use crate::command_terminal_page::use_command_terminal_page;
use crate::window::command_terminal_icon::CommandTerminalIcon;

/// What the button of the open project's panel says.
#[must_use]
pub fn use_command_terminal_control(panel_open: bool) -> CommandTerminalControl {
    let page = use_command_terminal_page();
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let (opening, summary) = use_store(page.sessions.store(), move |state| {
        let (sessions, activity) = (&state.sessions, &state.session_activity);
        let summary = select_command_terminal_summary(sessions, activity, project_id.as_deref());
        (state.command_bar_opening, summary)
    });
    let tip = if opening {
        t!("Resuming terminals...")
    } else if panel_open {
        t!("Hide Command Terminal")
    } else if summary.count > 0 {
        page.others
            .command_terminal_summary_label(summary.count, summary.tone)
    } else {
        t!("No terminals running")
    };
    CommandTerminalControl {
        tone: summary.tone,
        count: summary.count,
        opening,
        tip,
        keys: (!panel_open && !opening).then(|| "commandBar.toggle".to_owned()),
    }
}

#[component]
pub fn CommandTerminalControlMark(
    control: CommandTerminalControl,
    size: f64,
    #[props(into)] test_id_prefix: String,
) -> Element {
    rsx! {
        IconSlot { size, class: "shrink-0",
            if control.opening {
                Icon {
                    icon: LOADER_CIRCLE,
                    size: size - 2.0,
                    class: "animate-spin",
                    "data-testid": "{test_id_prefix}-opening",
                }
            } else {
                CommandTerminalIcon {
                    tone: control.tone,
                    size,
                    test_id: "{test_id_prefix}-icon",
                }
            }
        }
    }
}
