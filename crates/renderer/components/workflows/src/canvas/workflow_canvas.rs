//! The canvas of a workflow: its tasks as cards, and its links as lines between them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_flow_canvas::state::reseeded;
use kangentic_flow_canvas::{Flow, FlowCanvas, FlowEdge, FlowEvents, FlowNode, FlowParts};
use kangentic_i18n::{language_changes, t};
use kangentic_shared_types::{
    AppConfigCardDensity, Number, WorkflowBoardEnds, WorkflowCanvasPosition, WorkflowDetail,
    WorkflowTaskPlace, WorkflowViewTask,
};
use kangentic_ui_board::board_page::use_board_page;
use kangentic_ui_board::browser_page::escape_selector;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, Timeout, WebEvent};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{MAXIMIZE_2, PLUS, WAND};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_utils_text::look::tooltip::tip_label;
use kangentic_ui_window_manager::bridge::use_click_outside_to_close::CLICK_DRAG_THRESHOLD_PX;
use wasm_bindgen::JsCast;

use crate::canvas::canvas_arrange::{ArrangeChange, ArrangeStart, arrange_change, arrange_start};
use crate::canvas::canvas_card_heights::{
    MeasuredHeights, estimated_card_height, with_measured_heights,
};
use crate::canvas::workflow_canvas_context::{
    use_board_tasks_provider, use_workflow_detail_provider,
};
use crate::canvas::workflow_edge::{
    WorkflowEdgeData, WorkflowEdgeMarkers, WorkflowLinkRelation, workflow_connection_line,
    workflow_edge,
};
use crate::canvas::workflow_graph::{
    can_block, can_wait, find_task, link_refusal, other_board_done_color, task_label, waiting_of,
};
use crate::canvas::workflow_layout::{LayoutTask, Point, WorkflowLayout, layout_workflow};
use crate::canvas::workflow_task_node::{
    LINK_HINT_CLASS, NodeData, WorkflowNodeData, is_same_data, workflow_task_node,
};
use crate::motion::motion_reduced;
use crate::workflow_aria_labels::{moved_text, node_description};

/// A card that the arrow keys move is saved this long after the last key.
const KEY_MOVE_SAVE_DELAY_MS: i32 = 400;
const CANVAS_MOTION_MS: i32 = 300;
/// How long Auto layout waits for the workflow to come back changed.
const ARRANGE_WAIT_MS: i32 = 3000;
/// From the pointer to the hint beside it.
const POINTER_HINT_OFFSET: Point = Point { x: 22.0, y: 16.0 };

/// What the canvas draws a workflow with.
const PARTS: FlowParts<NodeData, WorkflowEdgeData> = FlowParts {
    node_type: "workflowTask",
    node: workflow_task_node,
    edge_type: "workflowLink",
    edge: workflow_edge,
    connection_line: workflow_connection_line,
    dots_color: "var(--color-edge-input)",
    node_description: || node_description(false),
    moved_text,
};

/// Which workflow moved cards belong to. They are saved a moment later, when another one may be open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowCanvasTarget {
    pub home_project_id: String,
    pub workflow_id: String,
}

type Move = dyn Fn(Vec<WorkflowCanvasPosition>, WorkflowCanvasTarget);

/// Saves where cards were put. It is called when the canvas is already gone too, so it must not need a component.
#[derive(Clone)]
pub struct MoveCards(Rc<Move>);

impl MoveCards {
    pub fn new(save: impl Fn(Vec<WorkflowCanvasPosition>, WorkflowCanvasTarget) + 'static) -> Self {
        Self(Rc::new(save))
    }
}

impl PartialEq for MoveCards {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Cards the arrow keys moved and nothing saved yet.
struct PendingKeyMoves {
    workflow: WorkflowCanvasTarget,
    positions: IndexMap<String, Point>,
    timer: Option<Timeout>,
}

fn as_positions(positions: IndexMap<String, Point>) -> Vec<WorkflowCanvasPosition> {
    let positions = positions
        .into_iter()
        .map(|(key, position)| WorkflowCanvasPosition {
            key,
            x: Number::new(position.x),
            y: Number::new(position.y),
        });
    positions.collect()
}

/// The key moves, and who saves them.
#[derive(Clone, Default)]
struct KeyMoves {
    pending: Rc<RefCell<Option<PendingKeyMoves>>>,
    save: Rc<RefCell<Option<MoveCards>>>,
}

impl KeyMoves {
    fn take(&self) -> Option<PendingKeyMoves> {
        self.pending.take()
    }

    fn save(&self) {
        let Some(pending) = self.take() else {
            return;
        };
        let save = self.save.borrow().clone();
        if let Some(save) = save.filter(|_| !pending.positions.is_empty()) {
            (save.0)(as_positions(pending.positions), pending.workflow);
        }
        // Its own timer may be what runs this, so it goes last.
        drop(pending.timer);
    }

    fn add(&self, key: &str, position: Point, workflow: WorkflowCanvasTarget) {
        let before = self.take();
        let mut positions = before.map(|before| before.positions).unwrap_or_default();
        positions.insert(key.to_owned(), position);
        let this = self.clone();
        self.pending.replace(Some(PendingKeyMoves {
            workflow,
            positions,
            timer: Timeout::new(KEY_MOVE_SAVE_DELAY_MS, move || this.save()),
        }));
    }
}

/// Auto layout was pressed, and the workflow is not back yet.
type ArrangeFrom = Shared<(ArrangeStart, bool)>;
/// What Auto layout moved, while it moves.
type Arranged = Shared<(ArrangeChange, bool)>;

/// What a drawing itself can change, as React's state set while it renders. So it is no signal.
#[derive(Default)]
struct Drawing {
    seeded_from: Option<Shared<Vec<FlowNode<NodeData>>>>,
    arrange_from: Option<ArrangeFrom>,
    arranged: Option<Arranged>,
    /// The link that was drawn last, from its blocker to the task that waits.
    fresh_link: Option<(Rc<str>, Rc<str>)>,
    selection_seen: Option<String>,
}

#[derive(Clone)]
struct DrawingState {
    held: Rc<RefCell<Drawing>>,
    redraw: Arc<dyn Fn() + Send + Sync>,
}

impl DrawingState {
    fn change(&self, change: impl FnOnce(&mut Drawing)) {
        change(&mut self.held.borrow_mut());
        (self.redraw)();
    }
}

/// `detail` with each task on its own, the same one for as long as it is the same read.
fn view_tasks_of(detail: &WorkflowDetail) -> Rc<Vec<Shared<WorkflowViewTask>>> {
    Rc::new(detail.tasks.iter().cloned().map(Shared::new).collect())
}

fn is_seen(visible_keys: Option<&HashSet<String>>, key: &str) -> bool {
    visible_keys.is_none_or(|keys| keys.contains(key))
}

/// What the cards follow from.
#[derive(Clone, PartialEq)]
struct CardsOf {
    detail: Shared<WorkflowDetail>,
    layout: Shared<WorkflowLayout>,
    selected_task_key: Option<String>,
    editable: bool,
    plan_held: bool,
    visible_keys: Option<Rc<HashSet<String>>>,
    language: u32,
}

fn cards(of: &CardsOf, view_tasks: &[Shared<WorkflowViewTask>]) -> Vec<FlowNode<NodeData>> {
    let detail = &of.detail;
    let ends: HashMap<&str, Rc<WorkflowBoardEnds>> = detail
        .board_ends
        .iter()
        .map(|(board, ends)| (board.as_str(), Rc::new(ends.clone())))
        .collect();
    let nodes = view_tasks.iter().map(|task| FlowNode {
        id: Rc::from(task.key.as_str()),
        position: of
            .layout
            .positions
            .get(&task.key)
            .copied()
            .unwrap_or_default(),
        selected: of.selected_task_key.as_ref() == Some(&task.key),
        hidden: !is_seen(of.visible_keys.as_deref(), &task.key),
        draggable: of.editable,
        data: NodeData::new(WorkflowNodeData {
            view_task: task.clone(),
            waiting: waiting_of(detail, task),
            can_wait: can_wait(task),
            can_block: can_block(task),
            editable: of.editable && !of.plan_held,
            project_name: detail
                .project_names
                .get(&task.project_id)
                .cloned()
                .unwrap_or_else(|| t!("Another project")),
            done_color: other_board_done_color(detail, task),
            ends: task
                .board_id
                .as_deref()
                .and_then(|board| ends.get(board))
                .cloned(),
        }),
        measured: None,
        dragging: false,
    });
    nodes.collect()
}

/// What the lines follow from.
#[derive(Clone, PartialEq)]
struct LinesOf {
    detail: Shared<WorkflowDetail>,
    layout: Shared<WorkflowLayout>,
    selected_task_key: Option<String>,
    visible_keys: Option<Rc<HashSet<String>>>,
    fresh_link: Option<(Rc<str>, Rc<str>)>,
    arranged: Option<Arranged>,
    language: u32,
}

fn lines(of: &LinesOf) -> Rc<Vec<Rc<FlowEdge<WorkflowEdgeData>>>> {
    let tasks: HashMap<&str, &WorkflowViewTask> = of
        .detail
        .tasks
        .iter()
        .rev()
        .map(|task| (task.key.as_str(), task))
        .collect();
    let selected = of.selected_task_key.as_deref();
    let arranging = of.arranged.as_ref().filter(|arranged| arranged.1);
    let edges = of.layout.edges.iter().map(|edge| {
        let (blocker_key, blocked_key) = (edge.blocker_key.as_str(), edge.blocked_key.as_str());
        let blocker = tasks.get(blocker_key).copied();
        let label = blocker
            .zip(tasks.get(blocked_key).copied())
            .map(|(blocker, blocked)| {
                t!(
                    "{blockedLabel} waits for {blockerLabel}",
                    blockedLabel = task_label(blocked),
                    blockerLabel = task_label(blocker)
                )
            });
        let is_done = blocker.is_some_and(|blocker| blocker.place == WorkflowTaskPlace::Done);
        let fresh = of.fresh_link.as_ref();
        Rc::new(FlowEdge {
            id: edge.id.clone(),
            label,
            source: Rc::from(blocker_key),
            target: Rc::from(blocked_key),
            hidden: ![blocker_key, blocked_key]
                .into_iter()
                .all(|key| is_seen(of.visible_keys.as_deref(), key)),
            class: arranging
                .is_some_and(|arranged| arranged.0.hidden_edge_ids.contains(&edge.id))
                .then_some("workflow-edge-arranging"),
            data: WorkflowEdgeData {
                waypoints: edge.waypoints.clone(),
                satisfied: is_done,
                relation: selected.map(|selected| {
                    if blocked_key == selected {
                        WorkflowLinkRelation::Blocker
                    } else if blocker_key == selected {
                        WorkflowLinkRelation::Dependent
                    } else {
                        WorkflowLinkRelation::Muted
                    }
                }),
                fresh: fresh.is_some_and(|(blocker, blocked)| {
                    **blocker == *blocker_key && **blocked == *blocked_key
                }),
            },
        })
    });
    Rc::new(edges.collect())
}

/// Shows the ports a link from `blocker_key` may end at. `None` when there is none.
fn link_targets_rule(detail: &WorkflowDetail, blocker_key: &str) -> Option<String> {
    let targets = detail.tasks.iter().filter(|task| {
        task.key != blocker_key && link_refusal(detail, blocker_key, &task.key).is_none()
    });
    let selectors: Vec<String> = targets
        .map(|task| {
            let key = escape_selector(&task.key);
            format!(".workflow-canvas[data-linking] .react-flow__node[data-id=\"{key}\"] .workflow-port-in")
        })
        .collect();
    (!selectors.is_empty()).then(|| format!("{} {{ visibility: visible; }}", selectors.join(",\n")))
}

fn is_from_card(event: &KeyboardEvent) -> bool {
    let target = event.web().as_ref().and_then(page::target_node);
    let target = target.and_then(|target| target.dyn_into::<web_sys::Element>().ok());
    target.is_some_and(|target| target.closest(".react-flow__node").ok().flatten().is_some())
}

#[component]
pub fn WorkflowCanvas(
    detail: Shared<WorkflowDetail>,
    selected_task_key: Option<String>,
    editable: bool,
    /// An agent is changing the plan, so the links stay as they are.
    plan_held: bool,
    on_select_task: Callback<Option<String>>,
    on_open_task: Callback<String>,
    on_move_cards: MoveCards,
    /// From the blocker to the task that waits for it.
    on_link: Callback<(String, String)>,
    /// `None` shows every card.
    visible_keys: Option<Rc<HashSet<String>>>,
    add_task_refusal: Option<String>,
    on_add_task: Callback<()>,
    on_auto_layout: Callback<()>,
    /// With the place of the pointer in the window.
    on_card_context_menu: Option<Callback<(String, Point)>>,
    done_column_color: String,
) -> Element {
    let page = use_board_page();
    let density = use_store(page.configs.store(), |state| {
        state.config.card_density.clone()
    });
    let density = density.known().unwrap_or(AppConfigCardDensity::Default);
    let language = language_changes();
    use_workflow_detail_provider(&detail);
    use_board_tasks_provider();

    let measured_heights = use_hook(|| Rc::new(RefCell::new(MeasuredHeights::default())));
    let dragging = use_hook(|| Rc::new(Cell::new(false)));
    let mut layout_heights = use_signal(MeasuredHeights::default);
    let layout = use_memo_with(
        (detail.clone(), density, layout_heights()),
        |(detail, density, heights)| {
            let tasks: Vec<LayoutTask> = detail
                .tasks
                .iter()
                .map(|task| LayoutTask {
                    key: task.key.clone(),
                    height: heights
                        .get(&task.key)
                        .copied()
                        .unwrap_or_else(|| estimated_card_height(task.place, *density)),
                    canvas_x: task.canvas_x.map(Number::get),
                    canvas_y: task.canvas_y.map(Number::get),
                })
                .collect();
            Shared::new(layout_workflow(&tasks, &detail.links))
        },
    );
    let view_tasks = use_memo_with(detail.clone(), |detail| view_tasks_of(detail));
    let cards_of = CardsOf {
        detail: detail.clone(),
        layout: layout.clone(),
        selected_task_key: selected_task_key.clone(),
        editable,
        plan_held,
        visible_keys: visible_keys.clone(),
        language,
    };
    let derived_nodes = use_memo_with(cards_of, |of| Shared::new(cards(of, &view_tasks)));

    let flow = use_hook(|| Flow::new(derived_nodes.to_vec(), CLICK_DRAG_THRESHOLD_PX));
    let drawing = use_hook(|| DrawingState {
        held: Rc::new(RefCell::new(Drawing {
            seeded_from: Some(derived_nodes.clone()),
            selection_seen: selected_task_key.clone(),
            ..Drawing::default()
        })),
        redraw: dioxus::core::schedule_update(),
    });
    let (arrange_from, arranged, fresh_link) = {
        let mut held = drawing.held.borrow_mut();
        if held.seeded_from.as_ref() != Some(&derived_nodes) {
            held.seeded_from = Some(derived_nodes.clone());
            // This component does not read the cards, so it is not drawn again for them.
            flow.change_nodes(|current| {
                reseeded(current, &derived_nodes, |one, other| {
                    is_same_data(one, other)
                })
            });
            let places = || derived_nodes.iter().map(|node| (&*node.id, node.position));
            let from = held.arrange_from.clone();
            let change = from.and_then(|from| {
                let change = arrange_change(&from.0, places(), &layout.edges)?;
                Some(Shared::new((change, from.1)))
            });
            if change.is_some() {
                held.arrange_from = None;
                held.arranged = change;
            }
        }
        if held.selection_seen != selected_task_key {
            held.selection_seen.clone_from(&selected_task_key);
            let blocked = held.fresh_link.as_ref().map(|(_, blocked)| &**blocked);
            if blocked.is_some() && blocked != selected_task_key.as_deref() {
                held.fresh_link = None;
            }
        }
        (
            held.arrange_from.clone(),
            held.arranged.clone(),
            held.fresh_link.clone(),
        )
    };
    let lines_of = LinesOf {
        detail: detail.clone(),
        layout: layout.clone(),
        selected_task_key: selected_task_key.clone(),
        visible_keys,
        fresh_link,
        arranged: arranged.clone(),
        language,
    };
    let edges = use_memo_with(lines_of, lines);

    let linking_from = use_memo({
        let flow = flow.clone();
        move || flow.linking_from()
    })();
    let targets_rule = use_memo_with((detail.clone(), linking_from.clone()), |(detail, from)| {
        link_targets_rule(detail, from.as_deref()?)
    });

    let is_initialized = use_memo({
        let flow = flow.clone();
        move || flow.is_initialized()
    })();
    let fit_signature = format!("{}:{}", detail.workflow.id, detail.tasks.len());
    let fitted_for = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let was_initialized = use_hook(|| Rc::new(Cell::new(false)));
    use_effect_on((is_initialized, fit_signature), {
        let flow = flow.clone();
        // The original asks its library for the same fit as well, once the cards were measured. One is enough.
        move |(is_initialized, signature)| {
            // A card that was just added has no size yet, and the original still takes the cards for measured. So it
            // fits as soon as the card has one, before the cards are laid out for it, and not again. Kept.
            let may_fit = was_initialized.replace(*is_initialized) || *is_initialized;
            if may_fit && fitted_for.borrow().as_ref() != Some(signature) {
                fitted_for.replace(Some(signature.clone()));
                flow.fit_when_measured();
            }
        }
    });
    use_effect_on(arrange_from, {
        let drawing = drawing.clone();
        move |from| {
            let is_waiting = from.is_some();
            let give_up = move || drawing.change(|held| held.arrange_from = None);
            is_waiting.then(|| Timeout::new(ARRANGE_WAIT_MS, give_up))
        }
    });
    use_effect_on(arranged.clone(), {
        let (flow, drawing) = (flow.clone(), drawing.clone());
        move |arranged| {
            let is_animated = arranged.as_ref()?.1;
            let duration = if is_animated { CANVAS_MOTION_MS } else { 0 };
            flow.fit_view(f64::from(duration));
            let rest = if is_animated {
                CANVAS_MOTION_MS + 40
            } else {
                0
            };
            Timeout::new(rest, move || drawing.change(|held| held.arranged = None))
        }
    });

    let key_moves = use_hook(KeyMoves::default);
    key_moves.save.replace(Some(on_move_cards.clone()));
    use_drop({
        let key_moves = key_moves.clone();
        move || key_moves.save()
    });
    let target = WorkflowCanvasTarget {
        home_project_id: detail.home_project_id.clone(),
        workflow_id: detail.workflow.id.clone(),
    };

    let events = FlowEvents {
        on_node_click: use_callback(move |key: Rc<str>| on_select_task.call(Some(key.to_string()))),
        on_node_double_click: use_callback(move |key: Rc<str>| {
            on_select_task.call(Some(key.to_string()));
            on_open_task.call(key.to_string());
        }),
        on_node_context_menu: use_callback(move |(key, place): (Rc<str>, Point)| {
            on_select_task.call(Some(key.to_string()));
            if let Some(open) = on_card_context_menu {
                open.call((key.to_string(), place));
            }
        }),
        on_pane_click: use_callback(move |()| on_select_task.call(None)),
        on_drag_start: use_callback({
            let (dragging, drawing) = (Rc::clone(&dragging), drawing.clone());
            move |()| {
                dragging.set(true);
                let is_moving = drawing
                    .held
                    .borrow()
                    .arranged
                    .as_ref()
                    .is_some_and(|arranged| arranged.1);
                if is_moving {
                    drawing.change(|held| held.arranged = None);
                }
            }
        }),
        on_drag_stop: use_callback({
            let (dragging, heights) = (Rc::clone(&dragging), Rc::clone(&measured_heights));
            let (key_moves, target) = (key_moves.clone(), target.clone());
            move |(key, position): (Rc<str>, Point)| {
                dragging.set(false);
                let heights = heights.borrow().clone();
                if !Rc::ptr_eq(&heights, &layout_heights.peek()) {
                    layout_heights.set(heights);
                }
                on_select_task.call(Some(key.to_string()));
                let pending = key_moves.take();
                let mut positions = pending.map(|pending| pending.positions).unwrap_or_default();
                positions.insert(key.to_string(), position);
                (on_move_cards.0)(as_positions(positions), target.clone());
            }
        }),
        on_connect: use_callback({
            let drawing = drawing.clone();
            move |(blocker, blocked): (Rc<str>, Rc<str>)| {
                let link = (blocker.to_string(), blocked.to_string());
                drawing.change(|held| held.fresh_link = Some((blocker, blocked)));
                on_link.call(link);
            }
        }),
        is_valid_connection: use_callback({
            let detail = detail.clone();
            move |(blocker, blocked): (Rc<str>, Rc<str>)| {
                !plan_held && link_refusal(&detail, &blocker, &blocked).is_none()
            }
        }),
        on_measured: use_callback(move |heights: Vec<(Rc<str>, f64)>| {
            let before = measured_heights.borrow().clone();
            let after = with_measured_heights(
                &before,
                heights.iter().map(|(key, height)| (&**key, *height)),
            );
            if Rc::ptr_eq(&before, &after) {
                return;
            }
            measured_heights.replace(Rc::clone(&after));
            if !dragging.get() {
                layout_heights.set(after);
            }
        }),
    };
    flow.hear(events);

    let onkeydown = {
        let (flow, key_moves, selected) =
            (flow.clone(), key_moves.clone(), selected_task_key.clone());
        move |event: KeyboardEvent| {
            let Some(selected) = &selected else {
                return;
            };
            let key = event.key();
            if key == Key::Escape {
                page::stop(&event);
                on_select_task.call(None);
                return;
            }
            let is_arrow = matches!(
                key,
                Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight
            );
            if !is_arrow || !page::is_prevented(&event) || !is_from_card(&event) {
                return;
            }
            if let Some(position) = flow.position_of(selected) {
                key_moves.add(selected, position, target.clone());
            }
        }
    };
    let on_auto_layout = {
        let (flow, drawing) = (flow.clone(), drawing.clone());
        move |()| {
            drop(key_moves.take());
            let nodes = flow.peek_nodes();
            let places = nodes.iter().map(|node| (&*node.id, node.position));
            let start = arrange_start(places, &layout.edges);
            let from = Shared::new((start, !motion_reduced()));
            drawing.change(|held| held.arrange_from = Some(from));
            on_auto_layout.call(());
        }
    };
    let on_fit_view = {
        let flow = flow.clone();
        move |()| {
            flow.fit_view(if motion_reduced() {
                0.0
            } else {
                f64::from(CANVAS_MOTION_MS)
            })
        }
    };
    let is_moved = |task: &WorkflowViewTask| task.canvas_x.is_some() || task.canvas_y.is_some();
    let is_arranging = arranged.is_some_and(|arranged| arranged.1);
    rsx! {
        div {
            class: "@container relative h-full w-full workflow-canvas",
            "data-linking": linking_from.is_some().then_some(""),
            "data-arranging": is_arranging.then_some(""),
            onkeydown,
            style: "--workflow-done-color: {done_column_color};",
            "data-testid": "workflow-canvas",
            WorkflowEdgeMarkers {}
            if let Some(rule) = targets_rule {
                style { {rule} }
            }
            FlowCanvas {
                flow: flow.clone(),
                edges,
                parts: PARTS,
                has_dots: editable,
                nodes_connectable: editable && !plan_held,
                div { class: "react-flow__panel bottom left",
                    ViewTools {
                        moved: detail.tasks.iter().any(is_moved),
                        on_fit_view,
                        on_auto_layout,
                    }
                }
                div { class: "react-flow__panel bottom right",
                    AddTaskTool { add_task_refusal, on_add_task }
                }
            }
            LinkPointerHint { flow, detail }
        }
    }
}

/// What a release would do, beside the pointer. A card under it says so itself.
#[component]
fn LinkPointerHint(flow: Flow<NodeData>, detail: Shared<WorkflowDetail>) -> Element {
    let Some(connection) = flow.connection() else {
        return VNode::empty();
    };
    let blocker_key = &connection.from.key;
    let Some(blocker) = find_task(&detail, blocker_key) else {
        return VNode::empty();
    };
    let is_valid = connection.is_valid == Some(true);
    let over = connection.to.as_ref().map(|to| &to.key);
    let card_speaks = over.is_some_and(|over| {
        over != blocker_key && (is_valid || link_refusal(&detail, blocker_key, over).is_some())
    });
    if card_speaks {
        return VNode::empty();
    }
    let left = Number::new(connection.pointer.x + POINTER_HINT_OFFSET.x);
    let top = Number::new(connection.pointer.y + POINTER_HINT_OFFSET.y);
    let text = t!(
        "Release on a task to make it wait for {blockerLabel}",
        blockerLabel = task_label(blocker)
    );
    rsx! {
        div {
            class: "{LINK_HINT_CLASS} absolute z-20",
            style: "left: {left}px; top: {top}px;",
            "data-testid": "workflow-link-canvas-hint",
            {text}
        }
    }
}

const VIEW_TOOL_CLASS: &str = "inline-flex items-center justify-center gap-2 px-3 py-2 rounded-md border shadow-xl text-[13px] disabled:opacity-45 disabled:cursor-not-allowed transition-colors border-edge-input bg-surface-raised text-fg-secondary enabled:hover:text-fg enabled:hover:bg-surface-hover min-w-0 @[480px]:min-w-[136px]";
const VIEW_TOOL_LABEL: &str = "hidden @[480px]:inline";
const ADD_TASK_CLASS: &str = "inline-flex items-center justify-center gap-2 px-3 py-2 rounded-md border shadow-xl text-[13px] disabled:opacity-45 disabled:cursor-not-allowed transition-colors border-accent/40 bg-[color-mix(in_srgb,var(--color-accent)_20%,var(--color-surface-raised))] text-accent-fg enabled:hover:bg-[color-mix(in_srgb,var(--color-accent)_30%,var(--color-surface-raised))] min-w-[136px]";

#[component]
fn ViewTools(moved: bool, on_fit_view: Callback<()>, on_auto_layout: Callback<()>) -> Element {
    let fit_view_label = t!("Fit view");
    let auto_layout_label = t!("Auto layout");
    let (reason, tip) = (
        t!("No card has been moved"),
        t!("Put moved cards back in the automatic layout"),
    );
    rsx! {
        div {
            class: "grid grid-cols-2 gap-2",
            "data-testid": "workflow-canvas-tools",
            Tooltip {
                label: t!("Fit every card in view"),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| on_fit_view.call(()),
                        aria_label: "{fit_view_label}",
                        class: VIEW_TOOL_CLASS,
                        "data-testid": "workflow-fit-view",
                        ..tip,
                        Icon { icon: MAXIMIZE_2, size: 14.0, class: "text-fg-muted" }
                        span { class: VIEW_TOOL_LABEL, "{fit_view_label}" }
                    }
                },
            }
            Tooltip {
                label: tip_label(!moved, Some(&reason), Some(&tip)),
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| on_auto_layout.call(()),
                        disabled: !moved,
                        aria_label: "{auto_layout_label}",
                        class: VIEW_TOOL_CLASS,
                        "data-testid": "workflow-auto-layout",
                        ..tip,
                        Icon { icon: WAND, size: 14.0, class: "text-fg-muted" }
                        span { class: VIEW_TOOL_LABEL, "{auto_layout_label}" }
                    }
                },
            }
        }
    }
}

#[component]
fn AddTaskTool(add_task_refusal: Option<String>, on_add_task: Callback<()>) -> Element {
    let is_refused = add_task_refusal.is_some();
    let tip = t!("Add a task to this workflow");
    rsx! {
        Tooltip {
            label: tip_label(is_refused, add_task_refusal.as_deref(), Some(&tip)),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    onclick: move |_| on_add_task.call(()),
                    disabled: is_refused,
                    class: ADD_TASK_CLASS,
                    "data-testid": "workflow-add-task",
                    ..tip,
                    Icon { icon: PLUS, size: 14.0 }
                    {t!("Add task")}
                }
            },
        }
    }
}
