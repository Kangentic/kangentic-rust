//! `src/shared/keybindings/keybindings.ts`: every shortcut, what the user rebinds it to, and which ones
//! clash.
//!
//! A combo is text such as `Mod+Shift+P`. `Mod` is Cmd on macOS and Ctrl elsewhere. `Mouse:Middle` is a
//! mouse button. An empty combo is an action with no key.

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{Message, msg};
use serde::Serialize;

use crate::js;
use kangentic_shared_types::text_enum;

text_enum! {
    /// Where a shortcut is live.
    pub enum KeyScope {
        Global = "global",
        Board = "board",
        TaskDialog = "task-dialog",
        CommandBar = "command-bar",
        Panel = "panel",
        BrowserPane = "browser-pane",
        Terminal = "terminal",
        /// While a terminal has the focus.
        TerminalFocused = "terminal-focused",
        Dialog = "dialog",
        Conversation = "conversation",
    }
}

text_enum! {
    /// The heading a shortcut is listed under. `ALL` is the original's `KEY_GROUP_ORDER`.
    pub enum KeyGroup {
        General = "General",
        Dictation = "Dictation",
        TaskDetail = "Task Detail",
        GitChanges = "Git Changes",
        Windows = "Windows",
        Browser = "Browser",
        Terminal = "Terminal",
        Developer = "Developer",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KeybindingDefinition {
    /// The user's own combos are stored under it, so it never changes.
    pub id: &'static str,
    pub label: Message,
    pub description: Option<Message>,
    pub group: KeyGroup,
    pub scope: KeyScope,
    pub default_combo: &'static str,
    pub default_combo_alt: Option<&'static str>,
    pub rebindable: bool,
    /// Whether the terminal takes the combo for itself.
    pub terminal_unsafe: bool,
    /// Whether the Hotkeys tab leaves it out.
    pub hidden: bool,
    pub dev_only: bool,
}

impl KeybindingDefinition {
    /// A shortcut the user can rebind.
    const fn new(
        id: &'static str,
        label: Message,
        group: KeyGroup,
        scope: KeyScope,
        default_combo: &'static str,
    ) -> Self {
        Self {
            id,
            label,
            description: None,
            group,
            scope,
            default_combo,
            default_combo_alt: None,
            rebindable: true,
            terminal_unsafe: false,
            hidden: false,
            dev_only: false,
        }
    }
}

/// Every shortcut, in the order the Hotkeys tab lists them.
pub static KEYBINDINGS: &[KeybindingDefinition] = &[
    KeybindingDefinition {
        description: Some(msg!("Open or close the settings panel.")),
        ..KeybindingDefinition::new(
            "settings.toggle",
            msg!("Toggle settings"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+S",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open or close the usage statistics dashboard.")),
        ..KeybindingDefinition::new(
            "stats.toggle",
            msg!("Toggle Usage Stats"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+U",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Open or close the map of what the conversation index has learned."
        )),
        ..KeybindingDefinition::new(
            "knowledgeGraph.toggle",
            msg!("Toggle Knowledge Graph"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+A",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Open or close the cross-project view of every running agent."
        )),
        ..KeybindingDefinition::new(
            "monitor.toggle",
            msg!("Toggle Agent Monitor"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+M",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Toggle between the board and the backlog view.")),
        ..KeybindingDefinition::new(
            "view.toggleBoardBacklog",
            msg!("Switch board / backlog"),
            KeyGroup::General,
            KeyScope::Board,
            "Mod+Shift+B",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Open the Workflows page; pressed there, go to its list."
        )),
        ..KeybindingDefinition::new(
            "view.toggleWorkflows",
            msg!("Open workflows"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+L",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Show or hide the project sidebar.")),
        ..KeybindingDefinition::new(
            "view.toggleSidebar",
            msg!("Toggle sidebar"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+E",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Collapse or expand the bottom terminal panel.")),
        ..KeybindingDefinition::new(
            "view.toggleTerminalPanel",
            msg!("Toggle terminal panel"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+J",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open or close the command terminal overlay.")),
        ..KeybindingDefinition::new(
            "commandBar.toggle",
            msg!("Toggle Command Terminal"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+P",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Go to the next running agent or Command Terminal terminal in this project."
        )),
        ..KeybindingDefinition::new(
            "session.cycleNext",
            msg!("Next terminal in this project"),
            KeyGroup::General,
            KeyScope::Global,
            "Ctrl+Tab",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Go to the previous running agent or Command Terminal terminal in this project."
        )),
        ..KeybindingDefinition::new(
            "session.cyclePrev",
            msg!("Previous terminal in this project"),
            KeyGroup::General,
            KeyScope::Global,
            "",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Go to the next running agent or Command Terminal terminal, switching project when it is in another."
        )),
        ..KeybindingDefinition::new(
            "session.cycleAllNext",
            msg!("Next terminal in any project"),
            KeyGroup::General,
            KeyScope::Global,
            "Ctrl+Shift+Tab",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Go to the previous running agent or Command Terminal terminal, switching project when it is in another."
        )),
        ..KeybindingDefinition::new(
            "session.cycleAllPrev",
            msg!("Previous terminal in any project"),
            KeyGroup::General,
            KeyScope::Global,
            "",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open the next project in sidebar order.")),
        ..KeybindingDefinition::new(
            "project.cycleNext",
            msg!("Next project"),
            KeyGroup::General,
            KeyScope::Global,
            "Ctrl+Backquote",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open the previous project in sidebar order.")),
        ..KeybindingDefinition::new(
            "project.cyclePrev",
            msg!("Previous project"),
            KeyGroup::General,
            KeyScope::Global,
            "Ctrl+Shift+Backquote",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Hold to dictate; release to populate the focused terminal or text field."
        )),
        ..KeybindingDefinition::new(
            "dictation.pushToTalk",
            msg!("Push-to-talk (hold)"),
            KeyGroup::Dictation,
            KeyScope::Global,
            "Mouse:Back",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open the cross-project Quick Find palette.")),
        ..KeybindingDefinition::new(
            "search.togglePalette",
            msg!("Quick Find"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+Shift+F",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Focus the board search, or open Quick Find if not on the board."
        )),
        ..KeybindingDefinition::new(
            "search.plainFind",
            msg!("Find on board"),
            KeyGroup::General,
            KeyScope::Global,
            "Mod+F",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Open in-viewer search inside the focused Conversation window."
        )),
        ..KeybindingDefinition::new(
            "conversation.find",
            msg!("Find in conversation"),
            KeyGroup::General,
            KeyScope::Conversation,
            "Mod+F",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Open the New Task dialog on the board.")),
        ..KeybindingDefinition::new(
            "task.create",
            msg!("New task"),
            KeyGroup::General,
            KeyScope::Board,
            "Mod+N",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Save the open form, the same as its Save, Create or Done button."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.save",
            msg!("Save edits"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+S",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "dialog.dismiss",
            msg!("Dismiss dialog"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Escape",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "boardManager.nextColumn",
            msg!("Next column"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+PageDown",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "boardManager.prevColumn",
            msg!("Previous column"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+PageUp",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Wrap the selected description text in bold markdown. Fixed."
        )),
        rebindable: false,
        ..KeybindingDefinition::new(
            "description.bold",
            msg!("Bold", context: "hotkey"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+B",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Wrap the selected description text in italic markdown. Fixed."
        )),
        rebindable: false,
        ..KeybindingDefinition::new(
            "description.italic",
            msg!("Italic", context: "hotkey"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+I",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Wrap the selected description text in a markdown link. Fixed."
        )),
        rebindable: false,
        ..KeybindingDefinition::new(
            "description.link",
            msg!("Link", context: "hotkey"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+K",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "description.pastePlain",
            msg!("Paste as plain text"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+Shift+V",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Maximize the open panel: the command terminal, the task detail dialog (view or edit mode), a create dialog (New Task / New Backlog Task), or the Edit Columns dialog."
        )),
        ..KeybindingDefinition::new(
            "panel.maximize",
            msg!("Maximize", context: "hotkey"),
            KeyGroup::TaskDetail,
            KeyScope::Panel,
            "Mod+Shift+M",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Close the open panel: the command terminal, the task detail dialog, or a create dialog (New Task / New Backlog Task). Escape also closes any modal."
        )),
        ..KeybindingDefinition::new(
            "panel.close",
            msg!("Close", context: "hotkey"),
            KeyGroup::TaskDetail,
            KeyScope::Panel,
            "Mod+Shift+W",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Close the focused task detail window by clicking its title bar with this button (default middle mouse button). Rebind to any keyboard chord or mouse button (middle / side)."
        )),
        ..KeybindingDefinition::new(
            "panel.closeViaHeaderClick",
            msg!("Close window (click header)"),
            KeyGroup::TaskDetail,
            KeyScope::Panel,
            "Mouse:Middle",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide the Kangentic browser in the task window."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.toggleBrowser",
            msg!("Toggle Kangentic browser"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Mod+Shift+B",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide the focused Command Terminal's Kangentic browser."
        )),
        ..KeybindingDefinition::new(
            "commandTerminal.toggleBrowser",
            msg!("Toggle Command Terminal browser"),
            KeyGroup::General,
            KeyScope::CommandBar,
            "Mod+Shift+B",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide a shell in the task's folder, beside its agent."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.toggleShell",
            msg!("Toggle shell"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Mod+Shift+T",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide a shell in the project folder, beside the focused Command Terminal."
        )),
        ..KeybindingDefinition::new(
            "commandTerminal.toggleShell",
            msg!("Toggle Command Terminal shell"),
            KeyGroup::General,
            KeyScope::CommandBar,
            "Mod+Shift+T",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide the changes (diff) panel inside the task detail dialog."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.toggleChanges",
            msg!("Toggle Changes panel"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Mod+Shift+G",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide the task's artifacts over the task window body."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.toggleArtifacts",
            msg!("Toggle Artifacts view"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Mod+Shift+O",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Turn Draw on, or off when it is on.")),
        ..KeybindingDefinition::new(
            "artifacts.toolDraw",
            msg!("Draw on the canvas"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "1",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Turn Select on, or off when it is on.")),
        ..KeybindingDefinition::new(
            "artifacts.toolSelect",
            msg!("Select on the canvas"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "2",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Show the canvas at 100%.")),
        ..KeybindingDefinition::new(
            "artifacts.zoomReset",
            msg!("Reset the canvas zoom"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "3",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Turn Fit width on, or off when it is on.")),
        ..KeybindingDefinition::new(
            "artifacts.fitWidth",
            msg!("Fit the canvas to the width"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "4",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Turn Fit view on, or off when it is on.")),
        ..KeybindingDefinition::new(
            "artifacts.fitView",
            msg!("Fit the canvas to the view"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "5",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Show or hide the description panel inside the task detail dialog."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.toggleDescription",
            msg!("Toggle description peek"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Mod+Shift+K",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Move the open task one column left and keep its window open."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.moveColumnLeft",
            msg!("Move task left"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Alt+Shift+ArrowLeft",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Move the open task one column right and keep its window open."
        )),
        ..KeybindingDefinition::new(
            "taskDetail.moveColumnRight",
            msg!("Move task right"),
            KeyGroup::TaskDetail,
            KeyScope::TaskDialog,
            "Alt+Shift+ArrowRight",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Jump to the next change in the diff. Past a file's last change, continues into the next file."
        )),
        default_combo_alt: Some("F7"),
        ..KeybindingDefinition::new(
            "changes.nextChange",
            msg!("Next change"),
            KeyGroup::GitChanges,
            KeyScope::TaskDialog,
            "Alt+ArrowDown",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Jump to the previous change in the diff. Before a file's first change, continues into the previous file."
        )),
        default_combo_alt: Some("Shift+F7"),
        ..KeybindingDefinition::new(
            "changes.prevChange",
            msg!("Previous change"),
            KeyGroup::GitChanges,
            KeyScope::TaskDialog,
            "Alt+ArrowUp",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Select the next file in the Changes panel.")),
        ..KeybindingDefinition::new(
            "changes.nextFile",
            msg!("Next changed file"),
            KeyGroup::GitChanges,
            KeyScope::TaskDialog,
            "Alt+Shift+ArrowDown",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Select the previous file in the Changes panel.")),
        ..KeybindingDefinition::new(
            "changes.prevFile",
            msg!("Previous changed file"),
            KeyGroup::GitChanges,
            KeyScope::TaskDialog,
            "Alt+Shift+ArrowUp",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Copy the selected diff text to the clipboard.")),
        rebindable: false,
        ..KeybindingDefinition::new(
            "changes.copy",
            msg!("Copy selection"),
            KeyGroup::GitChanges,
            KeyScope::TaskDialog,
            "Mod+C",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Snap left: to the left half, or from a right corner to the matching left corner (Win11 stateful snap)."
        )),
        ..KeybindingDefinition::new(
            "window.snapLeft",
            msg!("Snap window left"),
            KeyGroup::Windows,
            KeyScope::Panel,
            "Mod+Shift+ArrowLeft",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Snap right: to the right half, or from a left corner to the matching right corner (Win11 stateful snap)."
        )),
        ..KeybindingDefinition::new(
            "window.snapRight",
            msg!("Snap window right"),
            KeyGroup::Windows,
            KeyScope::Panel,
            "Mod+Shift+ArrowRight",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Snap up: maximize when floating, or move a half-snapped window to its top corner (Win11 stateful snap)."
        )),
        ..KeybindingDefinition::new(
            "window.snapUp",
            msg!("Snap window up"),
            KeyGroup::Windows,
            KeyScope::Panel,
            "Mod+Shift+ArrowUp",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Snap down: restore when maximized, or move a half-snapped window to its bottom corner (Win11 stateful snap)."
        )),
        ..KeybindingDefinition::new(
            "window.snapDown",
            msg!("Snap window down"),
            KeyGroup::Windows,
            KeyScope::Panel,
            "Mod+Shift+ArrowDown",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.inspect",
            msg!("Mark the page"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+Shift+C",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.undoMark",
            msg!("Undo the last mark"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+Z",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.sendAnnotations",
            msg!("Send every annotation"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+Enter",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "artifacts.sendNotes",
            msg!("Send every note"),
            KeyGroup::General,
            KeyScope::Dialog,
            "Mod+Enter",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.zoomIn",
            msg!("Zoom in"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+=",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.zoomOut",
            msg!("Zoom out"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+-",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.zoomReset",
            msg!("Reset zoom"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "Mod+0",
        )
    },
    KeybindingDefinition {
        default_combo_alt: Some("Mod+R"),
        rebindable: false,
        hidden: true,
        ..KeybindingDefinition::new(
            "browser.reload",
            msg!("Reload page"),
            KeyGroup::Browser,
            KeyScope::BrowserPane,
            "F5",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Copy the selected terminal text (Ctrl+Shift+C always copies). With no selection, Ctrl+C cancels the running command instead."
        )),
        default_combo_alt: Some("Mod+Shift+C"),
        rebindable: false,
        terminal_unsafe: true,
        ..KeybindingDefinition::new(
            "terminal.copy",
            msg!("Copy", context: "hotkey"),
            KeyGroup::Terminal,
            KeyScope::Terminal,
            "Mod+C",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Paste text or an image into the terminal (Ctrl+Shift+V also pastes)."
        )),
        default_combo_alt: Some("Mod+Shift+V"),
        rebindable: false,
        terminal_unsafe: true,
        ..KeybindingDefinition::new(
            "terminal.paste",
            msg!("Paste", context: "hotkey"),
            KeyGroup::Terminal,
            KeyScope::Terminal,
            "Mod+V",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        terminal_unsafe: true,
        hidden: true,
        ..KeybindingDefinition::new(
            "terminal.sendNewline",
            msg!("Insert newline"),
            KeyGroup::Terminal,
            KeyScope::Terminal,
            "Mod+Enter",
        )
    },
    KeybindingDefinition {
        rebindable: false,
        terminal_unsafe: true,
        hidden: true,
        ..KeybindingDefinition::new(
            "terminal.interrupt",
            msg!("Interrupt (cancel)"),
            KeyGroup::Terminal,
            KeyScope::Terminal,
            "Ctrl+C",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Clear stuck modes in the focused terminal and repaint it, keeping a running agent's screen."
        )),
        ..KeybindingDefinition::new(
            "terminal.reset",
            msg!("Reset terminal"),
            KeyGroup::Terminal,
            KeyScope::Global,
            "",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Search the focused terminal's output, taking this key from any program there that reads it."
        )),
        ..KeybindingDefinition::new(
            "terminal.find",
            msg!("Find in terminal"),
            KeyGroup::Terminal,
            KeyScope::TerminalFocused,
            "Mod+F",
        )
    },
    KeybindingDefinition {
        description: Some(msg!("Show or hide the activity-engine debug overlay.")),
        dev_only: true,
        ..KeybindingDefinition::new(
            "debug.toggleOverlay",
            msg!("Toggle debug overlay"),
            KeyGroup::Developer,
            KeyScope::Global,
            "Mod+Alt+Shift+D",
        )
    },
    KeybindingDefinition {
        description: Some(msg!(
            "Rebuild main and preload, then restart. Agents pause and resume."
        )),
        dev_only: true,
        ..KeybindingDefinition::new(
            "app.restart",
            msg!("Restart Kangentic"),
            KeyGroup::Developer,
            KeyScope::Global,
            "Mod+Shift+F5",
        )
    },
];

/// The shortcut with this id.
#[must_use]
pub fn get_keybinding(id: &str) -> Option<&'static KeybindingDefinition> {
    KEYBINDINGS.iter().find(|definition| definition.id == id)
}

/// The order a combo names its modifiers in.
const MODIFIER_TOKENS: [&str; 4] = ["Mod", "Ctrl", "Alt", "Shift"];

/// A left click, which no shortcut can have.
pub const CLICK_TOKEN: &str = "Mouse:Left";

/// The main key of a combo and the modifiers before it. Text without a `+` is all main key.
pub(crate) fn split_combo(combo: &str) -> (Vec<&str>, &str) {
    let mut modifiers: Vec<&str> = combo.split('+').collect();
    let main_key = modifiers.pop().unwrap_or_default();
    (modifiers, main_key)
}

/// Whether the key is one letter from A to Z, in either case.
pub(crate) fn is_letter(key: &str) -> bool {
    matches!(key.as_bytes(), [letter] if letter.is_ascii_alphabetic())
}

/// Whether the combo is one or more mouse buttons.
#[must_use]
pub fn is_mouse_combo(combo: &str) -> bool {
    combo.split('+').all(|part| part.starts_with("Mouse:"))
}

/// The buttons of a mouse combo, or none for a key combo.
#[must_use]
pub fn mouse_combo_tokens(combo: &str) -> Vec<&str> {
    if is_mouse_combo(combo) {
        combo.split('+').collect()
    } else {
        Vec::new()
    }
}

/// `MouseEvent.button` for a combo of one button.
#[must_use]
pub fn mouse_combo_to_button(combo: &str) -> Option<u8> {
    match combo {
        "Mouse:Middle" => Some(1),
        "Mouse:Back" => Some(3),
        "Mouse:Forward" => Some(4),
        _ => None,
    }
}

/// The combo as the app writes it: the modifiers in order, and a letter as a capital.
#[must_use]
pub fn normalize_combo(combo: &str) -> String {
    if is_mouse_combo(combo) {
        let mut tokens: Vec<&str> = combo
            .split('+')
            .collect::<IndexSet<_>>()
            .into_iter()
            .collect();
        // A button with no number goes last.
        tokens.sort_by_key(|token| mouse_combo_to_button(token).unwrap_or(u8::MAX));
        return tokens.join("+");
    }
    let (modifiers, main_key) = split_combo(combo);
    let main_key = if is_letter(main_key) {
        main_key.to_ascii_uppercase()
    } else {
        main_key.to_owned()
    };
    MODIFIER_TOKENS
        .into_iter()
        .filter(|token| modifiers.iter().any(|modifier| has_name(modifier, token)))
        .chain([main_key.as_str()])
        .collect::<Vec<_>>()
        .join("+")
}

fn has_name(modifier: &str, token: &str) -> bool {
    modifier.to_lowercase() == token.to_lowercase()
}

/// The combo the action has now: the user's own, or the default one.
#[must_use]
pub fn effective_combo<'combo>(
    id: &str,
    overrides: Option<&'combo IndexMap<String, String>>,
) -> &'combo str {
    let Some(definition) = get_keybinding(id) else {
        return "";
    };
    let own = overrides
        .filter(|_| definition.rebindable)
        .and_then(|overrides| overrides.get(id));
    js::filled(own.map(String::as_str)).unwrap_or(definition.default_combo)
}

/// Whether two shortcuts with one combo would both answer it.
#[must_use]
pub fn scopes_overlap(first: KeyScope, second: KeyScope) -> bool {
    use KeyScope::{
        Board, BrowserPane, CommandBar, Dialog, Global, Panel, TaskDialog, TerminalFocused,
    };
    let overlap = |pair: (KeyScope, KeyScope)| {
        matches!(
            pair,
            (Global, Board)
                | (TaskDialog, BrowserPane)
                | (Dialog, Panel | TaskDialog)
                | (TerminalFocused, TaskDialog | Panel | CommandBar)
        )
    };
    first == second || overlap((first, second)) || overlap((second, first))
}

text_enum! {
    pub enum ConflictSeverity {
        /// Two actions share the combo.
        Conflict = "conflict",
        /// The terminal takes the combo.
        TerminalWarn = "terminal-warn",
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KeyConflict {
    pub combo: String,
    pub ids: Vec<&'static str>,
    pub severity: ConflictSeverity,
}

/// What `detect_conflicts` counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DetectConflictsOptions {
    pub include_dev_only: bool,
    /// Whether `Mod` and `Ctrl` are one key, as they are anywhere but on macOS.
    pub mod_is_ctrl: bool,
}

fn comparable_combo(combo: &str, mod_is_ctrl: bool) -> String {
    let normalized = normalize_combo(combo);
    if !mod_is_ctrl || is_mouse_combo(&normalized) {
        return normalized;
    }
    let folded: Vec<&str> = normalized
        .split('+')
        .map(|part| if part == "Mod" { "Ctrl" } else { part })
        .collect();
    normalize_combo(&folded.join("+"))
}

/// The combos two live actions share, and then those the terminal takes.
#[must_use]
pub fn detect_conflicts(
    overrides: Option<&IndexMap<String, String>>,
    options: DetectConflictsOptions,
) -> Vec<KeyConflict> {
    let comparable = |combo: &str| comparable_combo(combo, options.mod_is_ctrl);
    let resolved: Vec<(&'static KeybindingDefinition, String)> = KEYBINDINGS
        .iter()
        .filter(|definition| {
            definition.rebindable && (!definition.dev_only || options.include_dev_only)
        })
        .map(|definition| {
            (
                definition,
                comparable(effective_combo(definition.id, overrides)),
            )
        })
        .filter(|(_, combo)| !combo.is_empty())
        .collect();

    let mut by_combo: IndexMap<&str, Vec<&'static KeybindingDefinition>> = IndexMap::new();
    for (definition, combo) in &resolved {
        by_combo.entry(combo).or_default().push(definition);
    }
    let mut conflicts = Vec::new();
    for (combo, sharing) in by_combo {
        let mut clashing = IndexSet::new();
        for (index, first) in sharing.iter().enumerate() {
            for second in &sharing[index + 1..] {
                if scopes_overlap(first.scope, second.scope) {
                    clashing.extend([first.id, second.id]);
                }
            }
        }
        if !clashing.is_empty() {
            conflicts.push(KeyConflict {
                combo: combo.to_owned(),
                ids: clashing.into_iter().collect(),
                severity: ConflictSeverity::Conflict,
            });
        }
    }

    let terminal_combos: Vec<String> = KEYBINDINGS
        .iter()
        .filter(|definition| definition.terminal_unsafe)
        .flat_map(|definition| [Some(definition.default_combo), definition.default_combo_alt])
        .flatten()
        .map(comparable)
        .collect();
    for (definition, combo) in resolved {
        if terminal_combos.contains(&combo) {
            conflicts.push(KeyConflict {
                combo,
                ids: vec![definition.id],
                severity: ConflictSeverity::TerminalWarn,
            });
        }
    }
    conflicts
}

/// The combo as Electron names a shortcut of the whole computer, or `None` for one it cannot have.
#[must_use]
pub fn combo_to_accelerator(combo: &str) -> Option<String> {
    if is_mouse_combo(combo) {
        return None;
    }
    let (modifiers, main_key) = split_combo(combo);
    let key = match main_key {
        "Tab" => "Tab".to_owned(),
        "Backquote" => "`".to_owned(),
        letter if is_letter(letter) => letter.to_ascii_uppercase(),
        key if matches!(key.as_bytes(), [b'0'..=b'9']) || is_function_key(key) => key.to_owned(),
        _ => return None,
    };
    let names = [
        ("mod", "CommandOrControl"),
        ("ctrl", "Control"),
        ("alt", "Alt"),
        ("shift", "Shift"),
    ];
    let written = names
        .into_iter()
        .filter(|(token, _)| modifiers.iter().any(|modifier| has_name(modifier, token)))
        .map(|(_, name)| name)
        .chain([key.as_str()])
        .collect::<Vec<_>>();
    Some(written.join("+"))
}

/// `F1` to `F24`.
fn is_function_key(key: &str) -> bool {
    let number = key
        .strip_prefix('F')
        .filter(|digits| !digits.starts_with(['0', '+']));
    number
        .and_then(|digits| digits.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_shortcuts() {
        for case in load(CRATE, "keybindings") {
            let bindings: Vec<_> = KEYBINDINGS
                .iter()
                .map(|definition| {
                    json!([
                        definition.id,
                        definition.label.id(),
                        definition.description.map(Message::id),
                        definition.group,
                        definition.scope,
                        [Some(definition.default_combo), definition.default_combo_alt],
                        [
                            definition.rebindable,
                            definition.terminal_unsafe,
                            definition.hidden,
                            definition.dev_only,
                        ],
                    ])
                })
                .collect();
            case.assert_returns(&(KeyGroup::ALL, bindings));
        }
    }

    #[test]
    fn reads_a_combo() {
        for case in load(CRATE, "combo") {
            let combo: String = case.argument(0);
            case.assert_returns(&json!({
                "normalized": normalize_combo(&combo),
                "accelerator": combo_to_accelerator(&combo),
                "isMouse": is_mouse_combo(&combo),
                "tokens": mouse_combo_tokens(&combo),
                "button": mouse_combo_to_button(&combo),
            }));
        }
        for case in load(CRATE, "click-token") {
            case.assert_returns(&CLICK_TOKEN);
        }
    }

    #[test]
    fn takes_the_users_combo() {
        for case in load(CRATE, "effective-combo") {
            let id: String = case.argument(0);
            let overrides: Option<IndexMap<String, String>> = case.argument(1);
            case.assert_returns(&(
                effective_combo(&id, overrides.as_ref()),
                get_keybinding(&id).map(|definition| definition.id),
            ));
        }
    }

    #[test]
    fn knows_which_scopes_are_live_together() {
        for case in load(CRATE, "scopes-overlap") {
            let overlapping: Vec<[KeyScope; 2]> = KeyScope::ALL
                .iter()
                .flat_map(|first| KeyScope::ALL.iter().map(|second| [*first, *second]))
                .filter(|[first, second]| scopes_overlap(*first, *second))
                .collect();
            case.assert_returns(&overlapping);
        }
    }

    #[test]
    fn finds_the_clashes() {
        for case in load(CRATE, "detect-conflicts") {
            let overrides: Option<IndexMap<String, String>> = case.argument(0);
            let options = DetectConflictsOptions {
                include_dev_only: case.argument(1),
                mod_is_ctrl: case.argument(2),
            };
            case.assert_returns(&detect_conflicts(overrides.as_ref(), options));
        }
    }
}
