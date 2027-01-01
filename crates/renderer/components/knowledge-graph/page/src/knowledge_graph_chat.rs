//! The chat a question moves into: `KnowledgeGraphChat.tsx`.
//!
//! Every answer looks the same: its text, with the tasks it names as marks, and then a row for each task. While it is
//! on its way it says what happens, and never only that something does.

pub mod knowledge_graph_chat_text;
pub mod open_knowledge_graph_conversation;

use std::collections::BTreeMap;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::KnowledgeGraphRelatedTask;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_UP, CHECK, SEARCH, SPARKLES, X};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::knowledge_graph::{ChatTurn, ChatTurnStatus};
use kangentic_ui_stores_board::screen::use_effect_on;

use crate::knowledge_graph_chat::knowledge_graph_chat_text::{
    KnowledgeGraphChatText, TasksByTicket, strip_protocol_line, ticket_ref,
};
use crate::panel::knowledge_graph_source_rows::KnowledgeGraphSourceRows;

#[component]
fn Avatar() -> Element {
    rsx! {
        span {
            class: "flex h-6 w-6 flex-shrink-0 items-center justify-center rounded-full bg-accent/15",
            "aria-hidden": "true",
            Icon { icon: SPARKLES, size: 13.0, class: "text-accent-fg" }
        }
    }
}

#[component]
fn Shimmer(width: &'static str) -> Element {
    rsx! {
        div { class: "h-2.5 rounded-full bg-surface-control animate-pulse-subtle", width }
    }
}

#[component]
fn Step(done: bool, children: Element) -> Element {
    rsx! {
        div { class: if done { "flex items-center gap-[7px] text-xs text-fg-muted" } else { "flex items-center gap-[7px] text-xs text-fg-secondary" },
            if done {
                Icon { icon: CHECK, size: 12.0, class: "flex-shrink-0", "aria-hidden": "true" }
            } else {
                Icon {
                    icon: SEARCH,
                    size: 12.0,
                    class: "flex-shrink-0 text-accent-fg",
                    "aria-hidden": "true",
                }
            }
            span { class: "min-w-0 truncate", {children} }
        }
    }
}

/// Every task a turn can name, by what the answer writes for it: those it is about, and the work it was given. The
/// tasks of the graph's own project have their number alone too.
#[must_use]
pub fn tasks_by_ticket(
    turn: &ChatTurn,
    home_project_id: Option<&str>,
) -> BTreeMap<String, KnowledgeGraphRelatedTask> {
    let mut named = BTreeMap::new();
    let mut bare = BTreeMap::new();
    for task in turn.related.iter().flatten().chain(&turn.rows) {
        if let Some(ticket) = ticket_ref(task).filter(|ticket| !ticket.is_empty()) {
            named.insert(ticket, task.clone());
        }
        if let Some(id) = task.display_id
            && task.project_id.as_deref() == home_project_id
        {
            bare.insert(format!("#{id}"), task.clone());
        }
    }
    for (ticket, task) in bare {
        named.entry(ticket).or_insert(task);
    }
    named
}

/// Whether a task can be opened in this window: a conversation, or the board.
///
/// Two are equal when they are the same one, so the caller makes another one only when the answers change. Then the
/// turns that stay as they are are not drawn again.
#[derive(Clone)]
pub struct CanOpenTask(Rc<dyn Fn(&KnowledgeGraphRelatedTask) -> bool>);

impl PartialEq for CanOpenTask {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<Answer: Fn(&KnowledgeGraphRelatedTask) -> bool + 'static> From<Answer> for CanOpenTask {
    fn from(answer: Answer) -> Self {
        Self(Rc::new(answer))
    }
}

/// The answer to one question. The turns above the one that grows stay as they are.
#[component]
fn AgentTurn(
    turn: Shared<ChatTurn>,
    is_latest: bool,
    agent_name: Option<String>,
    onretry: EventHandler<String>,
    onopentask: EventHandler<KnowledgeGraphRelatedTask>,
    can_open_task: CanOpenTask,
    onfocusturn: EventHandler<String>,
    home_project_id: Option<String>,
) -> Element {
    let prose = strip_protocol_line(&turn.text).to_owned();
    let id = turn.id.clone();
    if turn.status == ChatTurnStatus::Failed {
        // As the app wrote it.
        let reason = turn.reason.clone().unwrap_or_default();
        return rsx! {
            div {
                class: "flex items-start gap-2.5",
                "data-testid": "knowledge-graph-chat-turn-failed",
                Avatar {}
                div { class: "flex min-w-0 flex-1 flex-col gap-2.5 pt-[3px]",
                    div { class: "text-[13px] leading-[1.6] text-danger",
                        match agent_name.filter(|name| !name.is_empty()) {
                            Some(name) => t!("{agentName} didn't answer. {reason}", agentName = name, reason = reason),
                            None => t!("The agent didn't answer. {reason}", reason = reason),
                        }
                    }
                    if is_latest {
                        button {
                            r#type: "button",
                            onclick: move |_| onretry.call(id.clone()),
                            class: "self-start rounded-md border border-edge-input bg-surface-control px-[11px] py-1 text-xs text-fg hover:bg-surface-hover cursor-pointer",
                            "data-testid": "knowledge-graph-chat-retry",
                            {t!("Try again")}
                        }
                    }
                }
            }
        };
    }
    let is_in_flight = matches!(
        turn.status,
        ChatTurnStatus::Finding | ChatTurnStatus::Answering
    );
    let tasks: TasksByTicket = Rc::new(tasks_by_ticket(&turn, home_project_id.as_deref()));
    let can_open = move |task: KnowledgeGraphRelatedTask| can_open_task.0(&task);
    rsx! {
        div {
            class: "flex items-start gap-2.5",
            "data-testid": "knowledge-graph-chat-turn",
            Avatar {}
            div { class: "flex min-w-0 flex-1 flex-col gap-2.5 pt-[3px]",
                if is_in_flight && prose.is_empty() {
                    PendingTurn { turn: turn.clone() }
                } else {
                    KnowledgeGraphChatText {
                        text: prose,
                        tasks_by_ticket: tasks,
                        onopentask,
                        can_open_task: can_open.clone(),
                        home_project_id,
                    }
                }
                if turn.status == ChatTurnStatus::Done {
                    KnowledgeGraphSourceRows {
                        rows: Shared::new(turn.rows.clone()),
                        collapsed: !is_latest,
                        onopentask,
                        can_open_task: can_open,
                        onreveal: move |()| onfocusturn.call(id.clone()),
                    }
                }
            }
        }
    }
}

/// What happens before the first word of an answer.
#[component]
fn PendingTurn(turn: Shared<ChatTurn>) -> Element {
    let handed_count = turn.handed_count.get();
    let last = turn.searches.len().saturating_sub(1);
    rsx! {
        div {
            class: "flex flex-col gap-2",
            "data-testid": "knowledge-graph-chat-pending",
            if turn.status == ChatTurnStatus::Finding {
                div { class: "text-xs text-fg-muted", {t!("Finding related work")} }
            } else if turn.searches.is_empty() {
                div {
                    class: "text-xs text-fg-muted",
                    "data-testid": "knowledge-graph-chat-reading",
                    {t!("{handedCount, plural, one {Reading # related task} other {Reading # related tasks}}", handedCount = handed_count)}
                }
            } else {
                Step { done: true,
                    {t!("{handedCount, plural, one {Read # related task} other {Read # related tasks}}", handedCount = handed_count)}
                }
                for (index, search) in turn.searches.iter().enumerate() {
                    Step { key: "{index}:{search.query}", done: index < last,
                        {t!("Searching \"{query}\"", query = search.query.as_str())}
                    }
                }
            }
            Shimmer { width: "92%" }
            Shimmer { width: "64%" }
        }
    }
}

/// Follows the chat down as it grows, and not on every draw.
fn use_followed_down(thread: &[Shared<ChatTurn>]) -> ElementRef {
    let body = use_element_ref();
    let growth: Vec<(String, ChatTurnStatus, usize, usize)> = thread
        .iter()
        .map(|turn| {
            (
                turn.id.clone(),
                turn.status,
                turn.text.len(),
                turn.searches.len(),
            )
        })
        .collect();
    let followed = body.clone();
    use_effect_on(growth, move |_| {
        if let Some(body) = followed.get() {
            body.set_scroll_top(body.scroll_height());
        }
        None::<()>
    });
    body
}

#[component]
pub fn KnowledgeGraphChat(
    thread: Vec<Shared<ChatTurn>>,
    /// The agent that answers, when one is found.
    agent_name: Option<String>,
    /// `true` when the question went out.
    onask: Callback<String, bool>,
    onretry: EventHandler<String>,
    onend: EventHandler<()>,
    onopentask: EventHandler<KnowledgeGraphRelatedTask>,
    #[props(into)] can_open_task: CanOpenTask,
    /// Shows a turn's tasks on the map.
    onfocusturn: EventHandler<String>,
    home_project_id: Option<String>,
    /// The next question. The caller has it, because the chat goes away while a node's detail stands in its place.
    draft: String,
    ondraftchange: EventHandler<String>,
) -> Element {
    let body = use_followed_down(&thread);
    let is_busy = thread.iter().any(|turn| {
        matches!(
            turn.status,
            ChatTurnStatus::Finding | ChatTurnStatus::Answering
        )
    });
    let question = kangentic_shared_domain::js::trim(&draft).to_owned();
    let cannot_send = is_busy || question.is_empty();
    let latest = thread.len().saturating_sub(1);
    rsx! {
        div {
            class: "flex h-full flex-col overflow-hidden rounded-[10px] border border-edge bg-surface-raised/95 shadow-xl backdrop-blur-md",
            "data-testid": "knowledge-graph-chat",
            div { class: "flex items-center gap-2 border-b border-edge py-2.5 pl-3.5 pr-2.5",
                span {
                    class: "min-w-0 flex-1 truncate text-xs font-semibold text-fg",
                    "data-testid": "knowledge-graph-chat-title",
                    {t!("Chat")}
                }
                Tooltip {
                    label: t!("End the chat"),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        button {
                            r#type: "button",
                            onclick: move |_| onend.call(()),
                            "aria-label": t!("End the chat"),
                            class: "flex h-6 w-6 items-center justify-center rounded-md text-fg-muted hover:bg-surface-hover hover:text-fg cursor-pointer",
                            "data-testid": "knowledge-graph-chat-end",
                            ..tip,
                            Icon { icon: X, size: 14.0 }
                        }
                    },
                }
            }
            div {
                onmounted: move |event| body.keep(&event),
                class: "flex min-h-0 flex-1 flex-col gap-[18px] overflow-y-auto p-3.5",
                "data-testid": "knowledge-graph-chat-thread",
                for (index, turn) in thread.iter().enumerate() {
                    div { key: "{turn.id}", class: "flex flex-col gap-[18px]",
                        div {
                            class: "max-w-[86%] self-end select-text rounded-[14px] rounded-br-[4px] bg-surface-control px-3 py-2 text-[13px] leading-[1.45] text-fg",
                            "data-testid": "knowledge-graph-chat-question",
                            {turn.question.clone()}
                        }
                        AgentTurn {
                            turn: turn.clone(),
                            is_latest: index == latest,
                            agent_name: agent_name.clone(),
                            onretry,
                            onopentask,
                            can_open_task: can_open_task.clone(),
                            onfocusturn,
                            home_project_id: home_project_id.clone(),
                        }
                    }
                }
            }
            form {
                class: "mx-3 mb-3 mt-2 flex items-center gap-2 rounded-[10px] border border-edge-input bg-surface py-1.5 pl-3 pr-1.5",
                onsubmit: move |event| {
                    event.prevent_default();
                    // What did not go out stays, for when an agent is chosen.
                    if !cannot_send && onask.call(question.clone()) {
                        ondraftchange.call(String::new());
                    }
                },
                input {
                    value: draft,
                    oninput: move |event| ondraftchange.call(event.value()),
                    placeholder: t!("Ask a follow-up"),
                    "aria-label": t!("Ask a follow-up"),
                    class: "min-w-0 flex-1 bg-transparent text-[13px] text-fg placeholder:text-fg-muted outline-none",
                    "data-testid": "knowledge-graph-chat-input",
                }
                button {
                    r#type: "submit",
                    "aria-label": t!("Send"),
                    disabled: cannot_send,
                    class: "flex h-7 w-7 flex-shrink-0 items-center justify-center rounded-[7px] bg-accent text-accent-on hover:bg-accent-emphasis disabled:bg-surface-control disabled:text-fg-muted cursor-pointer disabled:cursor-default",
                    "data-testid": "knowledge-graph-chat-send",
                    Icon { icon: ARROW_UP, size: 14.0, stroke_width: 2.2 }
                }
            }
        }
    }
}
