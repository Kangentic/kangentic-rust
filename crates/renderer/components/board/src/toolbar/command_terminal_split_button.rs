//! The Command Terminal button and the Prompts chevron in one outline.

use dioxus::prelude::*;

use crate::toolbar::command_terminal_button::CommandTerminalButton;
use crate::toolbar::prompts_button::{PromptLaunch, PromptsButton};
use crate::toolbar::toolbar_collapse::ToolbarCollapseClasses;

#[component]
pub fn CommandTerminalSplitButton(
    collapse: ToolbarCollapseClasses,
    label_hidden: bool,
    panel_open: bool,
    ontoggle: EventHandler<()>,
    onlaunchprompt: EventHandler<PromptLaunch>,
) -> Element {
    rsx! {
        div {
            class: "flex h-[34px] shrink-0 items-stretch rounded border border-edge/50",
            "data-testid": "board-command-terminal-group",
            CommandTerminalButton {
                collapse: collapse.command_terminal_control,
                label_hidden,
                panel_open,
                ontoggle,
            }
            PromptsButton { collapse_class: collapse.prompts_chevron, onlaunch: onlaunchprompt }
        }
    }
}
