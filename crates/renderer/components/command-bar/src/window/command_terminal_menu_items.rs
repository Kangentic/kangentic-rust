//! What a terminal's menus offer: the one behind the three dots, and the one of a right click.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::BoardConfigGetShortcutsResultItem;
use kangentic_ui_board::toolbar::prompts_menu::PromptsFlyout;
use kangentic_ui_common::controls::kebab_menu::{KebabMenuDivider, KebabMenuItem};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::swimlane_icons::ShortcutGlyph;
use kangentic_ui_common::overlays::portal::Draw;
use kangentic_ui_kit::icon::{
    CIRCLE_STOP, FOLDER_OPEN, GIT_BRANCH, GIT_COMPARE, GLOBE, PENCIL, SEARCH, SQUARE_CHEVRON_RIGHT,
    TERMINAL,
};
use kangentic_ui_kit::{Icon, IconData};

use crate::command_terminal_page::use_command_terminal_page;
use crate::command_terminal_shortcuts::shortcut_test_name;

/// The search in a terminal's own text.
#[derive(Clone, Copy, PartialEq)]
pub struct TerminalFind {
    pub open: bool,
    pub ontoggle: Callback<()>,
}

/// What the items know and do.
#[derive(Clone, PartialEq)]
pub struct CommandTerminalMenuActions {
    pub onrename: Callback<()>,
    pub rename_disabled_reason: Option<String>,
    pub project_path: Option<String>,
    pub onopenfolder: Callback<()>,
    pub oncommands: Callback<()>,
    /// The session a prompt goes to. The prompts are not offered without one.
    pub prompt_session_id: Option<String>,
    pub prompts_project_path: Option<String>,
    pub onswitchbranch: Callback<()>,
    pub changes_open: bool,
    pub ontogglechanges: Callback<()>,
    pub shell_open: bool,
    pub ontoggleshell: Callback<()>,
    pub browser_open: bool,
    pub ontogglebrowser: Callback<()>,
    /// Whether the browser has a page to close.
    pub browser_alive: bool,
    pub onclosebrowser: Callback<()>,
    pub terminal_find: Option<TerminalFind>,
    /// The git items, given what closes the menu.
    pub git: Option<Draw<Callback<()>>>,
    pub shortcuts: Vec<BoardConfigGetShortcutsResultItem>,
    pub onshortcut: Callback<BoardConfigGetShortcutsResultItem>,
    pub stopping: bool,
    pub onstop: Callback<()>,
}

/// An item that closes the menu and then does one thing.
#[component]
fn Item(
    icon: IconData,
    label: String,
    onpick: Callback<()>,
    onclose: Callback<()>,
    #[props(default)] destructive: bool,
    #[props(default)] disabled: bool,
    #[props(!optional)] disabled_reason: Option<String>,
    test_id: String,
) -> Element {
    rsx! {
        KebabMenuItem {
            icon: rsx! {
                Icon { icon, size: 14.0 }
            },
            label,
            onclick: move |_| {
                onclose.call(());
                onpick.call(());
            },
            destructive,
            disabled,
            disabled_reason,
            test_id,
        }
    }
}

#[component]
pub fn CommandTerminalMenuItems(
    onclose: Callback<()>,
    test_id_prefix: &'static str,
    actions: CommandTerminalMenuActions,
) -> Element {
    let page = use_command_terminal_page();
    let test_id = |name: &str| format!("{test_id_prefix}-{name}");
    let has_project = actions
        .project_path
        .as_ref()
        .is_some_and(|path| !path.is_empty());
    let prompt_session_id = actions
        .prompt_session_id
        .clone()
        .filter(|id| !id.is_empty());
    let names = actions
        .shortcuts
        .iter()
        .map(|action| action.id.as_ref().unwrap_or(&action.label).as_str());
    let keys = unique_keys(names);
    let shortcut_rows = actions.shortcuts.iter().zip(keys).map(|(action, key)| {
        let (picked, onshortcut) = (action.clone(), actions.onshortcut);
        let name = shortcut_test_name(&action.label);
        rsx! {
            KebabMenuItem {
                key: "{key}",
                icon: rsx! {
                    ShortcutGlyph { name: action.icon.clone(), size: 14.0 }
                },
                label: action.label.clone(),
                onclick: move |_| {
                    onclose.call(());
                    onshortcut.call(picked.clone());
                },
                test_id: test_id(&name),
            }
        }
    });
    rsx! {
        Item {
            icon: PENCIL,
            label: t!("Rename"),
            onpick: actions.onrename,
            onclose,
            disabled: actions.rename_disabled_reason.is_some(),
            disabled_reason: actions.rename_disabled_reason.clone(),
            test_id: test_id("rename"),
        }
        if let Some(find) = actions.terminal_find {
            Item {
                icon: SEARCH,
                label: if find.open { t!("Close find") } else { t!("Find in terminal") },
                onpick: find.ontoggle,
                onclose,
                disabled_reason: None,
                test_id: test_id("find"),
            }
        }
        if has_project {
            Item {
                icon: FOLDER_OPEN,
                label: t!("Open folder"),
                onpick: actions.onopenfolder,
                onclose,
                disabled_reason: None,
                test_id: test_id("open-folder"),
            }
        }
        Item {
            icon: SQUARE_CHEVRON_RIGHT,
            label: t!("Commands"),
            onpick: actions.oncommands,
            onclose,
            disabled_reason: None,
            test_id: test_id("commands"),
        }
        if let Some(session_id) = prompt_session_id {
            PromptsFlyout {
                project_path: actions.prompts_project_path.clone(),
                onpick: move |prompt_id: String| {
                    onclose.call(());
                    page.others.send_prompt_to_command_terminal(&session_id, &prompt_id);
                },
                onclose: move |()| onclose.call(()),
                test_id_prefix,
            }
        }
        Item {
            icon: GIT_BRANCH,
            label: t!("Switch branch"),
            onpick: actions.onswitchbranch,
            onclose,
            disabled_reason: None,
            test_id: test_id("switch-branch"),
        }
        if has_project {
            Item {
                icon: GIT_COMPARE,
                label: if actions.changes_open { t!("Hide changes") } else { t!("Show changes") },
                onpick: actions.ontogglechanges,
                onclose,
                disabled_reason: None,
                test_id: test_id("toggle-changes"),
            }
        }
        if let Some(git) = &actions.git {
            {git.with(onclose)}
        }
        if has_project {
            Item {
                icon: TERMINAL,
                label: if actions.shell_open { t!("Hide shell") } else { t!("Show shell") },
                onpick: actions.ontoggleshell,
                onclose,
                disabled_reason: None,
                test_id: test_id("toggle-shell"),
            }
        }
        Item {
            icon: GLOBE,
            label: if actions.browser_open { t!("Hide browser") } else { t!("Show browser") },
            onpick: actions.ontogglebrowser,
            onclose,
            disabled_reason: None,
            test_id: test_id("toggle-browser"),
        }
        if actions.browser_alive {
            Item {
                icon: CIRCLE_STOP,
                label: t!("Close browser"),
                onpick: actions.onclosebrowser,
                onclose,
                disabled_reason: None,
                test_id: test_id("close-browser"),
            }
        }
        if !actions.shortcuts.is_empty() {
            KebabMenuDivider {}
            {shortcut_rows}
        }
        KebabMenuDivider {}
        Item {
            icon: CIRCLE_STOP,
            label: if actions.stopping { t!("Stopping...") } else { t!("Stop terminal") },
            onpick: actions.onstop,
            onclose,
            disabled: actions.stopping,
            destructive: true,
            disabled_reason: None,
            test_id: test_id("stop"),
        }
    }
}
