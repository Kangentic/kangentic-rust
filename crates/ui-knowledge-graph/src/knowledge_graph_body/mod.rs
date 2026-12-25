//! The map, the panels on it, and what stands there while there is no map: `KnowledgeGraphBody.tsx`.
//!
//! Both windows that can show the graph show this. The map fills all of it, and the panels lie on the map.

mod choices;
mod lit;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::core::schedule_update;
use dioxus::prelude::*;
use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::t;
use kangentic_shared_content::retrieval::answer_agent::{
    AgentJob, agent_job_choice, answer_setup_gap, code_index_on, resolve_answer_agent,
};
use kangentic_shared_types::{KnowledgeGraphNode, KnowledgeGraphRelatedTask};
use kangentic_ui_common::page::{after_this, use_element_ref};
use kangentic_ui_common::tooltip::Tooltip;
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BRAIN, COMPASS, CORNER_DOWN_LEFT, SPARKLES, X};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::knowledge_graph::{
    AskOptions, ChatTurn, ChatTurnStatus, GraphSnapshot, KnowledgeGraphField,
};
use kangentic_ui_stores_board::screen::{Life, Screens, use_effect_on};
use kangentic_ui_windows::context::RevealTask;

pub use choices::{MapChoices, MapOffers, facet_availability};
pub use lit::{Asked, conversation_for, explore_indices, facet_indices, highlighted, region_entries, whole};

use crate::active_clustering::resolve_clustering;
use crate::answer_focus::answer_focus_indices;
use crate::app::{KnowledgeGraphApp, use_knowledge_graph_app};
use crate::knowledge_graph_canvas::KnowledgeGraphCanvas;
use crate::knowledge_graph_chat::KnowledgeGraphChat;
use crate::knowledge_graph_controls::{DisplayProps, KnowledgeGraphControls};
use crate::knowledge_graph_no_map::{KnowledgeGraphNoMap, NoMapMode};
use crate::knowledge_graph_node_detail::{
    KnowledgeGraphDetailBackTarget, KnowledgeGraphNodeDetail, Neighbor, open_conversation_for_node,
};
use crate::knowledge_graph_projects_picker::KnowledgeGraphProjectsPicker;
use crate::knowledge_graph_reading_notice::{CenteredNotice, KnowledgeGraphReadingNotice};
use crate::open_knowledge_graph_conversation::{Conversation, open_knowledge_graph_conversation};
use crate::use_chrome_insets::use_chrome_insets;
use crate::use_graph_view::{GraphView, use_graph_view};
use crate::use_knowledge_graph_scene::CameraMemory;

/// How many close conversations the panel names.
const DETAIL_NEIGHBOR_COUNT: usize = 6;

/// What the chosen agent is, and what is missing before it can answer: the rule the core follows too.
#[derive(Debug, Clone, PartialEq)]
struct Answering {
    has_gap: bool,
    agent_name: Option<String>,
    /// Whether a question can reach the code.
    reads_code: bool,
}

fn use_answering(app: &KnowledgeGraphApp) -> Answering {
    use_store(app.configs.store(), |state| {
        let config = state.config.knowledge_graph.as_ref();
        let choice = agent_job_choice(config, AgentJob::Answer);
        let agents = &state.agent_list;
        Answering {
            has_gap: answer_setup_gap(agents, choice.agent, choice.model, true).is_some(),
            agent_name: resolve_answer_agent(agents, choice.agent, true)
                .map(|agent| agent.display_name.clone()),
            reads_code: code_index_on(config),
        }
    })
}

/// The choices, healed before each drawing. A change draws again.
#[derive(Clone)]
struct Choosing {
    choices: Rc<RefCell<MapChoices>>,
    redraw: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl PartialEq for Choosing {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.choices, &other.choices)
    }
}

impl Choosing {
    fn change(&self, change: impl FnOnce(&mut MapChoices)) {
        change(&mut self.choices.borrow_mut());
        (self.redraw)();
    }

    fn get(&self) -> MapChoices {
        self.choices.borrow().clone()
    }
}

/// What the map is lit by, each part kept until what it is made of changes.
#[derive(Clone, PartialEq)]
struct Lights {
    /// What the filters leave.
    left: Option<Shared<IndexSet<usize>>>,
    explored: Option<Shared<IndexSet<usize>>>,
    strengths: Option<Shared<IndexMap<usize, f64>>>,
    ringed: Option<Shared<IndexSet<usize>>>,
    highlighted: Option<Shared<IndexSet<usize>>>,
    /// Where the camera goes: to the tasks an answer is about, and not to all around them.
    focus: Option<Shared<Vec<usize>>>,
    framing: Option<Shared<Vec<usize>>>,
}

/// The map being shown, with what it offers.
#[derive(Clone, PartialEq)]
struct Map {
    snapshot: Option<Shared<GraphSnapshot>>,
    offers: Shared<MapOffers>,
    now_ms: f64,
}

impl Map {
    fn nodes(&self) -> &[KnowledgeGraphNode] {
        let projection = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.projection.as_ref());
        projection.map_or(&[], |projection| &projection.nodes)
    }

    fn conversation_for(&self, task: &KnowledgeGraphRelatedTask) -> Option<String> {
        conversation_for(task, self.nodes(), &self.offers.index_by_doc_key)
    }
}

fn use_lights(map: &Map, choices: &MapChoices, turn: Option<&Shared<ChatTurn>>) -> Lights {
    let filtered_by = (map.clone(), choices.facets.clone(), choices.granularity);
    let left = use_memo_with(filtered_by, |(map, facets, granularity)| {
        let projection = map.snapshot.as_ref()?.projection.as_ref()?;
        let clustering = resolve_clustering(&projection.clusterings, *granularity);
        facet_indices(&projection.nodes, facets, clustering, map.now_ms).map(Shared::new)
    });
    let framing = use_memo_with(left.clone(), |left| {
        let left = left.as_ref()?;
        Some(Shared::new(left.iter().copied().collect::<Vec<_>>()))
    });
    let explored = use_memo_with(
        (map.snapshot.clone(), choices.explore_from),
        |(snapshot, from)| {
            let projection = snapshot.as_ref()?.projection.as_ref()?;
            Some(Shared::new(explore_indices(projection, (*from)?)))
        },
    );
    // A piece of an answer makes another turn, and the same question of it.
    let asked = use_memo_with(turn.cloned(), |turn| turn.as_ref().map(|turn| Asked::of(turn)));
    let (strengths, ringed) = use_memo_with((asked.clone(), map.offers.clone()), |(asked, offers)| {
        let places = &offers.index_by_doc_key;
        let asked = asked.as_ref();
        (
            asked.and_then(|asked| asked.strengths(places)).map(Shared::new),
            asked.and_then(|asked| asked.ringed(places)).map(Shared::new),
        )
    });
    let of = (explored.clone(), strengths.clone(), ringed.clone(), left.clone());
    let highlighted = use_memo_with(of, |(explored, strengths, ringed, left)| {
        highlighted(
            explored.as_deref(),
            strengths.as_deref(),
            ringed.as_deref(),
            left.as_deref(),
        )
        .map(Shared::new)
    });
    let of = (asked, explored.is_some(), map.offers.clone(), left.clone());
    let focus = use_memo_with(of, |(asked, is_exploring, offers, left)| {
        let asked = asked
            .as_ref()
            .filter(|asked| asked.status == ChatTurnStatus::Done && !is_exploring)?;
        answer_focus_indices(
            asked.rows.iter().map(|row| &row.doc_keys),
            |key| offers.index_by_doc_key.get(key).copied(),
            left.as_deref(),
        )
        .map(Shared::new)
    });
    Lights {
        left,
        explored,
        strengths,
        ringed,
        highlighted,
        focus,
        framing,
    }
}

/// Asks what Quick Find left for the graph to ask, once, and once no other question is being answered.
fn use_queued_question(app: &KnowledgeGraphApp, ask: Callback<String, bool>) {
    let graph = app.graph.clone();
    use_effect_on((), move |()| {
        let screens = Screens::here();
        let ask_queued = {
            let graph = graph.clone();
            Rc::new(move || {
                let state = graph.get();
                let is_busy = state
                    .thread
                    .iter()
                    .any(|turn| matches!(turn.status, ChatTurnStatus::Finding | ChatTurnStatus::Answering));
                // One that is still answering takes no other, so this one waits.
                if state.queued_question.is_none() || is_busy {
                    return;
                }
                if let Some(question) = graph.take_queued_question().filter(|text| !text.is_empty()) {
                    let _screens = screens.enter();
                    ask.call(question);
                }
            })
        };
        // Most often it was left before this was there.
        let life = Life::default();
        let first = (life.clone(), Rc::clone(&ask_queued));
        after_this(move || {
            let (life, ask_queued) = first;
            if !life.is_over() {
                ask_queued();
            }
        });
        let changes = graph.store().subscribe(move |state, changed| {
            let is_new = changed.contains(&KnowledgeGraphField::QueuedQuestion)
                || changed.contains(&KnowledgeGraphField::Thread);
            if state.queued_question.is_some() && is_new {
                ask_queued();
            }
        });
        (life.end_on_drop(), changes)
    });
}

#[component]
pub fn KnowledgeGraphBody(
    /// Where a question goes before an agent is chosen. Not there in a window with no settings.
    onchooseansweragent: Option<EventHandler<()>>,
    /// How a task with no conversation is shown. Not there in a window with no board.
    onrevealtask: Option<EventHandler<RevealTask>>,
    /// The way of the Index panel to the settings. Not there in a window with none.
    onopensettings: Option<EventHandler<()>>,
) -> Element {
    let app = use_knowledge_graph_app();
    let graph = app.graph.clone();
    let view = use_graph_view(&graph);
    let projection = view
        .snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.projection.clone());
    let loaded = use_store(graph.store(), |state| state.loaded);
    let project_id = use_store(graph.store(), |state| state.project_id.clone());
    let thread = use_store(graph.store(), |state| state.thread.clone());
    let focused_turn_id = use_store(graph.store(), |state| state.focused_turn_id.clone());
    let follow_up_draft = use_store(graph.store(), |state| state.follow_up_draft.clone());
    // It outlives the canvas, so that the next map starts where this one was left.
    let camera_memory: CameraMemory = use_hook(Rc::default);
    let answering = use_answering(&app);
    let mut shows_setup_hint = use_signal(|| false);
    let mut show_edges = use_signal(|| true);
    let mut show_labels = use_signal(|| true);
    let mut show_titles = use_signal(|| true);
    // The windows of time are days wide, so one look at the clock is enough.
    let now_ms = use_hook(|| LocalTime::now().now);

    let picked = thread
        .iter()
        .find(|turn| focused_turn_id.as_ref() == Some(&turn.id));
    let active_turn = picked.or_else(|| thread.last()).cloned();
    let turn_id = active_turn.as_ref().map(|turn| turn.id.clone());
    let offers = use_memo_with(projection.clone(), |projection| {
        Shared::new(MapOffers::of(projection.as_deref(), now_ms))
    });
    let choosing = use_hook(|| Choosing {
        choices: Rc::new(RefCell::new(MapChoices::new(turn_id.as_deref(), &projection))),
        redraw: schedule_update(),
    });
    choosing
        .choices
        .borrow_mut()
        .heal(turn_id.as_deref(), &projection, &offers);
    let choices = choosing.get();
    let map = Map {
        snapshot: view.snapshot.clone(),
        offers: offers.clone(),
        now_ms,
    };
    let lights = use_lights(&map, &choices, active_turn.as_ref());

    let is_chat_open = !thread.is_empty();
    let surface = use_element_ref();
    // What brings a panel or takes it away.
    let insets = use_chrome_insets(&surface, format!("{}:{is_chat_open}", choices.selected.is_some()));

    // Another map can have other conversations, and then a mark that opened nothing may open something.
    let reveals = onrevealtask.is_some();
    let can_open_task = use_memo_with((map.clone(), reveals), |(map, reveals)| {
        let (map, reveals) = (map.clone(), *reveals);
        Callback::new(move |task: KnowledgeGraphRelatedTask| {
            map.conversation_for(&task).is_some() || (task.task_id.is_some() && reveals)
        })
    });
    let open_task = {
        let (app, map, view, project_id) = (app.clone(), map.clone(), view.clone(), project_id.clone());
        use_callback(move |task: KnowledgeGraphRelatedTask| {
            open_task(&app, &map, &view, project_id.clone(), task, onrevealtask);
        })
    };
    let options = {
        let (map, left, granularity) = (map.clone(), lights.left.clone(), choices.granularity);
        move || AskOptions {
            granularity: Some(granularity.to_string()),
            scope_doc_keys: left.as_ref().map(|left| {
                let keys = left.iter().filter_map(|index| map.nodes().get(*index));
                keys.map(|node| node.doc_key.clone())
                    .filter(|key| !key.is_empty())
                    .collect()
            }),
        }
    };
    let has_gap = answering.has_gap;
    let ask = {
        let (graph, options) = (graph.clone(), options.clone());
        use_callback(move |question: String| {
            if kangentic_shared_domain::js::trim(&question).is_empty() {
                return false;
            }
            // Nothing is guessed. The question stays typed for when an agent is chosen.
            if has_gap {
                match onchooseansweragent {
                    Some(choose) => choose.call(()),
                    None => shows_setup_hint.set(true),
                }
                return false;
            }
            drop(graph.ask_question(&question, options()));
            true
        })
    };
    let retry = {
        let graph = graph.clone();
        use_callback(move |turn_id: String| drop(graph.retry_turn(&turn_id, options())))
    };
    let focus_turn = {
        let graph = graph.clone();
        use_callback(move |turn_id: String| {
            drop(graph.set(|state| state.focused_turn_id = Some(turn_id)));
        })
    };
    use_queued_question(&app, ask);
    let picker = projects_picker(&app, &view);

    if !loaded {
        return rsx! {
            KnowledgeGraphReadingNotice {}
        };
    }
    let Some(snapshot) = view.snapshot.clone() else {
        return rsx! {
            CenteredNotice {
                icon: rsx! {
                    Icon { icon: BRAIN, size: 22.0 }
                },
                title: t!("No project open"),
                body: t!("Open a project to see what its conversation index has learned."),
            }
        };
    };
    let is_supported = app.computer.knowledge_graph_supported();
    let projection = projection.filter(|_| is_supported && snapshot.semantic_available);
    let Some(projection) = projection else {
        let mode = match (is_supported, snapshot.semantic_available) {
            // Nothing here will ever make a map, whatever the snapshot has.
            (false, _) => NoMapMode::Unsupported,
            (true, true) => NoMapMode::Pending,
            (true, false) => NoMapMode::Off,
        };
        return rsx! {
            // Another project's card is another one, so that its bar does not move there from this one's.
            for project_id in [snapshot.project_id.clone()] {
                KnowledgeGraphNoMap {
                    key: "{project_id}",
                    mode,
                    building: snapshot.building,
                    build_progress: snapshot.build_progress,
                    index: snapshot.index.clone(),
                    projects_picker: picker.clone(),
                    onopensettings,
                }
            }
        };
    };

    let clustering = resolve_clustering(&projection.clusterings, choices.granularity);
    let project_names = view.region_project_names.as_ref();
    let project_names = project_names.and_then(|names| names.get(&choices.granularity));
    let regions = region_entries(clustering, &projection.nodes, project_names);
    let explored = choices.explore_from.and_then(|index| projection.nodes.get(index));
    let selected = choices
        .selected
        .and_then(|index| Some((index, projection.nodes.get(index)?.clone())));
    let node_project_ids = view.node_project_ids.clone();
    let project_of = move |index: usize| {
        node_project_ids
            .as_ref()
            .and_then(|owners| owners.get(index).cloned())
    };
    let is_exploring = lights.explored.is_some();
    // The canvas looks them up and does not go through them.
    let strengths = use_strengths(lights.strengths.filter(|_| !is_exploring));
    let ringed = use_ringed(lights.ringed.filter(|_| !is_exploring));
    let activate = {
        let (app, projection, project_of) = (app.clone(), projection.clone(), project_of.clone());
        move |index: usize| {
            if let Some(node) = projection.nodes.get(index) {
                open_conversation_for_node(&app, node, project_of(index));
            }
        }
    };
    let on = |change: fn(&mut MapChoices, Option<usize>)| {
        let choosing = choosing.clone();
        move |index| choosing.change(|choices| change(choices, index))
    };
    rsx! {
        div {
            onmounted: move |event| surface.keep(&event),
            class: "relative flex-1 min-h-0",
            "data-testid": "knowledge-graph-body",
            KnowledgeGraphCanvas {
                chrome_insets: insets,
                granularity: choices.granularity,
                projection: projection.clone(),
                highlighted: lights.highlighted,
                strengths,
                ringed,
                focus_indices: lights.focus,
                islands: view.islands.clone(),
                world_extent: view.world_extent.get(),
                camera_memory,
                camera_memory_key: project_id.clone(),
                framing_indices: lights.framing,
                selected_index: choices.selected,
                onselect: on(MapChoices::select),
                reset_keeps_selection: is_chat_open,
                onactivate: activate,
                show_edges: show_edges(),
                show_labels: show_labels(),
                show_titles: show_titles(),
                color_mode: choices.color_mode,
            }
            div {
                "data-graph-chrome": "top",
                class: "absolute left-1/2 top-4 z-10 w-[35rem] max-w-[calc(100%-30rem)] -translate-x-1/2",
                if !is_chat_open {
                    QuestionBox { answering: answering.clone(), onask: ask, shows_setup_hint }
                }
                if shows_setup_hint() && has_gap {
                    div {
                        class: "mt-1.5 rounded-md border border-edge bg-surface-raised/85 px-2 py-1 text-xs text-fg-muted backdrop-blur",
                        "data-testid": "knowledge-graph-setup-hint",
                        {t!("Choose an agent and model in Settings > Knowledge Graph, in the main window.")}
                    }
                }
                if let Some(node) = explored {
                    ExploreChip {
                        title: node.title.clone(),
                        onclear: {
                            let clear = on(|choices, _| choices.explore_from = None);
                            move |()| clear(None)
                        },
                    }
                }
            }
            // As high as the map, so that the cards know how much room they have. A click beside them goes to the map.
            div {
                "data-graph-chrome": "left",
                class: "pointer-events-none absolute bottom-3 left-3 top-3 z-10 flex flex-col",
                KnowledgeGraphControls {
                    display: DisplayProps {
                        color_mode: choices.color_mode,
                        oncolormodechange: {
                            let choosing = choosing.clone();
                            EventHandler::new(move |mode| {
                                choosing.change(|choices| choices.color_mode = mode);
                            })
                        },
                        available_color_modes: offers.color_modes.clone(),
                        show_labels: show_labels(),
                        onshowlabelschange: EventHandler::new(move |shows| show_labels.set(shows)),
                        show_titles: show_titles(),
                        onshowtitleschange: EventHandler::new(move |shows| show_titles.set(shows)),
                        show_edges: show_edges(),
                        onshowedgeschange: EventHandler::new(move |shows| show_edges.set(shows)),
                    },
                    facets: choices.facets.clone(),
                    onfacetschange: {
                        let choosing = choosing.clone();
                        move |facets| choosing.change(|choices| choices.facets = facets)
                    },
                    facet_availability: offers.facets.clone(),
                    regions,
                    granularity: choices.granularity,
                    available_granularities: offers.granularities.clone(),
                    ongranularitychange: {
                        let choosing = choosing.clone();
                        move |granularity| choosing.change(|choices| choices.granularity = granularity)
                    },
                    coverage: snapshot.coverage.clone(),
                    index: snapshot.index.clone(),
                    semantic_available: snapshot.semantic_available,
                    edge_count: projection.edges.len(),
                    projects_picker: picker,
                    onopensettings,
                }
            }
            if let Some((index, node)) = selected {
                div {
                    "data-graph-chrome": "right",
                    class: "overlay-inspector-in absolute bottom-3 right-3 top-3 z-10 w-[26rem]",
                    div { class: "h-full overflow-hidden rounded-lg border border-edge bg-surface-raised/85 shadow-xl backdrop-blur-md",
                        KnowledgeGraphNodeDetail {
                            region: clustering
                                .regions
                                .iter()
                                .find(|region| region.id == clustering.region_of(&node))
                                .map(|region| region.label.clone()),
                            node,
                            neighbors: neighbors_of(&projection, index),
                            onselectneighbor: {
                                let choosing = choosing.clone();
                                move |index| choosing.change(|choices| choices.follow_neighbor(index))
                            },
                            onexplorefrom: {
                                let explore = on(|choices, index| choices.explore_from = index);
                                move |()| explore(Some(index))
                            },
                            onback: (!choices.detail_trail.is_empty() || is_chat_open)
                                .then(|| {
                                    let choosing = choosing.clone();
                                    EventHandler::new(move |()| {
                                        choosing
                                            .change(|choices| {
                                                if choices.detail_trail.is_empty() {
                                                    choices.select(None);
                                                } else {
                                                    choices.go_back();
                                                }
                                            });
                                    })
                                }),
                            back_target: back_target(&choices, &projection.nodes, is_chat_open),
                            node_project_id: project_of(index),
                        }
                    }
                }
            } else if is_chat_open {
                div {
                    "data-graph-chrome": "right",
                    class: "overlay-inspector-in absolute bottom-3 right-3 top-3 z-10 w-[25.25rem]",
                    KnowledgeGraphChat {
                        thread: thread.to_vec(),
                        agent_name: answering.agent_name,
                        onask: ask,
                        onretry: retry,
                        onend: {
                            let graph = graph.clone();
                            move |()| graph.end_chat()
                        },
                        onopentask: open_task,
                        can_open_task,
                        onfocusturn: focus_turn,
                        home_project_id: project_id,
                        draft: follow_up_draft,
                        ondraftchange: move |text| {
                            drop(graph.set(|state| state.follow_up_draft = text));
                        },
                    }
                }
            }
        }
    }
}

fn use_strengths(strengths: Option<Shared<IndexMap<usize, f64>>>) -> Option<Shared<HashMap<usize, f64>>> {
    use_memo_with(strengths, |strengths| {
        let strengths = strengths.as_ref()?.iter();
        Some(Shared::new(
            strengths.map(|(index, lit)| (*index, *lit)).collect(),
        ))
    })
}

fn use_ringed(ringed: Option<Shared<IndexSet<usize>>>) -> Option<Shared<HashSet<usize>>> {
    use_memo_with(ringed, |ringed| {
        Some(Shared::new(ringed.as_ref()?.iter().copied().collect()))
    })
}

/// Where the way back leads: to the conversation this one was reached from, or to the chat it stands in front of.
fn back_target(
    choices: &MapChoices,
    nodes: &[KnowledgeGraphNode],
    is_chat_open: bool,
) -> Option<KnowledgeGraphDetailBackTarget> {
    if let Some(before) = choices.detail_trail.last() {
        let title = nodes.get(*before).and_then(|node| node.title.clone());
        return Some(title.map_or(
            KnowledgeGraphDetailBackTarget::PreviousConversation,
            KnowledgeGraphDetailBackTarget::Conversation,
        ));
    }
    is_chat_open.then_some(KnowledgeGraphDetailBackTarget::Chat)
}

/// The closest conversations: the projection's own, and not the links that are drawn, of which many are left out.
fn neighbors_of(
    projection: &kangentic_shared_types::KnowledgeGraphProjection,
    index: usize,
) -> Vec<Neighbor> {
    let entries = projection.node_neighbors.get(index).into_iter().flatten();
    entries
        .filter_map(|entry| {
            let index = whole(entry.index);
            Some(Neighbor {
                index,
                node: projection.nodes.get(index)?.clone(),
                similarity: entry.similarity.get(),
            })
        })
        .take(DETAIL_NEIGHBOR_COUNT)
        .collect()
}

/// Opens the conversation of a task that a row or a mark names, at the passage the answer used. A task with none opens
/// on the board.
fn open_task(
    app: &KnowledgeGraphApp,
    map: &Map,
    view: &GraphView,
    project_id: Option<String>,
    task: KnowledgeGraphRelatedTask,
    onrevealtask: Option<EventHandler<RevealTask>>,
) {
    let Some(session_id) = map.conversation_for(&task) else {
        let task_id = task.task_id.filter(|id| !id.is_empty());
        if let Some((task_id, reveal)) = task_id.zip(onrevealtask) {
            reveal.call(RevealTask {
                task_id,
                project_id: task.project_id,
            });
        }
        return;
    };
    // The project of a conversation, when the map is of several. The last node of a session counts.
    let owner = || {
        let owners = view.node_project_ids.as_ref()?;
        let place = map
            .nodes()
            .iter()
            .rposition(|node| node.session_id.as_ref() == Some(&session_id))?;
        owners.get(place).cloned()
    };
    let passage = task.passage.filter(|passage| passage.session_id == session_id);
    let conversation = Conversation {
        project_id,
        turn_uuid: passage.and_then(|passage| passage.turn_uuid),
        conversation_project_id: task.project_id.or_else(owner),
        session_id,
    };
    open_knowledge_graph_conversation(&app.windows, conversation);
}

/// The projects of the map, once they are read. One alone shows too: it says what the map is of.
fn projects_picker(app: &KnowledgeGraphApp, view: &GraphView) -> Option<Element> {
    let graph = app.graph.clone();
    let (projects, scope, open_project_id) = use_store(graph.store(), |state| {
        (
            state.projects.clone(),
            state.scope_project_ids.clone(),
            state.project_id.clone(),
        )
    });
    if projects.is_empty() {
        return None;
    }
    let open = || {
        open_project_id
            .iter()
            .filter(|id| !id.is_empty())
            .cloned()
            .collect()
    };
    let selected_ids: Vec<String> = scope.map_or_else(open, |scope| scope.to_vec());
    Some(rsx! {
        KnowledgeGraphProjectsPicker {
            projects,
            open_project_id,
            selected_ids,
            pending_ids: view.pending_project_ids.clone(),
            onchange: move |ids: Vec<String>| graph.set_scope(Some(&ids)),
        }
    })
}

/// The box a question starts in. Once it is asked, the chat has a box of its own and this one goes.
#[component]
fn QuestionBox(
    answering: Answering,
    onask: Callback<String, bool>,
    shows_setup_hint: Signal<bool>,
) -> Element {
    let graph = use_knowledge_graph_app().graph.clone();
    let mut shows_setup_hint = shows_setup_hint;
    let question = use_store(graph.store(), |state| state.draft_question.clone());
    let scoped = use_store(graph.store(), |state| {
        state.scope_project_ids.as_ref().map_or(0, |ids| ids.len())
    });
    let placeholder = if scoped > 1 {
        t!(
            "{scopedProjectCount, plural, one {Ask across # project} other {Ask across # projects}}",
            scopedProjectCount = scoped
        )
    } else if answering.reads_code {
        t!("Ask about your tasks, conversations and code")
    } else {
        t!("Ask about your tasks and conversations")
    };
    let ask_agent = match answering.agent_name.filter(|name| !name.is_empty()) {
        Some(name) => t!("Ask {askAgentName}", askAgentName = name),
        None => t!("Ask the agent"),
    };
    let tip = if answering.has_gap {
        t!("Choose an agent and model in Settings > Knowledge Graph.")
    } else {
        ask_agent.clone()
    };
    let is_filled = !kangentic_shared_domain::js::trim(&question).is_empty();
    let asked = question.clone();
    rsx! {
        form {
            onsubmit: move |event| {
                event.prevent_default();
                onask.call(asked.clone());
            },
            div { class: "flex items-center gap-2.5 rounded-[10px] border border-edge-input bg-surface-raised/95 px-3.5 py-[11px] shadow-xl backdrop-blur-md",
                Icon {
                    icon: SPARKLES,
                    size: 16.0,
                    class: "flex-shrink-0 text-accent-fg",
                    "aria-hidden": "true",
                }
                input {
                    value: question,
                    oninput: move |event| {
                        drop(graph.set(|state| state.draft_question = event.value()));
                        shows_setup_hint.set(false);
                    },
                    placeholder: placeholder.clone(),
                    "aria-label": placeholder,
                    "data-testid": "knowledge-graph-search-input",
                    class: "min-w-0 flex-1 bg-transparent text-sm text-fg placeholder:text-fg-muted outline-none",
                }
                if is_filled {
                    Tooltip {
                        label: tip,
                        test_id: "knowledge-graph-ask-tip",
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "submit",
                                "aria-label": ask_agent.clone(),
                                "data-testid": "knowledge-graph-ask",
                                class: "rounded p-1 text-accent-fg hover:bg-surface-hover cursor-pointer",
                                ..tip,
                                Icon { icon: CORNER_DOWN_LEFT, size: 14.0 }
                            }
                        },
                    }
                }
            }
        }
    }
}

/// What the map is of while a neighborhood is explored, and the way out of it.
#[component]
fn ExploreChip(#[props(!optional)] title: Option<String>, onclear: EventHandler<()>) -> Element {
    rsx! {
        div {
            class: "mx-auto mt-1.5 flex max-w-[26rem] items-center gap-2 rounded-md border border-edge bg-surface-raised/85 px-2 py-1 text-[11px] text-fg-muted backdrop-blur",
            "data-testid": "knowledge-graph-explore-chip",
            Icon {
                icon: COMPASS,
                size: 11.0,
                class: "flex-shrink-0",
                "aria-hidden": "true",
            }
            span { class: "min-w-0 flex-1 truncate",
                match title {
                    Some(title) => t!("Around \"{exploredTitle}\"", exploredTitle = title),
                    None => t!("Around \"Untitled conversation\""),
                }
            }
            button {
                r#type: "button",
                onclick: move |_| onclear.call(()),
                class: "rounded p-0.5 hover:bg-surface-hover hover:text-fg cursor-pointer",
                "aria-label": t!("Stop exploring this neighbourhood"),
                "data-testid": "knowledge-graph-explore-clear",
                Icon { icon: X, size: 11.0 }
            }
        }
    }
}
