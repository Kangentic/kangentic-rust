//! The rail of the panel: the running terminals, and below them the ended conversations.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{language, t};
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::command_terminal::{
    COMMAND_RAIL_MAX_WIDTH_PX, COMMAND_RAIL_MIN_WIDTH_PX, command_terminal_history_name,
    command_terminal_title, normalize_command_terminal_name,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{ActivityReason, ActivityState, CommandTerminalHistoryEntry};
use kangentic_ui_board::activity::agent_wait::agent_activity_mark;
use kangentic_ui_board::card::task_card_view::{BrowserAliveGlobe, BrowserHost};
use kangentic_ui_common::controls::kebab_menu::{KebabMenuDivider, KebabMenuItem};
use kangentic_ui_common::dialogs::confirm_dialog::{ConfirmDialog, ConfirmVariant};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::marks::activity_mark::ActivityMark;
use kangentic_ui_common::overlays::context_menu_placement::Pointer as MenuPosition;
use kangentic_ui_common::page::{WebEvent, here, use_element_ref};
use kangentic_ui_common::{Portal, Tooltip};
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::ipc_error::ipc_failure_toast_fields_or;
use kangentic_ui_hooks::reactive::{Live, Whole, use_live, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{
    CIRCLE_PLAY, GLOBE, HISTORY, PANEL_LEFT_CLOSE, PANEL_LEFT_OPEN, PENCIL, SEARCH, TRASH_2, X,
};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};
use kangentic_ui_stores_board::sessions::{CommandTerminalWindowAction, transient_key};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{Rows, Shared, Subscription};
use kangentic_ui_utils_text::look::tooltip::tip_label;
use kangentic_ui_utils_text::page::TimerId;
use kangentic_window_api::messages::sessions::{
    RemoveCommandTerminalHistory, RenameCommandTerminalHistory,
};
use web_sys::HtmlElement;

use crate::command_terminal_browser::use_command_terminal_browser_crash;
use crate::command_terminal_page::{
    CommandTerminalPage, error_text, failure_toast, use_command_terminal_page,
};
use crate::history::earlier_rows::{RowKind, use_earlier_rows};
use crate::history::earlier_search::{EarlierMatch, MatchedRange};
use crate::history::use_command_terminal_history::use_command_terminal_history;
use crate::history::use_earlier_search::use_earlier_search;
use crate::panel::command_terminal_row_menu::CommandTerminalRowMenu;
use crate::panel::new_terminal_button::NewTerminalButton;
use crate::panel::use_command_terminal_rail::{ChangeLayout, use_command_terminal_rail};
use crate::panel::use_rail_terminal_menu_actions::{
    RailCommandTerminal, RailMenuHandlers, use_rail_terminal_menu_actions,
};
use crate::window::command_terminal_context_menu::CommandTerminalContextMenu;
use crate::window::command_terminal_name_field::CommandTerminalNameField;
use crate::window::stop_button_icon::StopButtonIcon;
use crate::window::use_command_terminal_rename::{
    CommandTerminalRename, use_command_terminal_rename,
};

/// The height of a row with the space below it.
const EARLIER_ROW_PITCH_PX: f64 = 46.0;
const EARLIER_HEADING_PX: f64 = 32.0;
const EARLIER_LINE_PX: f64 = 36.0;
const EARLIER_EMPTY_PX: f64 = 124.0;

const MINUTE_MS: f64 = 60.0 * 1000.0;
/// A conversation that ended longer ago shows its date.
const RECENT_MS: f64 = 2.0 * 24.0 * 60.0 * MINUTE_MS;

fn ended_label(ended_at: &str, now: f64) -> String {
    let time = LocalTime::at(now);
    // A date that is none is not recent.
    let ended = js::parse_date(ended_at, &time.zone);
    if ended.is_some_and(|ended| now - (ended as f64) < RECENT_MS) {
        time.format_time_ago(ended_at)
    } else {
        time.format_month_day(ended_at)
    }
}

/// Milliseconds since 1970.
#[expect(clippy::cast_precision_loss, reason = "a time of day fits")]
fn time_of_day(page: &CommandTerminalPage) -> f64 {
    page.window.now() as f64
}

/// The time, a minute at a time.
fn use_minute_clock(page: &CommandTerminalPage) -> f64 {
    let now = use_signal(|| time_of_day(page));
    use_effect_on((), {
        let page = page.clone();
        move |()| {
            let page = page.clone();
            let next = Rc::new(std::cell::Cell::new(None::<TimerId>));
            tick(&page, now, &next);
            Subscription::new(move || {
                if let Some(timer) = next.take() {
                    page.windows.timers.clear_timeout(timer);
                }
            })
        }
    });
    now()
}

fn tick(
    page: &CommandTerminalPage,
    mut now: Signal<f64>,
    next: &Rc<std::cell::Cell<Option<TimerId>>>,
) {
    let (again, waits) = (page.clone(), Rc::clone(next));
    let mut ring = here(move |()| {
        now.set(time_of_day(&again));
        tick(&again, now, &waits);
    });
    let timer = page
        .windows
        .timers
        .set_timeout(MINUTE_MS, Box::new(move || ring(())));
    next.set(Some(timer));
}

/// The place of the pointer, as a menu takes it.
fn menu_position(event: &MouseEvent) -> MenuPosition {
    event.prevent_default();
    let place = event.client_coordinates();
    MenuPosition {
        x: place.x,
        y: place.y,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RailTerminalState {
    Working,
    NeedsYou,
    Resting,
    Starting,
}

impl RailTerminalState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::NeedsYou => "needs-you",
            Self::Resting => "resting",
            Self::Starting => "starting",
        }
    }

    const fn tone_class(self) -> &'static str {
        match self {
            Self::Working => "text-active",
            Self::NeedsYou => "text-attention",
            Self::Resting | Self::Starting => "text-fg-muted",
        }
    }

    fn mark_label(self, name: &str) -> String {
        match self {
            Self::Working => t!("{name} (working)", name = name),
            Self::NeedsYou => t!("{name} (needs you)", name = name),
            Self::Resting => t!("{name} (resting)", name = name),
            Self::Starting => t!("{name} (starting)", name = name),
        }
    }
}

struct RailTerminal {
    session_id: Option<String>,
    rename: CommandTerminalRename,
    activity: Option<ActivityState>,
    activity_reason: Option<Shared<ActivityReason>>,
    state: RailTerminalState,
}

fn use_rail_terminal(project_id: Option<&str>, terminal: &RailCommandTerminal) -> RailTerminal {
    let page = use_command_terminal_page();
    let key = project_id.map(|project_id| transient_key(project_id, &terminal.slot));
    let session_id = use_store(page.sessions.store(), move |state| {
        let entry = state.transient_sessions.get(key.as_ref()?)?;
        Some(entry.session_id.clone())
    });
    let rename = use_command_terminal_rename(session_id.as_deref(), &terminal.slot);
    let (activity, activity_reason) = use_store(page.sessions.store(), {
        let session_id = session_id.clone();
        move |state| {
            let Some(id) = session_id.as_ref() else {
                return (None, None);
            };
            (
                state.session_activity.get(id).copied(),
                state.session_activity_reason.get(id).cloned(),
            )
        }
    });
    let state = if session_id.is_none() {
        RailTerminalState::Starting
    } else if is_active(activity) {
        RailTerminalState::Working
    } else if requires_user_interaction(activity) {
        RailTerminalState::NeedsYou
    } else {
        RailTerminalState::Resting
    };
    RailTerminal {
        session_id,
        rename,
        activity,
        activity_reason,
        state,
    }
}

/// A running terminal in the open rail.
#[component]
fn RunningRow(
    project_id: Option<String>,
    terminal: RailCommandTerminal,
    front: bool,
    onbringtofront: Callback<String>,
    onstop: Callback<RailCommandTerminal>,
) -> Element {
    let RailTerminal { rename, state, .. } = use_rail_terminal(project_id.as_deref(), &terminal);
    let mut stopping = use_signal(|| false);
    let mut menu = use_signal(|| None::<MenuPosition>);
    let name = rename.display_name.clone();
    let (is_thinking, is_idle) = (
        state == RailTerminalState::Working,
        state == RailTerminalState::NeedsYou,
    );
    let handle_stop = use_callback({
        let terminal = terminal.clone();
        move |()| {
            if !stopping() {
                stopping.set(true);
                onstop.call(terminal.clone());
            }
        }
    });
    let actions = use_rail_terminal_menu_actions(
        project_id.as_deref(),
        &terminal,
        RailMenuHandlers {
            onbringtofront,
            onstop: handle_stop,
            stopping: stopping(),
            onrename: rename.start_editing,
            rename_disabled_reason: rename.disabled_reason.clone(),
        },
    );
    let browser_crash = use_command_terminal_browser_crash(project_id.as_deref(), &terminal.slot);
    let stop_tone = if stopping() {
        "text-fg-muted"
    } else if is_thinking || is_idle {
        ""
    } else {
        "text-red-400"
    };
    let stop_name = t!("Stop {name}", name = name.as_str());
    let open_name = t!("Go to {name}", name = name.as_str());
    let shown_name = name.clone();
    let window_id = terminal.window_id.clone();
    rsx! {
        div {
            class: if front { "flex h-9 flex-shrink-0 items-center gap-2.5 rounded-md px-2 bg-surface-hover" } else { "flex h-9 flex-shrink-0 items-center gap-2.5 rounded-md px-2 hover:bg-surface-hover/50" },
            oncontextmenu: move |event| menu.set(Some(menu_position(&event))),
            "data-testid": "command-terminal-running-row",
            "data-command-slot": terminal.slot.clone(),
            "data-front": if front { "true" } else { "false" },
            Tooltip {
                label: t!("Ends the terminal, and Earlier keeps its conversation if it was used"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| handle_stop.call(()),
                        disabled: stopping(),
                        class: "inline-flex flex-shrink-0 items-center justify-center rounded-full disabled:cursor-not-allowed {stop_tone}",
                        "aria-label": stop_name.clone(),
                        "data-testid": "command-terminal-running-stop",
                        ..tip,
                        StopButtonIcon { is_thinking, is_idle, stopping: stopping() }
                    }
                },
            }
            if rename.editing {
                CommandTerminalNameField {
                    initial_name: name,
                    placeholder: command_terminal_title(Some(&terminal.slot)).in_language(language()),
                    oncommit: move |typed| rename.commit.call(typed),
                    oncancel: move |()| rename.cancel.call(()),
                    class: "text-[13px] leading-5",
                    test_id: "command-terminal-running-name-field",
                }
            } else {
                Tooltip {
                    label: name,
                    draw: move |tip: Vec<Attribute>| {
                        let window_id = window_id.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| onbringtofront.call(window_id.clone()),
                                class: "min-w-0 flex-1 truncate text-left text-[13px] text-fg",
                                "aria-label": open_name.clone(),
                                "aria-current": front.then_some("true"),
                                "data-testid": "command-terminal-running-expand",
                                ..tip,
                                {shown_name.clone()}
                            }
                        }
                    },
                }
            }
            if actions.browser_alive && !rename.editing {
                BrowserAliveGlobe {
                    test_id: "command-terminal-running-browser",
                    tip: t!("Browser running for the agent. Close it from the terminal's menu to free memory."),
                    crash: browser_crash,
                    host: BrowserHost::Terminal,
                }
            }
            if let Some(position) = menu() {
                CommandTerminalRowMenu {
                    position,
                    onclose: move |()| menu.set(None),
                    actions,
                }
            }
        }
    }
}

/// A running terminal in the folded rail.
#[component]
fn RunningMark(
    project_id: Option<String>,
    terminal: RailCommandTerminal,
    front: bool,
    onbringtofront: Callback<String>,
    onstop: Callback<RailCommandTerminal>,
) -> Element {
    let page = use_command_terminal_page();
    let RailTerminal {
        session_id,
        rename,
        activity,
        activity_reason,
        state,
    } = use_rail_terminal(project_id.as_deref(), &terminal);
    let mut stopping = use_signal(|| false);
    let mut menu = use_signal(|| None::<MenuPosition>);
    let label = state.mark_label(&rename.display_name);
    let mark = if session_id.is_none() {
        ActivityMarkName::AgentIdle
    } else {
        agent_activity_mark(activity, activity_reason.as_deref())
    };
    let handle_stop = use_callback({
        let terminal = terminal.clone();
        move |()| {
            if !stopping() {
                stopping.set(true);
                onstop.call(terminal.clone());
            }
        }
    });
    // There is no room for the field here, so the terminal's own window has it.
    let onrename = use_callback({
        let (project_id, terminal) = (project_id.clone(), terminal.clone());
        move |()| {
            let Some(project_id) = project_id.as_deref().filter(|id| !id.is_empty()) else {
                return;
            };
            onbringtofront.call(terminal.window_id.clone());
            page.sessions.set(|state| {
                state.request_command_terminal_window_action(
                    project_id,
                    &terminal.slot,
                    CommandTerminalWindowAction::Rename,
                );
            });
        }
    });
    let actions = use_rail_terminal_menu_actions(
        project_id.as_deref(),
        &terminal,
        RailMenuHandlers {
            onbringtofront,
            onstop: handle_stop,
            stopping: stopping(),
            onrename,
            rename_disabled_reason: rename.disabled_reason,
        },
    );
    let tone = state.tone_class();
    let ground = if front {
        "bg-surface-hover"
    } else {
        "hover:bg-surface-hover/50"
    };
    let browser_alive = actions.browser_alive;
    let name = label.clone();
    rsx! {
        Tooltip {
            label,
            draw: move |tip: Vec<Attribute>| {
                let window_id = terminal.window_id.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onbringtofront.call(window_id.clone()),
                        oncontextmenu: move |event| menu.set(Some(menu_position(&event))),
                        class: "relative inline-flex h-7 w-7 flex-shrink-0 items-center justify-center rounded transition-colors {tone} {ground}",
                        "aria-label": name.clone(),
                        "aria-current": front.then_some("true"),
                        "data-testid": "command-terminal-running-chip",
                        "data-command-slot": terminal.slot.clone(),
                        "data-activity": state.as_str(),
                        "data-front": if front { "true" } else { "false" },
                        ..tip,
                        ActivityMark { mark, size: 20.0 }
                        if browser_alive {
                            span {
                                class: "pointer-events-none absolute -bottom-0.5 -right-0.5 flex rounded-full bg-surface text-active",
                                "data-testid": "command-terminal-running-chip-browser",
                                Icon { icon: GLOBE, size: 10.0 }
                            }
                        }
                    }
                }
            },
        }
        if let Some(position) = menu() {
            CommandTerminalRowMenu {
                position,
                onclose: move |()| menu.set(None),
                actions,
            }
        }
    }
}

/// A text with the found part marked. The range counts UTF-16 units.
#[component]
fn Highlighted(text: String, range: MatchedRange) -> Element {
    let MatchedRange {
        match_start,
        match_end,
    } = range;
    if match_end <= match_start {
        return rsx! {
            {text}
        };
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let part = |from: usize, to: usize| {
        let (from, to) = (from.min(units.len()), to.min(units.len()));
        String::from_utf16_lossy(units.get(from..to).unwrap_or_default())
    };
    rsx! {
        {part(0, match_start)}
        mark { class: "rounded bg-amber-400/30 px-0.5 text-fg", {part(match_start, match_end)} }
        {part(match_end, units.len())}
    }
}

/// A name on its way to the main process. The name itself can be none.
type PendingLabel = Option<Option<String>>;

/// An ended conversation.
#[component]
fn EarlierRow(
    project_id: String,
    found: EarlierMatch,
    at_cap: bool,
    at_cap_reason: String,
    now: f64,
    editing: bool,
    oneditingchange: EventHandler<bool>,
    onresume: Callback<Shared<CommandTerminalHistoryEntry>>,
    onremove: EventHandler<Shared<CommandTerminalHistoryEntry>>,
) -> Element {
    let page = use_command_terminal_page();
    let EarlierMatch {
        entry,
        name_match,
        snippet,
    } = found;
    let mut menu = use_signal(|| None::<MenuPosition>);
    let pending = use_hook(Live::<PendingLabel>::default);
    if pending.get().0.as_ref() == Some(&entry.label) {
        pending.set(|pending| pending.0 = None);
    }
    let pending_label = use_live(&pending);
    let is_pending = pending_label.is_some();
    let label = pending_label.unwrap_or_else(|| entry.label.clone());
    let stored_name =
        command_terminal_history_name(label.as_deref(), entry.first_prompt.as_deref())
            .map(str::to_owned);
    let name = stored_name
        .clone()
        .unwrap_or_else(|| t!("Untitled conversation"));
    let ended = ended_label(&entry.ended_at, now);
    let name_element = use_element_ref();
    // Whether the row has no room for the whole name.
    let mut cut = use_signal(|| false);
    let measure_cut = {
        let name_element = name_element.clone();
        move || {
            // While the row is renamed its name is not on the page, and `cut` stays as it was.
            if let Some(name) = name_element.get().filter(|name| name.is_connected()) {
                let is_cut = name.scroll_width() > name.client_width();
                if *cut.peek() != is_cut {
                    cut.set(is_cut);
                }
            }
        }
    };
    let commit_name = {
        let (entry, stored_name, project_id) =
            (Shared::clone(&entry), stored_name.clone(), project_id);
        move |(value, _): (String, bool)| {
            oneditingchange.call(false);
            if js::trim(&value) == stored_name.as_deref().unwrap_or_default() {
                return;
            }
            let label = normalize_command_terminal_name(Some(&value), None, language());
            pending.set(|pending| pending.0 = Some(label.clone()));
            let renamed = page.ask(RenameCommandTerminalHistory {
                project_id: project_id.clone(),
                agent_session_id: entry.agent_session_id.clone(),
                name: label,
            });
            let (pending, toasts) = (pending.clone(), page.toasts.clone());
            drop(page.start(async move {
                let outcome = renamed.await;
                if !matches!(outcome, Ok(true)) {
                    pending.set(|Whole(pending)| *pending = None);
                }
                if let Err(error) = outcome {
                    toasts.add_toast(failure_toast(t!("Couldn't rename conversation"), &error));
                }
            }));
        }
    };
    let tip = tip_label(at_cap, Some(&at_cap_reason), cut().then_some(name.as_str())).to_owned();
    let look = if at_cap {
        "cursor-not-allowed opacity-40"
    } else {
        "hover:bg-surface-hover"
    };
    let ground = if menu().is_some() {
        "bg-surface-hover"
    } else {
        ""
    };
    let (measure_focused, resumed) = (measure_cut.clone(), Shared::clone(&entry));
    let row_entry = Shared::clone(&entry);
    let row_ended = ended.clone();
    rsx! {
        div {
            onpointerenter: {
                let mut measure = measure_cut;
                move |_| measure()
            },
            onfocusin: {
                let mut measure = measure_focused;
                move |_| measure()
            },
            oncontextmenu: move |event| {
                if !editing {
                    menu.set(Some(menu_position(&event)));
                }
            },
            if editing {
                div { class: "flex h-11 items-center gap-2.5 rounded-md bg-surface-hover/50 px-2",
                    Icon { icon: HISTORY, size: 16.0, class: "flex-shrink-0 text-fg-faint" }
                    span { class: "flex min-w-0 flex-1 flex-col",
                        span { class: "flex min-w-0",
                            CommandTerminalNameField {
                                initial_name: stored_name.unwrap_or_default(),
                                placeholder: entry.first_prompt.clone().unwrap_or_else(|| t!("Untitled conversation")),
                                oncommit: commit_name,
                                oncancel: move |()| oneditingchange.call(false),
                                class: "text-[13px] leading-5",
                                test_id: "command-terminal-earlier-name-field",
                            }
                        }
                        span { class: "text-xs text-fg-muted", {ended} }
                    }
                }
            } else {
                Tooltip {
                    label: tip,
                    draw: move |tip: Vec<Attribute>| {
                        let (name_element, entry) = (name_element.clone(), Shared::clone(&row_entry));
                        rsx! {
                            button {
                                r#type: "button",
                                "data-agent-session-id": entry.agent_session_id.clone(),
                                onclick: move |_| {
                                    if !at_cap {
                                        onresume.call(Shared::clone(&entry));
                                    }
                                },
                                "aria-disabled": if at_cap { "true" } else { "false" },
                                class: "flex h-11 w-full items-center gap-2.5 rounded-md px-2 text-left transition-colors {look} {ground}",
                                "aria-label": t!("Resume {name}", name = name.as_str()),
                                "data-testid": "command-terminal-earlier-row",
                                ..tip,
                                Icon { icon: HISTORY, size: 16.0, class: "flex-shrink-0 text-fg-faint" }
                                span { class: "flex min-w-0 flex-1 flex-col",
                                    span { class: "flex min-w-0 items-baseline gap-2",
                                        span {
                                            onmounted: move |event| name_element.keep(&event),
                                            class: "min-w-0 flex-1 truncate text-[13px] text-fg",
                                            if let Some(range) = name_match.filter(|_| !is_pending) {
                                                Highlighted { text: name.clone(), range }
                                            } else {
                                                {name.clone()}
                                            }
                                        }
                                        if snippet.is_some() {
                                            span { class: "flex-shrink-0 text-xs text-fg-muted", {row_ended.clone()} }
                                        }
                                    }
                                    if let Some(snippet) = snippet.clone() {
                                        span {
                                            class: "truncate text-xs text-fg-muted",
                                            "data-testid": "command-terminal-earlier-snippet",
                                            Highlighted { text: snippet.text, range: snippet.range }
                                        }
                                    } else {
                                        span { class: "text-xs text-fg-muted", {row_ended.clone()} }
                                    }
                                }
                            }
                        }
                    },
                }
            }
            if let Some(position) = menu() {
                CommandTerminalContextMenu {
                    position,
                    onclose: move |()| menu.set(None),
                    test_id: "command-terminal-earlier-menu",
                    KebabMenuItem {
                        icon: rsx! {
                            Icon { icon: CIRCLE_PLAY, size: 14.0 }
                        },
                        label: t!("Resume"),
                        onclick: move |_| {
                            menu.set(None);
                            onresume.call(Shared::clone(&resumed));
                        },
                        disabled: at_cap,
                        disabled_reason: at_cap.then(|| at_cap_reason.clone()),
                        test_id: "command-terminal-earlier-menu-resume",
                    }
                    KebabMenuItem {
                        icon: rsx! {
                            Icon { icon: PENCIL, size: 14.0 }
                        },
                        label: t!("Rename"),
                        onclick: move |_| {
                            menu.set(None);
                            oneditingchange.call(true);
                        },
                        test_id: "command-terminal-earlier-menu-rename",
                    }
                    KebabMenuDivider {}
                    KebabMenuItem {
                        icon: rsx! {
                            Icon { icon: TRASH_2, size: 14.0 }
                        },
                        label: t!("Remove"),
                        onclick: move |_| {
                            menu.set(None);
                            onremove.call(Shared::clone(&entry));
                        },
                        destructive: true,
                        test_id: "command-terminal-earlier-menu-remove",
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum EarlierItem {
    Row(EarlierMatch),
    ConversationsHeading,
    /// The text of the conversations is still searched.
    Status,
    /// The text is not in the index.
    Note,
    Empty,
}

impl EarlierItem {
    const fn estimated_height(&self) -> f64 {
        match self {
            Self::Row(_) => EARLIER_ROW_PITCH_PX,
            Self::ConversationsHeading => EARLIER_HEADING_PX,
            Self::Empty => EARLIER_EMPTY_PX,
            Self::Status | Self::Note => EARLIER_LINE_PX,
        }
    }
}

/// Takes a conversation out of the list for good. The list hears of it from the main process.
fn remove_conversation(
    page: &CommandTerminalPage,
    project_id: String,
    entry: &CommandTerminalHistoryEntry,
) {
    let removed = page.ask(RemoveCommandTerminalHistory {
        project_id,
        agent_session_id: entry.agent_session_id.clone(),
    });
    let toasts = page.toasts.clone();
    drop(page.start(async move {
        let (message, reported) = match removed.await {
            Ok(true) => return,
            Ok(false) => (t!("A terminal has this conversation open."), false),
            Err(error) => {
                let fields = ipc_failure_toast_fields_or(&error, Some(&error_text(&error)), None);
                (fields.message, fields.reported)
            }
        };
        toasts.add_toast(NewToast {
            reported,
            ..NewToast::timed(
                ToastVariant::Error,
                t!("Couldn't remove conversation"),
                message,
            )
        });
    }));
}

/// The ended conversations of one project, and the search in them.
#[component]
fn EarlierList(
    project_id: String,
    entries: Rows<CommandTerminalHistoryEntry>,
    at_cap: bool,
    at_cap_reason: String,
    onresume: Callback<Shared<CommandTerminalHistoryEntry>>,
) -> Element {
    let page = use_command_terminal_page();
    let now = use_minute_clock(&page);
    let mut search = use_signal(String::new);
    let mut removing = use_signal(|| None::<Shared<CommandTerminalHistoryEntry>>);
    let mut editing_key = use_signal(|| None::<String>);
    let found = use_earlier_search(Some(&project_id), &entries, &search.read());
    let query = js::trim(&search.read()).to_owned();
    let has_names = !found.name_matches.is_empty();

    let row = |key: String, found: EarlierMatch| (key, EarlierItem::Row(found));
    let mut items: Vec<(String, EarlierItem)> = Vec::new();
    for found in found.name_matches {
        items.push(row(found.entry.agent_session_id.clone(), found));
    }
    let has_text = !found.text_matches.is_empty();
    if has_text {
        items.push((
            "conversations-heading".to_owned(),
            EarlierItem::ConversationsHeading,
        ));
    }
    for found in found.text_matches {
        items.push(row(format!("text-{}", found.entry.agent_session_id), found));
    }
    if found.active && found.text_pending && !has_text {
        items.push(("status".to_owned(), EarlierItem::Status));
    }
    if found.active && !found.text_pending && items.is_empty() {
        items.push(("empty".to_owned(), EarlierItem::Empty));
    }
    if found.active && found.indexing_off {
        items.push(("note".to_owned(), EarlierItem::Note));
    }

    // The field of a row that is scrolled away keeps what was typed.
    let editing_index = editing_key
        .read()
        .as_ref()
        .and_then(|editing| items.iter().position(|(key, _)| key == editing));
    let kinds = items.iter().map(|(key, item)| RowKind {
        key: key.clone(),
        height: item.estimated_height(),
    });
    let (list, placed, total) = use_earlier_rows(kinds.collect(), editing_index);
    use_effect_on(query.clone(), {
        let list = list.clone();
        move |_| list.scroll_to_top()
    });

    let has_entries = !entries.is_empty();
    let has_heading = !found.active || has_names;
    let attach = list.clone();
    let rows = placed.into_iter().filter_map(|placed| {
        let (key, item) = items.get(placed.index)?.clone();
        let (list, index, start) = (list.clone(), placed.index, placed.start);
        let is_editing = editing_key.read().as_ref() == Some(&key);
        let row_key = key.clone();
        let drawn = match item {
            EarlierItem::Row(found) => rsx! {
                EarlierRow {
                    project_id: project_id.clone(),
                    found,
                    at_cap,
                    at_cap_reason: at_cap_reason.clone(),
                    now,
                    editing: is_editing,
                    oneditingchange: move |editing: bool| editing_key.set(editing.then(|| row_key.clone())),
                    onresume,
                    onremove: move |entry| removing.set(Some(entry)),
                }
            },
            EarlierItem::ConversationsHeading => rsx! {
                div {
                    class: "px-2 pt-3 pb-1 text-xs text-fg-muted",
                    "data-testid": "command-terminal-earlier-text-heading",
                    {t!("In conversations")}
                }
            },
            EarlierItem::Status => rsx! {
                div {
                    class: "px-2 py-2.5 text-xs text-fg-muted",
                    "data-testid": "command-terminal-earlier-searching",
                    {t!("Searching conversations...")}
                }
            },
            EarlierItem::Note => rsx! {
                div {
                    class: "px-2 py-2.5 text-xs text-fg-muted",
                    "data-testid": "command-terminal-earlier-indexing-off",
                    {t!("Indexing is off, so conversation text was not searched")}
                }
            },
            EarlierItem::Empty => rsx! {
                div { class: "p-6 text-center", "data-testid": "command-terminal-earlier-empty",
                    Icon { icon: SEARCH, size: 24.0, class: "mx-auto mb-2 text-fg-disabled" }
                    div { class: "text-sm text-fg-muted", {t!("No conversations match")} }
                    div { class: "mt-1 truncate text-xs text-fg-faint", {t!("\"{query}\"", query = query.as_str())} }
                }
            },
        };
        let is_row = matches!(items.get(index), Some((_, EarlierItem::Row(_))));
        Some(rsx! {
            div {
                key: "{key}",
                "data-index": index.to_string(),
                onmounted: move |event| list.mounted(index, &event),
                class: if is_row { "pb-0.5" } else { "" },
                position: "absolute",
                top: "0",
                left: "0",
                width: "100%",
                transform: "translateY({start}px)",
                {drawn}
            }
        })
    });
    rsx! {
        div { class: if has_entries { "flex flex-1 flex-col min-h-[124px]" } else { "flex flex-1 flex-col min-h-0" },
            if has_entries {
                div { class: "relative flex-shrink-0 pt-1",
                    Icon {
                        icon: SEARCH,
                        size: 14.0,
                        class: "pointer-events-none absolute top-[calc(50%+2px)] left-2.5 -translate-y-1/2 text-fg-disabled",
                    }
                    input {
                        r#type: "text",
                        value: search(),
                        oninput: move |event| search.set(event.value()),
                        onkeydown: move |event| {
                            if event.key() != Key::Escape {
                                return;
                            }
                            event.stop_propagation();
                            search.set(String::new());
                            if let Some(field) = event.web().and_then(|event| event_field(&event)) {
                                // Fails only for an element that is not in a page.
                                let _ = field.blur();
                            }
                        },
                        placeholder: t!("Search conversations..."),
                        "aria-label": t!("Search conversations"),
                        spellcheck: "false",
                        class: "h-8 w-full rounded-md border border-edge/50 bg-surface/50 pr-7 pl-7 text-xs text-fg placeholder-fg-muted outline-none transition-colors select-text focus:border-edge-input",
                        "data-testid": "command-terminal-earlier-search",
                    }
                    if !search.read().is_empty() {
                        Tooltip {
                            label: t!("Clear search"),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| search.set(String::new()),
                                    class: "absolute top-[calc(50%+2px)] right-2 -translate-y-1/2 text-fg-disabled transition-colors hover:text-fg-muted",
                                    "aria-label": t!("Clear search"),
                                    "data-testid": "command-terminal-earlier-search-clear",
                                    ..tip,
                                    Icon { icon: X, size: 14.0 }
                                }
                            },
                        }
                    }
                }
                if has_heading {
                    div {
                        class: "flex-shrink-0 px-2 pt-3 pb-1 text-xs text-fg-muted",
                        "data-testid": "command-terminal-earlier-heading",
                        {t!("Earlier")}
                    }
                }
            }
            div {
                onmounted: move |event| attach.attach(&event),
                class: "min-h-0 flex-1 overflow-y-auto",
                "data-testid": "command-terminal-earlier",
                div { height: if total == 0.0 { "0".to_owned() } else { format!("{total}px") }, position: "relative",
                    {rows}
                }
            }
            if let Some(entry) = removing() {
                Portal {
                    draw: move |portal: Vec<Attribute>| {
                        let (page, project_id, entry) = (page.clone(), project_id.clone(), Shared::clone(&entry));
                        rsx! {
                            div { display: "contents", ..portal,
                                ConfirmDialog {
                                    title: t!("Remove this conversation?"),
                                    message: t!("It leaves Earlier and can no longer be searched. The agent keeps its transcript."),
                                    confirm_label: t!("Remove"),
                                    variant: ConfirmVariant::Danger,
                                    test_id: "command-terminal-earlier-remove",
                                    onconfirm: move |_| {
                                        removing.set(None);
                                        remove_conversation(&page, project_id.clone(), &entry);
                                    },
                                    oncancel: move |()| removing.set(None),
                                }
                            }
                        }
                    },
                }
            }
        }
    }
}

/// The element that heard an event of its own.
fn event_field(event: &web_sys::Event) -> Option<HtmlElement> {
    use wasm_bindgen::JsCast;
    event.target()?.dyn_into().ok()
}

#[component]
pub fn CommandTerminalRail(
    project_id: Option<String>,
    /// Every slot has a terminal.
    at_cap: bool,
    terminals: Vec<RailCommandTerminal>,
    front_window_id: Option<String>,
    /// What the terminals beside the rail keep.
    terminals_min_width: f64,
    onnewterminal: Callback<()>,
    onresume: Callback<Shared<CommandTerminalHistoryEntry>>,
    onbringtofront: Callback<String>,
    onstop: Callback<RailCommandTerminal>,
    onlayoutchange: Callback<Box<dyn FnOnce()>>,
) -> Element {
    let history = use_command_terminal_history(project_id.as_deref());
    let rail_element = use_element_ref();
    let change_layout: ChangeLayout = use_hook(|| {
        let screens = Screens::here();
        Rc::new(move |change| {
            let _screen = screens.enter();
            onlayoutchange.call(change);
        })
    });
    let rail = use_command_terminal_rail(&rail_element, &change_layout, terminals_min_width);
    let at_cap_reason = t!("Stop one of the four to add another");
    let add_disabled_reason = at_cap.then(|| at_cap_reason.clone());
    let page = use_command_terminal_page();
    let approach = use_callback(move |()| page.ready_next_terminal());
    let handle_resume = use_callback(move |entry: Shared<CommandTerminalHistoryEntry>| {
        history.hide.call(entry.agent_session_id.clone());
        onresume.call(entry);
    });
    let folded = rail.collapsed;
    let toggle_label = if folded {
        t!("Show rail")
    } else {
        t!("Hide rail")
    };
    let toggle_tip = if folded {
        toggle_label.clone()
    } else {
        String::new()
    };
    let has_running = !terminals.is_empty();
    let toggle = rail.toggle;
    let on_edge_pointer_down = rail.on_edge_pointer_down;
    let is_front =
        |terminal: &RailCommandTerminal| Some(&terminal.window_id) == front_window_id.as_ref();
    let marks = terminals.iter().map(|terminal| {
        rsx! {
            div { key: "{terminal.window_id}", class: "flex h-9 items-center",
                RunningMark {
                    project_id: project_id.clone(),
                    terminal: terminal.clone(),
                    front: is_front(terminal),
                    onbringtofront,
                    onstop,
                }
            }
        }
    });
    let rows = terminals.iter().map(|terminal| {
        rsx! {
            RunningRow {
                key: "{terminal.window_id}",
                project_id: project_id.clone(),
                terminal: terminal.clone(),
                front: is_front(terminal),
                onbringtofront,
                onstop,
            }
        }
    });
    // In a list, so that another project gets a list of its own.
    let earlier = project_id
        .iter()
        .filter(|id| !id.is_empty())
        .map(|project_id| {
            rsx! {
                EarlierList {
                    key: "{project_id}",
                    project_id: project_id.clone(),
                    entries: history.entries.clone(),
                    at_cap,
                    at_cap_reason: at_cap_reason.clone(),
                    onresume: handle_resume,
                }
            }
        });
    rsx! {
        nav {
            onmounted: move |event| rail_element.keep(&event),
            "aria-label": t!("Command Terminals"),
            class: if folded { "relative flex flex-shrink-0 flex-col border-r border-edge py-2.5 select-none items-start pl-1" } else { "relative flex flex-shrink flex-col border-r border-edge py-2.5 select-none px-2" },
            width: "{rail.width}px",
            min_width: (!folded).then(|| format!("{}px", COMMAND_RAIL_MIN_WIDTH_PX.get())),
            "data-testid": "command-terminal-rail",
            "data-collapsed": if folded { "true" } else { "false" },
            if has_running {
                if folded {
                    div { class: "flex-shrink-0 pb-1",
                        div { class: "flex h-[38px] items-center",
                            NewTerminalButton {
                                onnewterminal: move |()| onnewterminal.call(()),
                                onapproach: approach,
                                disabled_reason: add_disabled_reason,
                                compact: true,
                            }
                        }
                    }
                } else {
                    div { class: "flex-shrink-0 pb-1",
                        NewTerminalButton {
                            onnewterminal: move |()| onnewterminal.call(()),
                            onapproach: approach,
                            disabled_reason: add_disabled_reason,
                        }
                    }
                }
            }
            if has_running && folded {
                div { class: "flex h-8 flex-shrink-0 items-center", "aria-hidden": "true",
                    div { class: "mx-1 h-px w-5 bg-edge" }
                }
                div { class: "flex flex-shrink-0 flex-col gap-0.5", "data-testid": "command-terminal-running",
                    {marks}
                }
            }
            if folded {
                div { class: "min-h-0 flex-1" }
            } else {
                div { class: "flex min-h-0 flex-1 flex-col overflow-y-auto", "data-testid": "command-terminal-rail-body",
                    if has_running {
                        div { class: "px-2 pt-3 pb-1 text-xs text-fg-muted", {t!("Running", context: "Agent status")} }
                        div { class: "flex flex-shrink-0 flex-col gap-0.5", "data-testid": "command-terminal-running",
                            {rows}
                        }
                        div { class: "mx-0 mt-2.5 mb-1 h-px flex-shrink-0 bg-edge", "aria-hidden": "true" }
                    }
                    {earlier}
                }
            }
            div { class: if folded { "flex-shrink-0 pt-1 " } else { "flex-shrink-0 pt-1 -mx-1" },
                Tooltip {
                    label: toggle_tip,
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| toggle.call(()),
                            class: if folded { "flex h-8 items-center gap-1.5 rounded-md border border-edge/60 px-1 text-xs font-medium text-fg-muted transition-colors hover:bg-surface-hover/40 hover:text-fg w-7" } else { "flex h-8 items-center gap-1.5 rounded-md border border-edge/60 px-1 text-xs font-medium text-fg-muted transition-colors hover:bg-surface-hover/40 hover:text-fg w-full" },
                            "aria-label": toggle_label.clone(),
                            "data-testid": "command-terminal-rail-toggle",
                            ..tip,
                            Icon {
                                icon: if folded { PANEL_LEFT_OPEN } else { PANEL_LEFT_CLOSE },
                                size: 18.0,
                                class: "flex-shrink-0",
                            }
                            if !folded {
                                span { class: "truncate", {t!("Hide", context: "Command Terminal rail fold button")} }
                            }
                        }
                    },
                }
            }
            div {
                role: "separator",
                "aria-orientation": "vertical",
                "aria-label": t!("Rail width"),
                "aria-valuemin": COMMAND_RAIL_MIN_WIDTH_PX.get().to_string(),
                "aria-valuemax": COMMAND_RAIL_MAX_WIDTH_PX.get().to_string(),
                "aria-valuenow": rail.width.to_string(),
                onpointerdown: move |event| on_edge_pointer_down.call(event),
                class: "group absolute inset-y-0 -right-[5px] z-10 w-2.5 cursor-col-resize select-none",
                "data-testid": "command-terminal-rail-edge",
                div {
                    class: if rail.resizing { "absolute inset-y-0 left-1/2 w-0.5 -translate-x-1/2 transition-colors bg-accent" } else { "absolute inset-y-0 left-1/2 w-0.5 -translate-x-1/2 transition-colors bg-transparent group-hover:bg-accent" },
                    "aria-hidden": "true",
                }
            }
        }
    }
}
