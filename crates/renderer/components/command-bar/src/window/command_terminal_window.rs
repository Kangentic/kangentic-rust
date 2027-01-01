//! The window of one Command Terminal: its header, its terminal, and the pane beside it.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexSet;
use kangentic_i18n::{language, t};
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::browser::command_terminal_browser_owner;
use kangentic_shared_domain::command_terminal::command_terminal_title;
use kangentic_shared_domain::git::resolve_project_root;
use kangentic_shared_domain::pop_out::shell_pop_out_params;
use kangentic_shared_types::{
    AgentCommand, BoardConfigGetShortcutsResultItem, BrowserCrashKind, PopOutDescriptor,
    PopOutTaskParams, ShellPaneOwner,
};
use kangentic_ui_common::badges::icon_badge::IconBadge;
use kangentic_ui_common::controls::header_action_button::{HeaderActionButton, SizedIcon};
use kangentic_ui_common::controls::kebab_menu::KebabMenu;
use kangentic_ui_common::failures::panel_error_boundary::PanelErrorBoundary;
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::marks::swimlane_icons::ShortcutGlyph;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::launch_overlay::LaunchOverlay;
use kangentic_ui_common::overlays::tooltip::{Tooltip, TooltipRow};
use kangentic_ui_common::page::{self, ElementRef, WebEvent, use_element_ref};
use kangentic_ui_dialogs::branch_picker::BranchPicker;
use kangentic_ui_hooks::agents::use_agent_drive_veil::use_agent_drive_veil;
use kangentic_ui_hooks::input::InputEvent;
use kangentic_ui_hooks::input::use_keybinding::{KeybindingOptions, use_keybinding};
use kangentic_ui_hooks::reactive::{use_followed, use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    FOLDER_GIT, GIT_COMPARE, GLOBE, MAXIMIZE_2, MINIMIZE_2, PENCIL, SEARCH, TERMINAL,
};
use kangentic_ui_pop_out::use_pop_out::use_pop_out;
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::{
    CommandTerminalWindowAction, PaneViewMode, SessionField, command_terminal_changes_entity_id,
    select_shell_pane_open, select_shell_pane_session, shell_pane_entity_id, transient_key,
};
use kangentic_ui_stores_board::{Shared, Subscription};
use kangentic_ui_utils_text::links::pop_out_link_browser::PopOutLinkBrowser;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::TerminalLinkBrowser;
use kangentic_ui_window_manager::ManagedWindow;
use kangentic_ui_window_manager::dnd::gesture_page::Pointer;
use kangentic_ui_window_manager::tiling::host_arrangement::window_ids_in_reading_order;
use kangentic_window_api::messages::shell::{OpenExternal, OpenPath};
use wasm_bindgen::JsCast;
use web_sys::Element as WebElement;

use crate::command_terminal_browser::{
    announce_command_terminal_browser_slot, show_command_terminal_browser,
    toggle_command_terminal_browser, toggle_command_terminal_changes,
    toggle_command_terminal_shell, use_command_terminal_browser_alive,
    use_command_terminal_browser_crash,
};
use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};
use crate::command_terminal_shortcuts::{
    run_command_terminal_shortcut, runnable_shortcuts, shortcut_test_name,
};
use crate::elsewhere::{
    CommandPalette, CommandTerminalChanges, CommandTerminalCheckout, CommandTerminalGit,
    CommandTerminalShell, HeaderParts, HeaderPill,
};
use crate::layer::command_terminal_layer::{find, windows_of};
use crate::layer::swap_drag::{SwapDragOptions, start_command_terminal_swap_drag};
use crate::window::command_terminal_menu_items::{
    CommandTerminalMenuActions, CommandTerminalMenuItems, TerminalFind,
};
use crate::window::command_terminal_name_field::CommandTerminalNameField;
use crate::window::command_terminal_pane::{CommandTerminalPane, LinkBrowser};
use crate::window::stop_button_icon::StopButtonIcon;
use crate::window::use_command_terminal_rename::{
    CommandTerminalRename, use_command_terminal_rename,
};
use crate::window::window_terminal::{
    ShownTerminal, WindowTerminal, default_branch_of, use_shown_terminal, use_window_terminal,
};

/// What a press on the header is for, when it is on one of these and not for a swap.
const HEADER_CONTROLS: &str =
    "button, a, input, [role=\"button\"], [role=\"menu\"], [role=\"menuitem\"]";

/// Opens a link in the pane beside the terminal.
struct PaneLinkBrowser {
    page: CommandTerminalPage,
    terminal: Rc<WindowTerminal>,
    project_id: String,
    slot: String,
    owner_key: String,
}

impl TerminalLinkBrowser for PaneLinkBrowser {
    fn open(&self, url: &str) {
        self.terminal.change_layout(|| {
            show_command_terminal_browser(&self.page, &self.project_id, &self.slot)
        });
        self.page
            .sessions
            .request_browser_navigate(&self.owner_key, url);
    }
}

/// What the window has beside its terminal.
#[derive(Debug, Clone, PartialEq)]
struct SidePanes {
    /// The project's folder, without a worktree in it.
    project_path: Option<String>,
    owner_key: Option<String>,
    changes_entity_id: Option<String>,
    changes_open: bool,
    browser_open: bool,
    browser_alive: bool,
    browser_crash: Option<BrowserCrashKind>,
    browser_driving: bool,
    /// The browser is in a window of its own.
    is_browser_popped_out: bool,
    shell_open: bool,
    shell_session_id: Option<String>,
    shell_params: PopOutTaskParams,
    is_shell_popped_out: bool,
    shell_mode: PaneViewMode,
}

impl SidePanes {
    fn shows_browser(&self) -> bool {
        self.browser_open && !self.is_browser_popped_out
    }

    fn shows_changes(&self) -> bool {
        self.changes_open && !self.shows_browser()
    }

    fn shown_shell(&self) -> Option<&String> {
        let is_free = !self.shows_browser() && !self.shows_changes() && !self.is_shell_popped_out;
        self.shell_session_id
            .as_ref()
            .filter(|_| self.shell_open && is_free)
    }

    fn is_shell_expanded(&self) -> bool {
        self.shown_shell().is_some() && self.shell_mode == PaneViewMode::Expanded
    }

    fn is_any_shown(&self) -> bool {
        let shows_changes = self.shows_changes() && self.project_path.is_some();
        self.shows_browser() || shows_changes || self.shown_shell().is_some()
    }
}

fn use_side_panes(
    page: &CommandTerminalPage,
    project_id: Option<&str>,
    project_path: Option<String>,
    slot: &str,
    session_id: Option<&str>,
) -> SidePanes {
    let sessions = page.sessions.store();
    let owner_key = project_id.map(|project_id| command_terminal_browser_owner(project_id, slot));
    let changes_entity_id =
        project_id.map(|project_id| command_terminal_changes_entity_id(project_id, slot));
    let shell_owner = ShellPaneOwner::CommandTerminal {
        slot: slot.to_owned(),
    };
    let shell_entity_id =
        project_id.map(|project_id| shell_pane_entity_id(project_id, &shell_owner));
    let shell_params = shell_pop_out_params(project_id.unwrap_or_default(), &shell_owner);
    let (changes_open, browser_open, offscreen_driving, shell_mode) = use_store(sessions, {
        let (owner_key, changes_entity_id) = (owner_key.clone(), changes_entity_id.clone());
        move |state| {
            let is_of_owner = |owners: &IndexSet<String>| {
                owner_key
                    .as_ref()
                    .is_some_and(|owner_key| owners.contains(owner_key))
            };
            let changes_id = changes_entity_id.as_ref();
            let shell_mode = shell_entity_id
                .as_ref()
                .and_then(|entity_id| state.shell_view_mode.get(entity_id).copied());
            (
                changes_id.is_some_and(|entity_id| state.changes_open_tasks.contains(entity_id)),
                is_of_owner(&state.browser_open_tasks),
                is_of_owner(&state.browser_offscreen_driven_tasks),
                shell_mode.unwrap_or(PaneViewMode::Split),
            )
        }
    });
    let (shell_open, shell_session_id) = use_store(sessions, {
        let project_id = project_id.map(str::to_owned);
        move |state| {
            let project_id = project_id.as_deref();
            let session =
                select_shell_pane_session(&state.sessions, project_id, Some(&shell_owner));
            (
                select_shell_pane_open(state, project_id, &shell_owner),
                session.map(|session| session.id.clone()),
            )
        }
    });
    let browser_window = use_pop_out(&PopOutDescriptor::Browser(PopOutTaskParams {
        task_id: owner_key.clone().unwrap_or_default(),
        project_id: project_id.unwrap_or_default().to_owned(),
    }));
    let shell_window = use_pop_out(&PopOutDescriptor::Shell(shell_params.clone()));
    SidePanes {
        project_path,
        owner_key,
        changes_entity_id,
        changes_open,
        browser_open,
        browser_alive: use_command_terminal_browser_alive(project_id, slot),
        browser_crash: use_command_terminal_browser_crash(project_id, slot),
        browser_driving: use_agent_drive_veil(session_id, offscreen_driving).visible,
        is_browser_popped_out: browser_window.is_open,
        shell_open,
        shell_session_id,
        shell_params,
        is_shell_popped_out: shell_window.is_open,
        shell_mode,
    }
}

/// Where the links of the terminal open, unless the Browser pane is turned off.
fn use_link_browser(
    page: &CommandTerminalPage,
    terminal: &Rc<WindowTerminal>,
    project_id: Option<&str>,
    slot: &str,
    panes: &SidePanes,
) -> Option<LinkBrowser> {
    let is_enabled = use_store(page.configs.store(), |state| {
        let browser = state.config.browser.as_ref();
        browser.and_then(|browser| browser.enabled) != Some(false)
    });
    let owner = project_id.map(str::to_owned).zip(panes.owner_key.clone());
    use_memo_with(
        (is_enabled, owner, panes.is_browser_popped_out),
        |(is_enabled, owner, is_popped_out)| {
            let (project_id, owner_key) = owner.clone().filter(|_| *is_enabled)?;
            if *is_popped_out {
                let outside = page.clone();
                return Some(LinkBrowser(Rc::new(PopOutLinkBrowser {
                    browsers: Rc::new(page.clone()),
                    spawn: Rc::new(page.clone()),
                    failures: Rc::clone(&page.failures),
                    project_id,
                    owner_key,
                    open_external: Rc::new(move |url| {
                        drop(outside.ask(OpenExternal {
                            url: url.to_owned(),
                        }));
                    }),
                })));
            }
            Some(LinkBrowser(Rc::new(PaneLinkBrowser {
                page: page.clone(),
                terminal: Rc::clone(terminal),
                project_id,
                slot: slot.to_owned(),
                owner_key,
            })))
        },
    )
}

/// The buttons of the header, and which of them stay when there is no room for all.
fn header_pills(
    has_find: bool,
    has_project: bool,
    shortcuts: &[BoardConfigGetShortcutsResultItem],
) -> Vec<HeaderPill> {
    let pill = |id: &str, priority| HeaderPill {
        id: id.to_owned(),
        priority,
        label: None,
    };
    let mut pills = Vec::new();
    if has_find {
        pills.push(pill("find", 26));
    }
    if has_project {
        pills.extend([pill("folder", 40), pill("changes", 30), pill("shell", 29)]);
    }
    pills.extend([pill("browser", 28), pill("branch", 25)]);
    pills.extend(shortcuts.iter().map(|action| HeaderPill {
        label: Some(action.label.clone()),
        ..pill(&shortcut_pill_id(action), 10)
    }));
    pills
}

fn shortcut_pill_id(action: &BoardConfigGetShortcutsResultItem) -> String {
    format!("shortcut:{}", action.id.as_ref().unwrap_or(&action.label))
}

fn has_something(text: Option<&String>) -> Option<&String> {
    text.filter(|text| !text.is_empty())
}

/// What the buttons and the menu of a window do.
#[derive(Clone, Copy, PartialEq)]
struct WindowCalls {
    toggle_changes: Callback<()>,
    toggle_browser: Callback<()>,
    toggle_shell: Callback<()>,
    open_folder: Callback<()>,
    change_branch: Callback<String>,
    run_shortcut: Callback<BoardConfigGetShortcutsResultItem>,
    stop: Callback<()>,
    toggle_find: Callback<()>,
}

/// Something a toggle does in a window of the open project.
type SideToggle = fn(&CommandTerminalPage, &str, &str);

fn use_side_toggle(
    page: &CommandTerminalPage,
    terminal: &Rc<WindowTerminal>,
    project_id: Option<&String>,
    slot: &str,
    toggle: SideToggle,
) -> Callback<()> {
    let (page, terminal) = (page.clone(), Rc::clone(terminal));
    let (project_id, slot) = (project_id.cloned(), slot.to_owned());
    use_callback(move |()| {
        terminal.change_layout(|| {
            if let Some(project_id) = &project_id {
                toggle(&page, project_id, &slot);
            }
        });
    })
}

/// Does what the rail asked of this window, once the menu that asked is gone.
fn use_window_actions(
    page: &CommandTerminalPage,
    slot: &str,
    act: Callback<CommandTerminalWindowAction>,
) {
    let (page, slot) = (page.clone(), slot.to_owned());
    use_effect_on((), move |()| {
        let (life, screens) = (Life::default(), Screens::here());
        let end = life.clone().end_on_drop();
        let heard = page.clone();
        let follows = page.sessions.store().subscribe(move |_, changed| {
            if !changed.contains(&SessionField::PendingCommandTerminalWindowActions) {
                return;
            }
            let Some(project_id) = heard.project_id() else {
                return;
            };
            let taken = heard
                .sessions
                .take_command_terminal_window_action(&project_id, &slot);
            let Some(action) = taken else {
                return;
            };
            let (life, screens) = (life.clone(), screens.clone());
            page::next_frame(move || {
                if !life.is_over() {
                    let _screens = screens.enter();
                    act.call(action);
                }
            });
        });
        Subscription::new(move || drop((follows, end)))
    });
}

/// The place of the Browser pane, which `CommandTerminalBrowserHost` lays over it.
#[component]
fn BrowserPlace(owner_key: String) -> Element {
    use_effect_on((), |()| {
        announce_command_terminal_browser_slot();
        Subscription::new(announce_command_terminal_browser_slot)
    });
    rsx! {
        div { class: "h-full w-full", "data-command-terminal-browser-slot": owner_key }
    }
}

/// The name in the header, or the field it is changed in.
#[component]
fn WindowName(
    rename: CommandTerminalRename,
    slot: String,
    has_session: bool,
    title: ElementRef,
    pencil: ElementRef,
    /// Gives the keyboard back to the terminal.
    onleave: Callback<()>,
) -> Element {
    let name = rename.display_name.clone();
    let shown_name = name.clone();
    let pencil_tip = t!("Rename terminal");
    let pencil_tip = tip_label(
        !has_session,
        rename.disabled_reason.as_deref(),
        Some(&pencil_tip),
    )
    .to_owned();
    rsx! {
        div { class: "flex flex-1 min-w-[64px] items-center gap-1.5",
            if rename.editing {
                CommandTerminalNameField {
                    initial_name: name,
                    placeholder: command_terminal_title(Some(&slot)).in_language(language()),
                    oncommit: move |(value, by_key)| {
                        rename.commit.call((value, by_key));
                        if by_key {
                            onleave.call(());
                        }
                    },
                    oncancel: move |()| {
                        rename.cancel.call(());
                        onleave.call(());
                    },
                    class: "text-base font-semibold leading-6",
                    test_id: "command-bar-name-field",
                }
            } else {
                Tooltip {
                    label: name,
                    draw: move |tip: Vec<Attribute>| {
                        let title = title.clone();
                        rsx! {
                            span {
                                onmounted: move |event| title.keep(&event),
                                class: "min-w-0 text-base font-semibold text-fg truncate",
                                "data-testid": "command-bar-label",
                                ..tip,
                                {shown_name.clone()}
                            }
                        }
                    },
                }
                Tooltip {
                    label: pencil_tip,
                    draw: move |tip: Vec<Attribute>| {
                        let pencil = pencil.clone();
                        rsx! {
                            button {
                                onmounted: move |event| pencil.keep(&event),
                                r#type: "button",
                                onclick: move |_| rename.start_editing.call(()),
                                disabled: !has_session,
                                class: "inline-flex h-[22px] w-[22px] flex-shrink-0 items-center justify-center rounded text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-secondary disabled:cursor-not-allowed disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-fg-faint",
                                "aria-label": t!("Rename terminal"),
                                "data-testid": "command-bar-rename",
                                ..tip,
                                Icon { icon: PENCIL, size: 14.0 }
                            }
                        }
                    },
                }
            }
        }
    }
}

/// The button in front of the name. It shows whether the agent works.
#[component]
fn StopButton(is_thinking: bool, is_idle: bool, stopping: bool, onstop: Callback<()>) -> Element {
    let label = if stopping {
        t!("Stopping terminal")
    } else {
        t!("Stop terminal")
    };
    let class = if stopping {
        "inline-flex items-center justify-center p-1 rounded-full transition-colors flex-shrink-0 disabled:cursor-not-allowed text-fg-muted"
    } else if is_thinking || is_idle {
        "inline-flex items-center justify-center p-1 rounded-full transition-colors flex-shrink-0 disabled:cursor-not-allowed hover:bg-surface-hover"
    } else {
        "inline-flex items-center justify-center p-1 rounded-full transition-colors flex-shrink-0 disabled:cursor-not-allowed text-red-400 hover:bg-red-400/10"
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    onclick: move |_| onstop.call(()),
                    disabled: stopping,
                    class,
                    "aria-label": label.clone(),
                    "data-testid": "command-bar-terminate-button",
                    ..tip,
                    StopButtonIcon { is_thinking, is_idle, stopping }
                }
            },
        }
    }
}

/// What the Browser button's tip says of the page.
fn browser_detail(panes: &SidePanes) -> Option<String> {
    match panes.browser_crash {
        Some(BrowserCrashKind::OutOfMemory) => Some(t!("Page ran out of memory")),
        Some(BrowserCrashKind::Crashed) => Some(t!("Page crashed")),
        None if panes.browser_driving => Some(t!("Agent is driving")),
        None => panes.browser_alive.then(|| t!("Page kept")),
    }
}

/// The buttons of the header that have room there.
#[component]
fn HeaderPills(
    /// The ids of the buttons with no room.
    hidden: IndexSet<String>,
    /// Whether the search bar is open, when the terminal has one.
    #[props(!optional)]
    find_open: Option<bool>,
    panes: SidePanes,
    changes_facts: Vec<TooltipRow>,
    #[props(!optional)] changes_badge: Option<
        kangentic_ui_common::badges::icon_badge::IconBadgeKind,
    >,
    branch: String,
    default_branch: String,
    shortcuts: Vec<BoardConfigGetShortcutsResultItem>,
    calls: WindowCalls,
    pills: ElementRef,
) -> Element {
    let page = use_command_terminal_page();
    let shows = |id: &str| !hidden.contains(id);
    let has_project = panes.project_path.is_some();
    let browser_badge = panes.browser_alive.then(|| {
        page.others
            .browser_badge_kind(panes.browser_crash, panes.browser_driving)
    });
    let changes_tip = if panes.changes_open {
        t!("Hide changes")
    } else {
        t!("Show changes")
    };
    let shell_tip = if panes.shell_open {
        t!("Hide shell")
    } else {
        t!("Show shell")
    };
    let browser_tip = if panes.browser_open {
        t!("Hide browser")
    } else {
        t!("Show browser")
    };
    let shown_shortcuts: Vec<_> = shortcuts
        .iter()
        .map(|action| (shortcut_pill_id(action), action))
        .filter(|(id, _)| shows(id))
        .collect();
    let keys = unique_keys(shown_shortcuts.iter().map(|(id, _)| id.as_str()));
    let shortcut_pills = shown_shortcuts.into_iter().zip(keys).map(|((id, action), key)| {
        let (picked, icon) = (action.clone(), action.icon.clone());
        rsx! {
            div { key: "{key}", "data-pill-id": id, class: "flex-shrink-0",
                HeaderActionButton {
                    icon: SizedIcon::drawn(move |size| rsx! {
                        ShortcutGlyph { name: icon.clone(), size }
                    }),
                    onclick: move |_| calls.run_shortcut.call(picked.clone()),
                    tip: action.command.clone(),
                    label: action.label.clone(),
                    test_id: format!("command-bar-shortcut-{}", shortcut_test_name(&action.label)),
                }
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| pills.keep(&event),
            class: "flex items-center gap-3 flex-shrink-0",
            if let Some(active) = find_open.filter(|_| shows("find")) {
                div { "data-pill-id": "find", class: "flex-shrink-0",
                    HeaderActionButton {
                        icon: SEARCH,
                        onclick: move |_| calls.toggle_find.call(()),
                        active,
                        tip: t!("Find in terminal"),
                        keys: "terminal.find".to_owned(),
                        test_id: "command-bar-find-toggle".to_owned(),
                    }
                }
            }
            if has_project && shows("folder") {
                div { "data-pill-id": "folder", class: "flex-shrink-0",
                    HeaderActionButton {
                        icon: FOLDER_GIT,
                        onclick: move |_| calls.open_folder.call(()),
                        tip: t!("Open project folder"),
                        test_id: "command-bar-folder-button".to_owned(),
                    }
                }
            }
            if has_project && shows("changes") {
                div { "data-pill-id": "changes", class: "relative flex-shrink-0",
                    HeaderActionButton {
                        icon: GIT_COMPARE,
                        onclick: move |_| calls.toggle_changes.call(()),
                        active: panes.changes_open,
                        tip: changes_tip,
                        facts: changes_facts,
                        aria_label: t!("Toggle changes"),
                        test_id: "command-bar-changes-toggle".to_owned(),
                    }
                    if let Some(kind) = changes_badge {
                        IconBadge { kind, test_id: "command-bar-changes-badge".to_owned() }
                    }
                }
            }
            if has_project && shows("shell") {
                div { "data-pill-id": "shell", class: "relative flex-shrink-0",
                    HeaderActionButton {
                        icon: TERMINAL,
                        onclick: move |_| calls.toggle_shell.call(()),
                        active: panes.shell_open,
                        tip: shell_tip,
                        keys: "commandTerminal.toggleShell".to_owned(),
                        aria_label: t!("Toggle shell"),
                        test_id: "command-bar-shell-toggle".to_owned(),
                    }
                }
            }
            if shows("browser") {
                div { "data-pill-id": "browser", class: "relative flex-shrink-0",
                    HeaderActionButton {
                        icon: GLOBE,
                        onclick: move |_| calls.toggle_browser.call(()),
                        active: panes.browser_open,
                        tip: browser_tip,
                        keys: "commandTerminal.toggleBrowser".to_owned(),
                        detail: browser_detail(&panes),
                        aria_label: t!("Toggle browser"),
                        test_id: "command-bar-browser-toggle".to_owned(),
                    }
                    if let Some(kind) = browser_badge {
                        IconBadge { kind, test_id: "command-bar-browser-toggle-alive".to_owned() }
                    }
                }
            }
            if shows("branch") {
                div { "data-pill-id": "branch", class: "flex-shrink-0",
                    BranchPicker {
                        value: branch,
                        default_branch,
                        onchange: move |branch| calls.change_branch.call(branch),
                    }
                }
            }
            {shortcut_pills}
        }
    }
}

/// Gives a terminal all of the panel, or the grid back.
#[component]
fn ExpandButton(is_expanded: bool, ontoggle: Callback<()>) -> Element {
    let label = if is_expanded {
        t!("Restore the grid")
    } else {
        t!("Expand terminal")
    };
    let class = if is_expanded {
        "p-1.5 rounded transition-colors flex-shrink-0 bg-surface-hover text-fg"
    } else {
        "p-1.5 rounded transition-colors flex-shrink-0 text-fg-faint hover:text-fg-tertiary hover:bg-surface-hover"
    };
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| ontoggle.call(()),
                    class,
                    "aria-label": label.clone(),
                    "data-testid": "command-bar-expand",
                    ..tip,
                    if is_expanded {
                        Icon { icon: MINIMIZE_2, size: 16.0 }
                    } else {
                        Icon { icon: MAXIMIZE_2, size: 16.0 }
                    }
                }
            },
        }
    }
}

/// The edge between the terminal and what is beside it.
#[component]
fn SplitDivider(is_resizing: bool, onresizestart: Callback<MouseEvent>) -> Element {
    rsx! {
        Tooltip {
            label: t!("Drag to resize"),
            draw: move |tip: Vec<Attribute>| rsx! {
                div {
                    onmousedown: move |event| onresizestart.call(event),
                    "data-testid": "command-bar-split-divider",
                    role: "separator",
                    "aria-orientation": "vertical",
                    class: "group relative z-10 w-1 -mx-0.5 flex-shrink-0 cursor-col-resize",
                    ..tip,
                    span { class: "absolute inset-y-0 -inset-x-1" }
                    span {
                        class: if is_resizing { "absolute inset-0 transition-colors bg-accent/60" } else { "absolute inset-0 transition-colors group-hover:bg-accent/40" },
                    }
                }
            },
        }
    }
}

/// One Command Terminal. It needs the page, the layer and what [`BranchPicker`] needs around it.
#[component]
pub fn CommandTerminalWindow(managed_window: Shared<ManagedWindow>, is_maximized: bool) -> Element {
    let page = use_command_terminal_page();
    let window_id = managed_window.id.clone();
    let slot = managed_window.anchor.clone();
    let manager = windows_of(&page).clone();
    let terminal = use_window_terminal(&page, &window_id, &slot);
    // It is ready too when its agent has drawn something.
    let ShownTerminal {
        session_id,
        is_ready: is_terminal_ready,
        is_resuming,
        is_stopping,
    } = use_shown_terminal(&page, &terminal);

    let (can_expand, is_expanded, is_focused, swap_target_ids) = use_store(manager.store(), {
        let window_id = window_id.clone();
        move |state| {
            let ids = window_ids_in_reading_order(state.tile_tree.as_ref()).into_iter();
            let is_grid = state.expanded_window_id.is_none();
            (
                state.windows.len() > 1,
                state.expanded_window_id.as_ref() == Some(&window_id),
                state.focused_window_id.as_ref() == Some(&window_id),
                ids.filter(|id| is_grid && *id != window_id)
                    .collect::<Vec<String>>(),
            )
        }
    });
    let project = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref()?;
        Some((
            project.id.clone(),
            project.path.clone(),
            project.default_agent.clone(),
        ))
    });
    let (project_id, raw_project_path, project_agent) = match project {
        Some((id, path, agent)) => (Some(id), Some(path), Some(agent)),
        None => (None, None, None),
    };
    let project_path =
        has_something(raw_project_path.as_ref()).map(|path| resolve_project_root(path).to_owned());
    let default_branch = use_store(page.configs.store(), |state| {
        default_branch_of(&state.config)
    });
    let shortcuts = use_store(&page.windows.board, |state| {
        runnable_shortcuts(&state.shortcuts)
    });
    let panes = use_side_panes(
        &page,
        project_id.as_deref(),
        project_path.clone(),
        &slot,
        session_id.as_deref(),
    );
    let link_browser = use_link_browser(&page, &terminal, project_id.as_deref(), &slot, &panes);

    let activity = use_store(page.sessions.store(), {
        let session_id = session_id.clone();
        move |state| state.session_activity.get(session_id.as_ref()?).copied()
    });
    let is_running = is_terminal_ready && session_id.is_some();
    let could_open_browser =
        is_focused && is_running && !panes.browser_open && !panes.browser_alive;
    use_effect_on(
        (
            could_open_browser,
            panes.owner_key.clone(),
            project_id.clone(),
        ),
        {
            let page = page.clone();
            move |(could_open, owner_key, project_id)| {
                let owner = owner_key.as_ref().zip(project_id.as_ref());
                let owner = owner.filter(|_| *could_open);
                owner.map(|(owner_key, project_id)| {
                    page.others.expect_browser(owner_key, project_id)
                })
            }
        },
    );
    let is_thinking = is_running && is_active(activity);
    let is_idle = is_running && requires_user_interaction(activity);
    let paired_branch = use_store(page.sessions.store(), {
        let key = project_id
            .as_ref()
            .map(|project_id| transient_key(project_id, &slot));
        move |state| {
            let entry = state.transient_sessions.get(key.as_ref()?)?;
            entry.branch.clone()
        }
    });
    // The branch stays while the terminal starts again.
    let last_branch = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    if has_something(paired_branch.as_ref()).is_some() {
        last_branch.replace(paired_branch.clone());
    }
    let branch = paired_branch.or_else(|| last_branch.borrow().clone());

    let rename = use_command_terminal_rename(session_id.as_deref(), &slot);
    let find_bar = use_followed(
        |changed| {
            let hears = page.find_bars.subscribe(move || changed());
            vec![Subscription::new(move || drop(hears))]
        },
        {
            let (find_bars, session_id) = (page.find_bars.clone(), session_id.clone());
            move || find_bars.state(session_id.as_deref())
        },
    );
    let mut shows_palette = use_signal(|| false);
    let mut branch_menu_open = use_signal(|| false);

    let calls = WindowCalls {
        toggle_changes: use_side_toggle(
            &page,
            &terminal,
            project_id.as_ref(),
            &slot,
            toggle_command_terminal_changes,
        ),
        toggle_browser: use_side_toggle(
            &page,
            &terminal,
            project_id.as_ref(),
            &slot,
            toggle_command_terminal_browser,
        ),
        toggle_shell: use_side_toggle(
            &page,
            &terminal,
            project_id.as_ref(),
            &slot,
            toggle_command_terminal_shell,
        ),
        open_folder: use_callback({
            let (page, project_path) = (page.clone(), project_path.clone());
            move |()| {
                if let Some(dir_path) = project_path.clone() {
                    drop(page.ask(OpenPath { dir_path }));
                }
            }
        }),
        change_branch: use_callback({
            let terminal = Rc::clone(&terminal);
            move |branch: String| terminal.change_branch(branch)
        }),
        run_shortcut: use_callback({
            let (page, project_path, branch) = (page.clone(), project_path.clone(), branch.clone());
            move |action: BoardConfigGetShortcutsResultItem| {
                run_command_terminal_shortcut(
                    &page,
                    &action.command,
                    project_path.as_deref(),
                    branch.as_deref(),
                );
            }
        }),
        stop: use_callback({
            let terminal = Rc::clone(&terminal);
            move |()| terminal.terminate()
        }),
        toggle_find: use_callback({
            let (page, session_id) = (page.clone(), session_id.clone());
            move |()| page.find_bars.toggle(session_id.as_deref())
        }),
    };
    let act = use_callback({
        let start_rename = rename.start_editing;
        move |action| match action {
            CommandTerminalWindowAction::Commands => shows_palette.set(true),
            CommandTerminalWindowAction::SwitchBranch => branch_menu_open.set(true),
            CommandTerminalWindowAction::ToggleChanges => calls.toggle_changes.call(()),
            CommandTerminalWindowAction::ToggleBrowser => calls.toggle_browser.call(()),
            CommandTerminalWindowAction::ToggleShell => calls.toggle_shell.call(()),
            CommandTerminalWindowAction::Rename => start_rename.call(()),
        }
    });
    use_window_actions(&page, &slot, act);
    let screens = use_hook(Screens::here);
    let on_key = |toggle: Callback<()>, enabled: bool| {
        let screens = screens.clone();
        let options = KeybindingOptions {
            enabled: enabled && is_focused && project_id.is_some(),
            capture: true,
            ..KeybindingOptions::default()
        };
        (
            move |_: &dyn InputEvent| {
                let _screens = screens.enter();
                toggle.call(());
            },
            options,
        )
    };
    let (press, options) = on_key(calls.toggle_browser, true);
    use_keybinding("commandTerminal.toggleBrowser", press, options);
    let (press, options) = on_key(calls.toggle_shell, project_path.is_some());
    use_keybinding("commandTerminal.toggleShell", press, options);

    let checkout = project_path
        .clone()
        .map(|project_path| CommandTerminalCheckout {
            slot: slot.clone(),
            project_id: project_id.clone(),
            project_path,
            base_branch: default_branch.clone(),
            session_id: session_id.clone(),
        });
    let CommandTerminalGit {
        changes_badge,
        changes_facts,
        menu_items: git_items,
        dialogs: git_dialogs,
    } = page.others.use_git_actions(checkout.clone());

    let parts = HeaderParts {
        header: use_element_ref(),
        leading: use_element_ref(),
        trailing: use_element_ref(),
        title: use_element_ref(),
        title_suffix: use_element_ref(),
        pills: use_element_ref(),
    };
    let pills = header_pills(find_bar.available, project_path.is_some(), &shortcuts);
    let hidden = page
        .others
        .use_header_pill_overflow(&parts, &pills, rename.editing);
    let kebab = use_element_ref();
    let split_container = use_element_ref();
    let split = page.others.use_task_split_resize(
        panes.owner_key.as_deref().unwrap_or_default(),
        &split_container,
    );
    let terminal_background = use_outside().terminal_colors().background;

    let toggle_expanded = use_callback({
        let (terminal, manager, window_id) =
            (Rc::clone(&terminal), manager.clone(), window_id.clone());
        move |()| {
            let expanded = (!is_expanded).then_some(window_id.as_str());
            terminal.change_layout(|| manager.set_expanded_window(expanded));
        }
    });
    let focus_terminal = use_callback({
        let window_id = window_id.clone();
        move |()| {
            let field =
                format!("[data-testid=\"window-frame-{window_id}\"] .xterm-helper-textarea");
            if let Some(field) = find(&field) {
                page::focus(&field);
            }
        }
    });
    let can_swap = !swap_target_ids.is_empty();
    let start_swap = {
        let (page, window_id) = (page.clone(), window_id.clone());
        let terminal_background = terminal_background.clone();
        move |event: PointerEvent| {
            let Some(event) = event.web().filter(|_| can_swap) else {
                return;
            };
            let target =
                page::target_node(&event).and_then(|node| node.dyn_into::<WebElement>().ok());
            let is_on_control =
                target.is_some_and(|target| matches!(target.closest(HEADER_CONTROLS), Ok(Some(_))));
            let Some(pointer) = Pointer::of(&event).filter(|_| !is_on_control) else {
                return;
            };
            let manager = manager.clone();
            let window_ids = [std::slice::from_ref(&window_id), &swap_target_ids].concat();
            start_command_terminal_swap_drag(
                &page,
                pointer,
                SwapDragOptions {
                    window_id: window_id.clone(),
                    window_ids,
                    swap: Rc::new(move |first, second| manager.swap_windows(first, second)),
                    terminal_background: terminal_background.clone(),
                },
            );
        }
    };

    let menu_actions = CommandTerminalMenuActions {
        onrename: rename.start_editing,
        rename_disabled_reason: rename.disabled_reason.clone(),
        project_path: project_path.clone(),
        onopenfolder: calls.open_folder,
        oncommands: use_callback(move |()| shows_palette.set(true)),
        prompt_session_id: session_id.clone().filter(|_| is_running),
        prompts_project_path: raw_project_path,
        onswitchbranch: use_callback(move |()| branch_menu_open.set(true)),
        changes_open: panes.changes_open,
        ontogglechanges: calls.toggle_changes,
        shell_open: panes.shell_open,
        ontoggleshell: calls.toggle_shell,
        browser_open: panes.browser_open,
        ontogglebrowser: calls.toggle_browser,
        browser_alive: panes.browser_alive,
        onclosebrowser: use_callback({
            let page = page.clone();
            let owner = panes.owner_key.clone().zip(project_id.clone());
            move |()| {
                if let Some((owner_key, project_id)) = &owner {
                    page.others.close_browser_for_task(owner_key, project_id);
                }
            }
        }),
        terminal_find: find_bar.available.then_some(TerminalFind {
            open: find_bar.open,
            ontoggle: calls.toggle_find,
        }),
        git: Some(git_items),
        shortcuts: shortcuts.clone(),
        onshortcut: calls.run_shortcut,
        stopping: is_stopping,
        onstop: calls.stop,
    };
    // Made in every drawing, though what they are for shows only now and then: each is one hook.
    let run_command = use_callback({
        let (page, session_id) = (page.clone(), session_id.clone());
        move |command: AgentCommand| {
            shows_palette.set(false);
            if let Some(session_id) = &session_id {
                let line = format!("{}\n", command.display_name);
                page.others.write_to_session(session_id, &line);
            }
        }
    });
    let close_palette = use_callback(move |()| shows_palette.set(false));
    let palette = shows_palette().then(|| {
        page.others.command_palette(CommandPalette {
            trigger: kebab.clone(),
            cwd: project_path.clone(),
            onselect: run_command,
            onclose: close_palette,
        })
    });

    let set_shell_mode = |mode: PaneViewMode| {
        let (page, terminal, slot) = (page.clone(), Rc::clone(&terminal), slot.clone());
        let project_id = project_id.clone();
        move |()| {
            terminal.change_layout(|| {
                if let Some(project_id) = &project_id {
                    let owner = ShellPaneOwner::CommandTerminal { slot: slot.clone() };
                    let entity_id = shell_pane_entity_id(project_id, &owner);
                    page.sessions
                        .set(|state| state.set_shell_view_mode(&entity_id, mode));
                }
            });
        }
    };
    let expand_shell = use_callback(set_shell_mode(PaneViewMode::Expanded));
    let collapse_shell = use_callback(set_shell_mode(PaneViewMode::Split));
    let is_shell_expanded = panes.is_shell_expanded();
    let shell = panes.shown_shell().cloned().map(|session_id| {
        page.others.shell_pane(CommandTerminalShell {
            session_id,
            mode: if is_shell_expanded {
                PaneViewMode::Expanded
            } else {
                PaneViewMode::Split
            },
            onexpand: expand_shell,
            oncollapse: collapse_shell,
            pop_out_params: project_id.is_some().then(|| panes.shell_params.clone()),
        })
    });
    let changes = checkout
        .zip(panes.changes_entity_id.clone())
        .filter(|_| panes.shows_changes())
        .map(|(checkout, entity_id)| {
            page.others.changes_panel(CommandTerminalChanges {
                entity_id,
                checkout,
            })
        });
    let browser_owner = panes.owner_key.clone().filter(|_| panes.shows_browser());
    let has_side_pane = panes.is_any_shown();
    let launch_label = if is_resuming {
        t!("Resuming conversation...")
    } else {
        t!("Starting Command Terminal...")
    };
    let context_bar = session_id.as_ref().map(|session_id| {
        page.others
            .context_bar(session_id, project_agent.as_deref())
    });
    let shown_branch = branch.unwrap_or_default();
    let (header, leading, trailing) = (parts.header, parts.leading, parts.trailing);
    let (kebab_place, container) = (kebab.clone(), split_container.clone());
    let grid = terminal.grid.clone();
    rsx! {
        div {
            class: "flex h-full w-full flex-col overflow-hidden",
            "data-testid": "command-terminal-window",
            "data-command-slot": slot.clone(),
            div {
                onmounted: move |event| header.keep(&event),
                class: if can_swap { "flex items-center gap-3 px-4 h-[54px] border-b border-edge flex-shrink-0 select-none min-w-0 cursor-grab active:cursor-grabbing" } else { "flex items-center gap-3 px-4 h-[54px] border-b border-edge flex-shrink-0 select-none min-w-0 " },
                onpointerdown: start_swap,
                "data-testid": "command-bar-header",
                div {
                    onmounted: move |event| leading.keep(&event),
                    class: "flex items-center flex-shrink-0",
                    StopButton {
                        is_thinking,
                        is_idle,
                        stopping: is_stopping,
                        onstop: calls.stop,
                    }
                }
                WindowName {
                    rename,
                    slot: slot.clone(),
                    has_session: session_id.is_some(),
                    title: parts.title,
                    pencil: parts.title_suffix,
                    onleave: focus_terminal,
                }
                HeaderPills {
                    hidden,
                    find_open: find_bar.available.then_some(find_bar.open),
                    panes: panes.clone(),
                    changes_facts,
                    changes_badge,
                    branch: shown_branch.clone(),
                    default_branch: default_branch.clone(),
                    shortcuts,
                    calls,
                    pills: parts.pills,
                }
                div {
                    onmounted: move |event| trailing.keep(&event),
                    class: "flex items-center gap-3 flex-shrink-0",
                    div {
                        onmounted: move |event| kebab_place.keep(&event),
                        class: "flex-shrink-0",
                        KebabMenu {
                            draw: move |close: Callback<()>| rsx! {
                                CommandTerminalMenuItems {
                                    onclose: close,
                                    test_id_prefix: "command-bar-kebab",
                                    actions: menu_actions.clone(),
                                }
                            },
                        }
                    }
                    // Opens from the menu when its button has no room.
                    BranchPicker {
                        value: shown_branch,
                        default_branch,
                        onchange: move |branch| calls.change_branch.call(branch),
                        hide_trigger: true,
                        open: branch_menu_open(),
                        onopenchange: move |open| branch_menu_open.set(open),
                        anchor: kebab,
                    }
                    if can_expand {
                        ExpandButton { is_expanded, ontoggle: toggle_expanded }
                    }
                }
                {palette}
            }
            div {
                onmounted: move |event| container.keep(&event),
                class: "relative flex flex-1 min-h-0",
                if !is_shell_expanded {
                    div {
                        class: if has_side_pane { "flex-shrink-0 flex-grow-0 relative min-w-0 overflow-hidden" } else { "flex-1 relative min-w-0 overflow-hidden" },
                        background_color: terminal_background,
                        flex_basis: has_side_pane.then(|| format!("{}%", split.ratio * 100.0)),
                        "data-testid": "command-bar-terminal-slot",
                        if session_id.is_none() {
                            LaunchOverlay { label: launch_label.clone() }
                        }
                        // One of a list, so that another session gets a pane of its own.
                        for session_id in session_id {
                            CommandTerminalPane {
                                key: "{session_id}",
                                session_id,
                                is_maximized,
                                ready: is_terminal_ready,
                                launch_label: launch_label.clone(),
                                grid: grid.clone(),
                                link_browser: link_browser.clone(),
                            }
                        }
                    }
                }
                if has_side_pane && !is_shell_expanded {
                    SplitDivider {
                        is_resizing: split.is_resizing,
                        onresizestart: split.onresizestart,
                    }
                }
                if let Some(owner_key) = browser_owner {
                    div {
                        class: if panes.browser_driving { "flex-1 min-h-0 min-w-0 overflow-hidden transition-colors border-l border-accent" } else { "flex-1 min-h-0 min-w-0 overflow-hidden transition-colors border-l border-edge" },
                        "data-testid": "command-bar-browser-slot",
                        BrowserPlace { owner_key }
                    }
                }
                if let Some(changes) = changes {
                    div { class: "flex-1 min-h-0 min-w-0 overflow-hidden border-l border-edge",
                        PanelErrorBoundary {
                            panel: "Changes panel".to_owned(),
                            message: t!("Failed to load the Changes panel"),
                            {changes}
                        }
                    }
                }
                if let Some(shell) = shell {
                    div {
                        class: if is_shell_expanded { "flex-1 min-h-0 min-w-0 overflow-hidden " } else { "flex-1 min-h-0 min-w-0 overflow-hidden border-l border-edge" },
                        "data-testid": "command-bar-shell-slot",
                        {shell}
                    }
                }
                if split.is_resizing {
                    div { class: "fixed inset-0 z-50 cursor-col-resize" }
                }
            }
            {context_bar}
            {git_dialogs}
        }
    }
}
