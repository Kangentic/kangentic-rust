//! The Browser pane beside a Command Terminal, and its place beside the Changes and the Shell pane.

pub mod command_terminal_browser_host;

use std::cell::RefCell;

use indexmap::IndexSet;
use kangentic_shared_domain::browser::{
    command_terminal_browser_owner, is_command_terminal_browser_owner,
    parse_command_terminal_browser_owner,
};
use kangentic_shared_domain::sessions::find_live_command_terminal_session;
use kangentic_shared_types::{
    BrowserCrashKind, CommandTerminalBrowserState, PopOutDescriptor, PopOutProjectParams,
    PopOutTaskParams, ShellPaneOwner,
};
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_hooks::tasks::task_split_ratio::{DEFAULT_SPLIT_RATIO, clamp_split_ratio};
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::sessions::{
    BrowserOpenOptions, SessionField, command_terminal_changes_entity_id, select_shell_pane_open,
    shell_pane_entity_id,
};
use kangentic_ui_stores_board::{Running, SessionState, Subscription};
use kangentic_ui_utils_board::browser::agent_pane_open::{BrowserPanes, apply_agent_pane_open};
use kangentic_window_api::messages::browser::{
    GetCommandTerminalState, OnPaneCloseRequest, OnPaneOpenRequest, SetCommandTerminalState,
};

use web_sys::Event;

use crate::command_terminal_page::{CommandTerminalPage, use_command_terminal_page};

/// The event that says a window has a place for its Browser pane now, or has none any more.
pub const COMMAND_TERMINAL_BROWSER_SLOT_EVENT: &str = "kangentic:command-terminal-browser-slot";

/// The element of a window where its Browser pane goes.
pub const COMMAND_TERMINAL_BROWSER_SLOT_ATTRIBUTE: &str = "data-command-terminal-browser-slot";

/// Has the panes look for their places again.
pub fn announce_command_terminal_browser_slot() {
    if let (Some(window), Ok(event)) = (
        page::window(),
        Event::new(COMMAND_TERMINAL_BROWSER_SLOT_EVENT),
    ) {
        // Fails only for an event that is on its way already.
        let _ = window.dispatch_event(&event);
    }
}

/// Whether the project's panel is in a window of its own.
#[must_use]
pub fn is_command_terminal_panel_detached(page: &CommandTerminalPage, project_id: &str) -> bool {
    let panel = PopOutDescriptor::CommandTerminal(PopOutProjectParams {
        project_id: project_id.to_owned(),
        project_name: String::new(),
        focus_session_id: None,
    });
    page.windows.pop_outs.get().is_open(&panel)
}

fn shell_owner(slot: &str) -> ShellPaneOwner {
    ShellPaneOwner::CommandTerminal {
        slot: slot.to_owned(),
    }
}

/// What can be beside a terminal. Only one of them is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Browser,
    Changes,
    Shell,
}

fn toggle_command_terminal_side(
    page: &CommandTerminalPage,
    project_id: &str,
    slot: &str,
    side: Side,
) {
    let sessions = &page.sessions;
    let owner_key = command_terminal_browser_owner(project_id, slot);
    let changes_id = command_terminal_changes_entity_id(project_id, slot);
    let shell = shell_owner(slot);
    let shell_id = shell_pane_entity_id(project_id, &shell);
    let state = sessions.get();
    let browser_open = state.browser_open_tasks.contains(&owner_key);
    let changes_open = state.changes_open_tasks.contains(&changes_id);
    let shell_open = select_shell_pane_open(&state, Some(project_id), &shell);
    let close_shell = || {
        sessions.set(|state| state.set_shell_open(&shell_id, false));
    };
    let is_open = match side {
        Side::Browser => browser_open,
        Side::Changes => changes_open,
        Side::Shell => shell_open,
    };
    if !is_open {
        if side != Side::Browser && browser_open {
            sessions.toggle_browser_open(&owner_key);
        }
        if side != Side::Changes && changes_open {
            sessions.toggle_changes_open(&changes_id);
        }
        if side != Side::Shell && shell_open {
            close_shell();
        }
    }
    match side {
        Side::Browser => sessions.toggle_browser_open(&owner_key),
        Side::Changes => sessions.toggle_changes_open(&changes_id),
        Side::Shell if shell_open => close_shell(),
        Side::Shell => drop(sessions.show_shell(project_id, &shell)),
    }
}

/// Closes the Browser pane of a terminal that did not start. One that runs in the slot keeps its own.
pub fn drop_browser_of_failed_start(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    if find_live_command_terminal_session(&page.sessions.get().sessions, project_id, slot).is_some()
    {
        return;
    }
    let owner_key = command_terminal_browser_owner(project_id, slot);
    set_browser_open(page, &owner_key, false);
}

fn set_browser_open(page: &CommandTerminalPage, owner_key: &str, open: bool) {
    page.sessions
        .set_browser_open(owner_key, open, &BrowserOpenOptions::default());
}

pub fn toggle_command_terminal_browser(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    toggle_command_terminal_side(page, project_id, slot, Side::Browser);
}

/// Opens the Browser pane in place of the Changes or the Shell pane.
pub fn show_command_terminal_browser(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    let owner_key = command_terminal_browser_owner(project_id, slot);
    let changes_id = command_terminal_changes_entity_id(project_id, slot);
    let state = page.sessions.get();
    if state.browser_open_tasks.contains(&owner_key) {
        return;
    }
    if state.changes_open_tasks.contains(&changes_id) {
        page.sessions.toggle_changes_open(&changes_id);
    }
    let shell_id = shell_pane_entity_id(project_id, &shell_owner(slot));
    page.sessions
        .set(|state| state.set_shell_open(&shell_id, false));
    set_browser_open(page, &owner_key, true);
}

pub fn toggle_command_terminal_changes(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    toggle_command_terminal_side(page, project_id, slot, Side::Changes);
}

pub fn toggle_command_terminal_shell(page: &CommandTerminalPage, project_id: &str, slot: &str) {
    toggle_command_terminal_side(page, project_id, slot, Side::Shell);
}

/// Opens the Browser pane a terminal had before the restart, once for each terminal. What a person did meanwhile
/// stays.
pub fn hydrate_command_terminal_browser(
    page: &CommandTerminalPage,
    project_id: &str,
    slot: &str,
) -> Running<()> {
    let owner_key = command_terminal_browser_owner(project_id, slot);
    let is_first = page
        .memory
        .hydrated_owners
        .borrow_mut()
        .insert(owner_key.clone());
    let saved = is_first.then(|| {
        page.ask(GetCommandTerminalState {
            project_id: project_id.to_owned(),
            slot: slot.to_owned(),
        })
    });
    let page_after = page.clone();
    page.start(async move {
        let Some(saved) = saved else {
            return;
        };
        let (Ok(Some(saved)), page) = (saved.await, page_after) else {
            return;
        };
        let state = page.sessions.get();
        if let Some(ratio) = saved.ratio
            && !state.divider_ratio.contains_key(&owner_key)
        {
            let ratio = clamp_split_ratio(ratio.get());
            page.sessions.set_divider_ratio(&owner_key, ratio.into());
        }
        let is_known = state.browser_open_tasks.contains(&owner_key)
            || state.browser_held_tasks.contains(&owner_key);
        if saved.open && !is_known {
            set_browser_open(&page, &owner_key, true);
        }
    })
}

/// The panes that opened, closed or got another width between two states.
fn changed_owners(state: &SessionState, previous: &SessionState) -> IndexSet<String> {
    let (open, was_open) = (&state.browser_open_tasks, &previous.browser_open_tasks);
    let ratios = state.divider_ratio.iter();
    let moved = ratios.filter(|(key, ratio)| previous.divider_ratio.get(*key) != Some(ratio));
    open.iter()
        .filter(|key| !was_open.contains(*key))
        .chain(was_open.iter().filter(|key| !open.contains(*key)))
        .chain(moved.map(|(key, _)| key))
        .cloned()
        .collect()
}

/// Has the main process keep how each running terminal's Browser pane stands.
fn subscribe_command_terminal_browser_saves(page: &CommandTerminalPage) -> Subscription {
    let previous = RefCell::new(page.sessions.get());
    let saves = page.clone();
    page.sessions.store().subscribe(move |state, changed| {
        let previous = previous.replace(saves.sessions.get());
        let is_about_panes = |field: &SessionField| {
            matches!(
                field,
                SessionField::BrowserOpenTasks | SessionField::DividerRatio
            )
        };
        // A window that closes takes its panes along, and that is no choice of the person.
        if !changed.iter().any(is_about_panes) || saves.windows.closing.is_closing() {
            return;
        }
        for owner_key in changed_owners(state, &previous) {
            let Some(owner) = parse_command_terminal_browser_owner(&owner_key) else {
                continue;
            };
            if find_live_command_terminal_session(&state.sessions, owner.project_id, owner.slot)
                .is_none()
            {
                continue;
            }
            let ratio = state.divider_ratio.get(&owner_key).copied();
            drop(saves.ask(SetCommandTerminalState {
                project_id: owner.project_id.to_owned(),
                slot: owner.slot.to_owned(),
                state: CommandTerminalBrowserState {
                    open: state.browser_open_tasks.contains(&owner_key),
                    ratio: Some(ratio.unwrap_or(DEFAULT_SPLIT_RATIO.into())),
                },
            }));
        }
    })
}

/// Whether the terminal's browser has a page, seen or not.
#[must_use]
pub fn use_command_terminal_browser_alive(project_id: Option<&str>, slot: &str) -> bool {
    let page = use_command_terminal_page();
    let owner_key = project_id.map(|project_id| command_terminal_browser_owner(project_id, slot));
    let pop_out = project_id
        .zip(owner_key.clone())
        .map(|(project_id, task_id)| {
            PopOutDescriptor::Browser(PopOutTaskParams {
                task_id,
                project_id: project_id.to_owned(),
            })
        });
    let in_store = use_store(page.sessions.store(), move |state| {
        owner_key.as_ref().is_some_and(|owner_key| {
            state.browser_guest_tasks.contains_key(owner_key)
                || state.browser_offscreen_tasks.contains(owner_key)
        })
    });
    let popped_out = use_store(&page.windows.pop_outs, move |state| {
        pop_out.as_ref().is_some_and(|window| state.is_open(window))
    });
    in_store || popped_out
}

/// How the page of the terminal's browser crashed, when it did.
#[must_use]
pub fn use_command_terminal_browser_crash(
    project_id: Option<&str>,
    slot: &str,
) -> Option<BrowserCrashKind> {
    let page = use_command_terminal_page();
    let owner_key = project_id.map(|project_id| command_terminal_browser_owner(project_id, slot));
    use_store(page.sessions.store(), move |state| {
        let owner_key = owner_key.as_ref()?;
        state.browser_crashed_tasks.get(owner_key).copied()
    })
}

/// The panes, as an agent opens them.
struct Panes<'page>(&'page CommandTerminalPage);

impl BrowserPanes for Panes<'_> {
    fn is_browser_open(&self, owner_key: &str) -> bool {
        self.0.sessions.get().browser_open_tasks.contains(owner_key)
    }

    fn set_browser_open(&self, owner_key: &str, open: bool, hold: bool) {
        let options = BrowserOpenOptions {
            hold,
            project_id: None,
        };
        self.0.sessions.set_browser_open(owner_key, open, &options);
    }
}

/// Opens and closes the panes agents ask for, and has the main process keep how they stand. The window of a
/// detached panel hears only of its own project, and the main window leaves that project to it.
#[must_use = "dropping it ends the bridge"]
pub fn start_command_terminal_browser_bridge(
    page: &CommandTerminalPage,
    scope_project_id: Option<&str>,
) -> [Subscription; 3] {
    let scope = scope_project_id.map(str::to_owned);
    let is_elsewhere =
        move |project_id: &str| scope.as_deref().is_some_and(|scope| scope != project_id);
    let opens = page.hear({
        let (page, is_elsewhere) = (page.clone(), is_elsewhere.clone());
        let is_main_window = scope_project_id.is_none();
        move |asked: OnPaneOpenRequest| {
            if !is_command_terminal_browser_owner(&asked.task_id)
                || is_elsewhere(&asked.project_id)
                || (is_main_window && is_command_terminal_panel_detached(&page, &asked.project_id))
            {
                return;
            }
            apply_agent_pane_open(&asked.task_id, asked.purpose, &Panes(&page));
            page.sessions
                .set(|state| state.refresh_browser_url(&asked.task_id));
        }
    });
    let closes = page.hear({
        let page = page.clone();
        move |asked: OnPaneCloseRequest| {
            if is_elsewhere(&asked.project_id) || page.windows.closing.is_closing() {
                return;
            }
            let ours = asked.task_ids.iter();
            for owner_key in ours.filter(|owner_key| is_command_terminal_browser_owner(owner_key)) {
                set_browser_open(&page, owner_key, false);
            }
        }
    });
    [
        opens,
        closes,
        subscribe_command_terminal_browser_saves(page),
    ]
}

/// [`start_command_terminal_browser_bridge`] for as long as the component is there.
pub fn use_command_terminal_browser_bridge(scope_project_id: Option<&str>) {
    let page = use_command_terminal_page();
    use_effect_on(scope_project_id.map(str::to_owned), move |scope| {
        start_command_terminal_browser_bridge(&page, scope.as_deref())
    });
}
