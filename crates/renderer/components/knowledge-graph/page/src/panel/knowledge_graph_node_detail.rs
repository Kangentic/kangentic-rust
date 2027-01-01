//! The selected conversation, on the right of the map: `KnowledgeGraphNodeDetail.tsx`.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::agent::humanize_model_id;
use kangentic_shared_domain::js::to_fixed;
use kangentic_shared_types::{KnowledgeGraphNode, Number};
use kangentic_ui_common::list_keys::unique_keys;
use kangentic_ui_common::overlays::tooltip::Tooltip;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{ARROW_LEFT, CHEVRON_RIGHT, COMPASS, MESSAGE_SQUARE_TEXT};
use kangentic_ui_kit::link::use_core;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::screen::{Life, use_effect_on};
use kangentic_ui_utils_text::look::tooltip::tip_label;

use crate::app::{KnowledgeGraphApp, use_knowledge_graph_app};
use crate::knowledge_graph_chat::open_knowledge_graph_conversation::{
    Conversation, open_knowledge_graph_conversation,
};
use crate::messages::TaskSummary;
use crate::panel::panel_row::PanelRow;

/// Where the way back goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnowledgeGraphDetailBackTarget {
    /// By its title.
    Conversation(String),
    /// One with no title.
    PreviousConversation,
    Chat,
}

fn back_text(target: Option<&KnowledgeGraphDetailBackTarget>) -> String {
    match target {
        None => t!("Back to where you were"),
        Some(KnowledgeGraphDetailBackTarget::Conversation(title)) => {
            t!("Back to {title}", title = title)
        }
        Some(KnowledgeGraphDetailBackTarget::PreviousConversation) => {
            t!("Back to the previous conversation")
        }
        Some(KnowledgeGraphDetailBackTarget::Chat) => t!("Back to the chat"),
    }
}

/// `value ? ... : null`: an empty text is none.
fn filled(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

/// Opens it over the map. `node_project_id` is the project it is of, when the map shows several.
pub fn open_conversation_for_node(
    app: &KnowledgeGraphApp,
    node: &KnowledgeGraphNode,
    node_project_id: Option<String>,
) {
    let Some(session_id) = filled(node.session_id.as_ref()) else {
        app.toasts.add_toast(NewToast::timed(
            ToastVariant::Info,
            t!("No session to open"),
            t!("This conversation has no session record."),
        ));
        return;
    };
    let shown = app
        .graph
        .store()
        .get()
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.project_id.clone());
    let conversation = Conversation {
        session_id,
        project_id: shown,
        turn_uuid: None,
        conversation_project_id: node_project_id,
    };
    open_knowledge_graph_conversation(&app.windows, conversation);
}

/// What the task did, asked for when its conversation is selected. An answer for an earlier one is dropped.
fn use_task_summary(task_id: Option<String>, node_project_id: Option<String>) -> Option<String> {
    let app = use_knowledge_graph_app();
    let core = use_core();
    let shown = use_store(app.graph.store(), |state| {
        state
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.project_id.clone())
    });
    let is_some_text = |text: &String| !text.is_empty();
    let asked = task_id
        .filter(is_some_text)
        .zip(node_project_id.or(shown).filter(is_some_text))
        .map(|(task_id, project_id)| TaskSummary {
            project_id,
            task_id,
        });
    let mut read = use_signal(|| None::<(TaskSummary, Option<String>)>);
    use_effect_on(asked.clone(), move |asked| {
        let asked = asked.clone()?;
        let life = Life::default();
        let current = life.clone();
        spawn(async move {
            // The core has reported a failure, and the panel shows no summary then.
            if let Ok(text) = core.request(&asked).await
                && !current.is_over()
            {
                read.set(Some((asked, text)));
            }
        });
        Some(life.end_on_drop())
    });
    let read = read.read();
    let (of, text) = read.as_ref()?;
    if Some(of) == asked.as_ref() {
        text.clone()
    } else {
        None
    }
}

const ACTION_CLASS: &str = "w-full flex items-center justify-center gap-1.5 rounded-md border border-edge bg-surface-raised px-3 py-2 text-xs font-medium text-fg hover:bg-surface-hover disabled:opacity-50 disabled:cursor-default transition-colors cursor-pointer";

/// A conversation close to the selected one.
#[derive(Debug, Clone, PartialEq)]
pub struct Neighbor {
    pub index: usize,
    pub node: KnowledgeGraphNode,
    pub similarity: f64,
}

/// `milliseconds ? ... : null`
fn numeric_date(moment: Option<Number>) -> Option<String> {
    let moment = moment.filter(|moment| *moment != 0.0 && !moment.get().is_nan())?;
    Some(LocalTime::now().format_numeric_date(moment.get()))
}

#[component]
fn NeighborRow(neighbor: Neighbor, onselect: EventHandler<usize>) -> Element {
    let Neighbor {
        index,
        node,
        similarity,
    } = neighbor;
    let title = node.title.unwrap_or_else(|| t!("Untitled conversation"));
    let date = numeric_date(node.last_activity_ms);
    let similarity = to_fixed(similarity, 4);
    rsx! {
        Tooltip {
            label: t!("Cosine similarity {similarity}", similarity = similarity),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| onselect.call(index),
                    class: "group flex w-full items-center gap-2 rounded-md border border-edge bg-surface-control px-2.5 py-2 text-left hover:border-fg-faint hover:bg-surface-hover cursor-pointer transition-colors",
                    "data-testid": "knowledge-graph-neighbor",
                    ..tip,
                    span { class: "min-w-0 flex-1",
                        span { class: "block truncate text-xs text-fg", {title.clone()} }
                        span { class: "mt-0.5 flex items-center gap-2 text-[11px] text-fg-muted",
                            if let Some(date) = date.clone() {
                                span { class: "tabular-nums", {date} }
                            }
                        }
                    }
                    Icon {
                        icon: CHEVRON_RIGHT,
                        size: 13.0,
                        "aria-hidden": "true",
                        class: "flex-shrink-0 text-fg-faint group-hover:text-fg-muted",
                    }
                }
            },
        }
    }
}

/// What is known of the conversation, a line each.
#[component]
fn Facts(node: KnowledgeGraphNode, region: Option<String>) -> Element {
    let model = filled(node.model.as_ref());
    rsx! {
        dl { class: "mt-2.5",
            if let Some(region) = region {
                PanelRow {
                    label: t!("Region"),
                    value: region,
                    hint: t!("The area of the map this conversation sits in, named by the terms that set its conversations apart from the rest of the index."),
                }
            }
            if let Some(agent) = filled(node.agent.as_ref()) {
                PanelRow { label: t!("Agent"), value: agent }
            }
            if let Some(model) = model {
                PanelRow {
                    label: t!("Model"),
                    value: humanize_model_id(&model).unwrap_or(model),
                }
            }
            if let Some(effort) = filled(node.effort.as_ref()) {
                PanelRow { label: t!("Effort"), value: effort }
            }
            PanelRow {
                label: t!("Indexed"),
                numeric: true,
                value: t!("{chunkCount, plural, other {# chunks}}", chunkCount = node.chunk_count.get()),
                hint: t!("Passages this conversation was split into for search. Longer conversations produce more."),
            }
            if let Some(date) = numeric_date(node.last_activity_ms) {
                PanelRow { label: t!("Last active"), value: date }
            }
        }
    }
}

#[component]
pub fn KnowledgeGraphNodeDetail(
    node: KnowledgeGraphNode,
    /// The name of the region it is in.
    #[props(!optional)]
    region: Option<String>,
    /// The closest first.
    neighbors: Vec<Neighbor>,
    onselectneighbor: EventHandler<usize>,
    /// Shows only this conversation and what it links to.
    onexplorefrom: Option<EventHandler<()>>,
    onback: Option<EventHandler<()>>,
    back_target: Option<KnowledgeGraphDetailBackTarget>,
    /// The project it is of, when the map shows several.
    node_project_id: Option<String>,
) -> Element {
    let app = use_knowledge_graph_app();
    let summary = use_task_summary(node.task_id.clone(), node_project_id.clone());
    let has_session = filled(node.session_id.as_ref()).is_some();
    let has_neighbors = !neighbors.is_empty();
    let (no_session, open_tip) = (
        t!("No session record for this conversation"),
        t!("Open the full transcript"),
    );
    let (no_links, explore_tip) = (
        t!("This conversation links to nothing else in the index"),
        t!("Narrow the map to this conversation and everything it links to"),
    );
    let opened = node.clone();
    let open =
        use_callback(move |()| open_conversation_for_node(&app, &opened, node_project_id.clone()));
    let keys = unique_keys(
        neighbors
            .iter()
            .map(|neighbor| neighbor.node.doc_key.as_str()),
    );
    rsx! {
        aside {
            class: "w-full h-full overflow-y-auto flex flex-col",
            "data-testid": "knowledge-graph-detail",
            div { class: "p-4 border-b border-edge",
                if let Some(onback) = onback {
                    button {
                        r#type: "button",
                        onclick: move |_| onback.call(()),
                        class: "mb-2 flex w-full items-center gap-1.5 rounded px-1 py-1 text-left text-[11px] text-fg-muted hover:bg-surface-hover hover:text-fg cursor-pointer",
                        "data-testid": "knowledge-graph-detail-back",
                        Icon {
                            icon: ARROW_LEFT,
                            size: 12.0,
                            class: "flex-shrink-0",
                            "aria-hidden": "true",
                        }
                        span { class: "truncate", {back_text(back_target.as_ref())} }
                    }
                }
                h2 {
                    class: "rounded-md border border-edge/60 bg-surface-control/60 px-2.5 py-2 text-[13px] font-semibold leading-snug text-fg",
                    "data-testid": "knowledge-graph-detail-title",
                    {node.title.clone().unwrap_or_else(|| t!("Untitled conversation"))}
                }
                if let Some(summary) = filled(summary.as_ref()) {
                    p {
                        class: "mx-0.5 mt-2 text-xs leading-[18px] text-fg-secondary",
                        "data-testid": "knowledge-graph-detail-summary",
                        {summary}
                    }
                }
                Facts { node, region }
                div { class: "mt-3 space-y-1.5",
                    Tooltip {
                        label: tip_label(!has_session, Some(&no_session), Some(&open_tip)),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| open.call(()),
                                disabled: !has_session,
                                class: ACTION_CLASS,
                                "data-testid": "knowledge-graph-open-conversation",
                                ..tip,
                                Icon { icon: MESSAGE_SQUARE_TEXT, size: 13.0 }
                                {t!("Open conversation")}
                            }
                        },
                    }
                    if let Some(onexplorefrom) = onexplorefrom {
                        Tooltip {
                            label: tip_label(!has_neighbors, Some(&no_links), Some(&explore_tip)),
                            draw: move |tip: Vec<Attribute>| rsx! {
                                button {
                                    r#type: "button",
                                    onclick: move |_| onexplorefrom.call(()),
                                    disabled: !has_neighbors,
                                    class: ACTION_CLASS,
                                    "data-testid": "knowledge-graph-explore-from",
                                    ..tip,
                                    Icon { icon: COMPASS, size: 13.0 }
                                    {t!("Explore from here")}
                                }
                            },
                        }
                    }
                }
            }
            if has_neighbors {
                div { class: "p-4",
                    h3 { class: "text-[11px] font-semibold uppercase tracking-wide text-fg-muted",
                        {t!("Closest conversations")}
                    }
                    ul { class: "mt-2 space-y-1.5",
                        for (key, neighbor) in keys.into_iter().zip(neighbors) {
                            li { key: "{key}",
                                NeighborRow { neighbor, onselect: onselectneighbor }
                            }
                        }
                    }
                }
            }
        }
    }
}
