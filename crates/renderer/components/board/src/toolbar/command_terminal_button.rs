//! The toolbar's button that opens and hides the Command Terminal.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::pickers::toolbar_search_filter::ToolbarControlCollapse;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;

use crate::board_page::use_board_page;

const fn tone_name(tone: CommandTerminalTone) -> &'static str {
    match tone {
        CommandTerminalTone::Rest => "rest",
        CommandTerminalTone::Thinking => "thinking",
        CommandTerminalTone::Idle => "idle",
    }
}

#[component]
pub fn CommandTerminalButton(
    collapse: ToolbarControlCollapse,
    label_hidden: bool,
    panel_open: bool,
    ontoggle: EventHandler<()>,
) -> Element {
    let page = use_board_page();
    let control = page.others.use_command_terminal_control(panel_open);
    let name = t!("Command Terminal");
    let (label, detail) = if label_hidden {
        (name.clone(), Some(control.tip.clone()))
    } else {
        (control.tip.clone(), None)
    };
    rsx! {
        Tooltip {
            label,
            detail,
            keys: control.keys.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ontoggle.call(()),
                    "aria-label": name.clone(),
                    "aria-busy": "{control.opening}",
                    class: "flex items-center gap-1.5 rounded-l-[3px] text-sm text-fg-muted hover:text-fg hover:bg-surface-hover/40 transition-colors whitespace-nowrap {collapse.button}",
                    "data-testid": "board-command-terminal",
                    "data-activity": tone_name(control.tone),
                    "data-count": "{control.count}",
                    ..tip,
                    {page.others.command_terminal_control_mark(&control, 16.0, "board-command-terminal")}
                    span { class: collapse.label, {t!("Command Terminal")} }
                }
            },
        }
    }
}
