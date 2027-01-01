//! The menu of a right click on a terminal in the rail.

use dioxus::prelude::*;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;

use crate::window::command_terminal_context_menu::CommandTerminalContextMenu;
use crate::window::command_terminal_menu_items::{
    CommandTerminalMenuActions, CommandTerminalMenuItems,
};

#[component]
pub fn CommandTerminalRowMenu(
    position: Pointer,
    onclose: Callback<()>,
    actions: CommandTerminalMenuActions,
) -> Element {
    rsx! {
        CommandTerminalContextMenu {
            position,
            onclose: move |()| onclose.call(()),
            test_id: "command-terminal-row-menu",
            CommandTerminalMenuItems {
                onclose,
                test_id_prefix: "command-terminal-row-menu",
                actions,
            }
        }
    }
}
