//! The board: its columns in a row, the card that is dragged, and what it asks.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::rc::Rc;

use crate::lanes::board_task_filter::{
    FilterableTask, board_task_filter, matches_board_task_filter,
};
use crate::motion::use_board_drag_drop::{
    BoardDragDrawn, DrawnRunGroups, sortable_column_ids, use_board_drag_drop,
};
use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::t;
use kangentic_shared_domain::sessions::{RunOrderTask, sort_by_run_order, sorts_by_run_order};
use kangentic_shared_types::{ColumnWidth, Number, Swimlane as Lane, SwimlaneRole, Task};
use kangentic_ui_common::page::{self, Timeout, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{
    Direction, DragArea, DragId, DragItemOptions, DragOverlay, MoveStyle, SortableList,
    use_drag_item,
};
use kangentic_ui_kit::icon::{TRIANGLE_EXCLAMATION_POINT, X};
use kangentic_ui_stores_board::board::{BoardState, CompletingTask, LanePin};
use kangentic_ui_stores_board::screen::{BOARD, Life, SESSIONS, Screens, use_effect_on, use_shown};
use kangentic_ui_stores_board::{Ids, Rows, Shared};
use kangentic_ui_utils_board::board::column_run_groups::{
    CardRunState, ColumnRunGroups, RunCard, RunColumn, arriving_run_group, card_run_state,
    next_column_run_groups, run_group_of_column,
};
use kangentic_ui_utils_board::input::dnd_accessibility::DRAG_START_DISTANCE_PX;

use crate::board_page::{lane_role, use_board_page};
use crate::card::task_card::TaskCard;
use crate::lanes::collapsed_lane::CollapsedLane;
use crate::lanes::done_swimlane::DoneSwimlane;
use crate::lanes::lane_widths::{
    LaneShape, LaneShapeInput, lane_flex_style, lane_shape, lane_shapes_key, lane_width_range,
};
use crate::lanes::swimlane::Swimlane;
use crate::lanes::use_lane_width_motion::{LaneWidthChange, use_lane_width_motion};
use crate::motion::motion_reduced;
use crate::motion::use_run_order_motion::{RunOrders, use_run_order_motion};
use crate::task_menus::board_dialogs::BoardDialogs;
use crate::workflow::workflow_links_overlay::WorkflowLinksOverlay;

#[component]
fn SortableSwimlane(
    swimlane: Shared<Lane>,
    tasks: Rows<Task>,
    shape: LaneShape,
    column_width: ColumnWidth,
) -> Element {
    let mut options = DragItemOptions::sortable(format!("column:{}", swimlane.id));
    options.kind = Some("column");
    options.move_style = MoveStyle::Exact;
    let item = use_drag_item(options);
    let is_done = lane_role(&swimlane) == Some(SwimlaneRole::Done);
    let archived_count = use_shown(&BOARD, is_done, |state, is_done| {
        if *is_done {
            state.open_archived_count()
        } else {
            Number::ZERO
        }
    });
    let width = lane_flex_style(shape, lane_width_range(column_width));
    let is_dragging = item.is_dragging();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a count is a small whole number"
    )]
    let archived_count = archived_count.get() as usize;
    let lane_id = swimlane.id.clone();
    let drag_handle = swimlane.role.is_none().then(|| item.handle());
    rsx! {
        div {
            class: "h-full",
            "data-lane-wrapper": lane_id,
            "data-lane-shape": shape.as_str(),
            flex: width.flex,
            width: width.width,
            min_width: width.min_width,
            max_width: width.max_width,
            opacity: if is_dragging { "0.5" } else { "1" },
            z_index: is_dragging.then_some("10"),
            ..item.node(),
            if shape == LaneShape::Collapsed {
                CollapsedLane { swimlane, count: tasks.len() + archived_count }
            } else if is_done {
                DoneSwimlane { swimlane, tasks }
            } else {
                Swimlane { swimlane, tasks, drag_handle }
            }
        }
    }
}

/// The card of a finished task on its way to Done.
#[component]
fn FlyingCard() -> Element {
    let page = use_board_page();
    let completing = use_shown(&BOARD, (), |state, ()| state.completing_task.clone());
    let mut flight = use_signal(|| None::<(f64, f64)>);
    let fallback = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    let life = use_hook(Life::default);
    use_hook(|| Rc::new(life.clone().end_on_drop()));

    use_effect_on(completing.clone(), {
        let (page, fallback) = (page.clone(), Rc::clone(&fallback));
        move |completing: &Option<Shared<CompletingTask>>| {
            let Some(completing) = completing.clone() else {
                drop(fallback.take());
                return None;
            };
            let ends = Rc::clone(&fallback);
            let screens = Screens::here();
            // As in the original, the frames are not called off. A card that is gone by then still lands, which
            // is what its task waits for.
            page::next_frame(move || {
                page::next_frame(move || {
                    let _screens = screens.enter();
                    let start = completing.start_rect;
                    let zone = page::document().and_then(|document| {
                        document
                            .query_selector("[data-done-drop-zone]")
                            .ok()
                            .flatten()
                    });
                    let zone = zone.map(|zone| zone.get_bounding_client_rect());
                    let by = zone.as_ref().map_or((0.0, 0.0), |zone| {
                        (
                            zone.left() + zone.width() / 2.0 - start.width / 2.0 - start.left,
                            zone.top() + zone.height() / 2.0 - 20.0 - start.top,
                        )
                    });
                    if !life.is_over() {
                        flight.set(Some(by));
                    }
                    let land = {
                        let task_id = completing.task_id.clone();
                        move || page.board.mark_completion_animation_done(&task_id)
                    };
                    if zone.is_none() {
                        land();
                        return;
                    }
                    let timer = Timeout::new(700, {
                        let fallback = Rc::clone(&fallback);
                        move || {
                            let ran = fallback.take();
                            land();
                            drop(ran);
                        }
                    });
                    fallback.replace(timer);
                });
            });
            Some(kangentic_ui_stores_board::Subscription::new(move || {
                drop(ends.take());
            }))
        }
    });

    let Some(completing) = completing else {
        return VNode::empty();
    };
    let reduce_motion = motion_reduced();
    let flown = flight();
    let start = completing.start_rect;
    let place = match flown {
        _ if reduce_motion => None,
        Some((x, y)) => {
            let (x, y) = (Number::new(x), Number::new(y));
            Some(format!(
                "translate3d({x}px, {y}px, 0) scale(0.6) rotate(0deg)"
            ))
        }
        None => Some("translate3d(0, 0, 0) scale(1) rotate(3deg)".to_owned()),
    };
    let landed = {
        let task_id = completing.task_id.clone();
        move |event: TransitionEvent| {
            let event = event.downcast::<web_sys::TransitionEvent>();
            let property = event.map(web_sys::TransitionEvent::property_name);
            if matches!(property.as_deref(), Some("transform" | "opacity")) {
                drop(fallback.take());
                page.board.mark_completion_animation_done(&task_id);
            }
        }
    };
    rsx! {
        div {
            class: "flying-card",
            position: "fixed",
            left: "{Number::new(start.left)}px",
            top: "{Number::new(start.top)}px",
            width: "{Number::new(start.width)}px",
            z_index: "9999",
            pointer_events: "none",
            will_change: "transform, opacity",
            opacity: if flown.is_some() { "0" } else { "0.9" },
            transition: if reduce_motion {
                "opacity 150ms ease-out"
            } else {
                "transform 500ms cubic-bezier(0.4, 0, 0.2, 1), opacity 500ms ease-in"
            },
            transform: place,
            ontransitionend: landed,
            TaskCard { task: completing.task.clone(), is_drag_overlay: true }
        }
    }
}

#[component]
fn ConfigWarningBanner() -> Element {
    let page = use_board_page();
    let warning = use_shown(&BOARD, (), |state, ()| {
        state.config_warnings.first().cloned()
    });
    let Some(warning) = warning else {
        return VNode::empty();
    };
    rsx! {
        div { class: "mx-4 mt-4 mb-0 flex items-center gap-2 rounded-lg bg-amber-500/10 border border-amber-500/30 px-3 py-2 text-sm text-amber-400",
            Icon { icon: TRIANGLE_EXCLAMATION_POINT, size: 16.0, class: "flex-shrink-0" }
            span { class: "flex-1", {warning} }
            button {
                r#type: "button",
                onclick: move |_| {
                    page.board.set(|state| state.dismiss_config_warnings());
                },
                class: "flex-shrink-0 p-0.5 hover:text-amber-300 transition-colors",
                "aria-label": t!("Dismiss warning"),
                Icon { icon: X, size: 14.0 }
            }
        }
    }
}

type CardStates = Rc<Vec<(String, CardRunState)>>;

/// Everything the cards of each column follow from.
#[derive(Clone, PartialEq)]
struct Given {
    swimlanes: Rows<Lane>,
    tasks: Rows<Task>,
    completing_task_ids: Ids,
    lane_pins: Shared<IndexMap<String, LanePin>>,
    priority_filters: Shared<indexmap::IndexSet<i64>>,
    label_filters: Ids,
    search: String,
    run_states: CardStates,
    dragging: bool,
}

/// The cards of each column in their order, and which columns have one that a filter may hide.
#[derive(Clone, Default, PartialEq)]
struct Lanes {
    tasks: Shared<IndexMap<String, Rows<Task>>>,
    occupied: Rc<HashSet<String>>,
}

fn pinned_lane<'a>(pins: &'a IndexMap<String, LanePin>, task: &Task) -> Option<&'a str> {
    pins.get(&task.id).map(|pin| pin.lane_id.as_str())
}

struct Card(Shared<Task>);

impl RunOrderTask for Card {
    fn id(&self) -> &str {
        &self.0.id
    }

    fn position(&self) -> Number {
        self.0.position
    }
}

fn sort_by_position(tasks: &mut [Shared<Task>]) {
    tasks.sort_by(|first, second| {
        let (first, second) = (first.position.get(), second.position.get());
        first.partial_cmp(&second).unwrap_or(Ordering::Equal)
    });
}

/// The one place that decides which column shows a card. One on its way to Done is in none, and one whose move
/// was not answered yet is where it was dropped, whatever a reload says meanwhile.
fn lanes_of(given: &Given, run_groups: &mut ColumnRunGroups, before: &Lanes) -> Lanes {
    let mut lanes: IndexMap<&str, Vec<Shared<Task>>> = given
        .swimlanes
        .iter()
        .map(|lane| (lane.id.as_str(), Vec::new()))
        .collect();
    let mut run_cards: IndexMap<&str, (&Lane, Vec<RunCard>)> = given
        .swimlanes
        .iter()
        .filter(|lane| sorts_by_run_order(lane.max_agents))
        .map(|lane| (lane.id.as_str(), (&**lane, Vec::new())))
        .collect();
    let states: IndexMap<&str, CardRunState> = given
        .run_states
        .iter()
        .map(|(task_id, state)| (task_id.as_str(), *state))
        .collect();
    let filter = board_task_filter(
        &given.search,
        #[expect(clippy::cast_precision_loss, reason = "a priority is a small number")]
        given
            .priority_filters
            .iter()
            .map(|priority| Number::new(*priority as f64))
            .collect(),
        given.label_filters.iter().cloned().collect(),
    );
    let mut occupied = HashSet::new();
    for task in given.tasks.iter() {
        if given.completing_task_ids.contains(&task.id) {
            continue;
        }
        let pinned =
            pinned_lane(&given.lane_pins, task).filter(|lane_id| lanes.contains_key(lane_id));
        let lane_id = pinned.unwrap_or(&task.swimlane_id);
        let Some(lane_tasks) = lanes.get_mut(lane_id) else {
            continue;
        };
        occupied.insert(lane_id.to_owned());
        if let Some((lane, cards)) = run_cards.get_mut(lane_id) {
            let state = states.get(task.id.as_str()).copied();
            let state = state.unwrap_or_else(|| card_run_state(None, None));
            cards.push(RunCard {
                id: task.id.clone(),
                position: task.position,
                state,
                arriving_as: pinned
                    .map(|_| arriving_run_group(lane.auto_spawn, state.paused_by_user)),
            });
        }
        if matches_board_task_filter(&FilterableTask::from(&**task), &filter) {
            lane_tasks.push(task.clone());
        }
    }
    let columns: Vec<RunColumn> = run_cards
        .into_iter()
        .map(|(lane_id, (lane, cards))| RunColumn {
            id: lane_id.to_owned(),
            max_agents: lane.max_agents.unwrap_or(Number::ZERO),
            cards,
        })
        .collect();
    *run_groups = next_column_run_groups(run_groups, &columns, given.dragging);

    let stable = lanes.into_iter().map(|(lane_id, mut tasks)| {
        let tasks = match run_group_of_column(run_groups, lane_id) {
            Some(group_of) => {
                let sorted = sort_by_run_order(tasks.into_iter().map(Card), group_of);
                sorted.into_iter().map(|Card(task)| task).collect()
            }
            None => {
                sort_by_position(&mut tasks);
                tasks
            }
        };
        // The same list as before, where nothing moved, so that a change draws only the columns it is about.
        let known = before
            .tasks
            .get(lane_id)
            .filter(|known| ***known == tasks)
            .cloned();
        (
            lane_id.to_owned(),
            known.unwrap_or_else(|| Shared::new(tasks)),
        )
    });
    Lanes {
        tasks: Shared::new(stable.collect()),
        occupied: Rc::new(occupied),
    }
}

/// The cards whose order a column's agent limit decides.
fn run_order_task_ids(state: &BoardState) -> Vec<String> {
    let open_lanes = state.open_lanes();
    let lanes = open_lanes
        .iter()
        .filter(|lane| sorts_by_run_order(lane.max_agents));
    let lanes: HashSet<&str> = lanes.map(|lane| lane.id.as_str()).collect();
    if lanes.is_empty() {
        return Vec::new();
    }
    let is_in = |task: &&Shared<Task>| {
        let lane_id = pinned_lane(&state.lane_pins, task).unwrap_or(&task.swimlane_id);
        lanes.contains(lane_id)
    };
    state
        .open_tasks()
        .iter()
        .filter(is_in)
        .map(|task| task.id.clone())
        .collect()
}

fn new_task_lane(swimlanes: &[Shared<Lane>]) -> Option<String> {
    let first = |is_it: fn(Option<SwimlaneRole>) -> bool| {
        swimlanes.iter().find(|lane| is_it(lane_role(lane)))
    };
    let lane = first(|role| role == Some(SwimlaneRole::Todo))
        .or_else(|| first(|role| role != Some(SwimlaneRole::Done)))
        .or_else(|| swimlanes.first());
    lane.map(|lane| lane.id.clone())
}

#[component]
pub fn KanbanBoard() -> Element {
    let page = use_board_page();
    let hydrated = use_shown(&BOARD, (), |state, ()| state.hydrated);
    let (swimlanes, tasks, archived_tasks) = use_shown(&BOARD, (), |state, ()| {
        (
            state.open_lanes(),
            state.open_tasks(),
            state.open_archived_tasks(),
        )
    });
    let completing_task_id = use_shown(&BOARD, (), |state, ()| {
        let completing = state.completing_task.as_ref();
        completing.map(|completing| completing.task_id.clone())
    });
    let (completing_task_ids, lane_pins) = use_shown(&BOARD, (), |state, ()| {
        (state.completing_task_ids.clone(), state.lane_pins.clone())
    });
    let (priority_filters, label_filters, search) = use_shown(&BOARD, (), |state, ()| {
        (
            state.priority_filters.clone(),
            state.label_filters.clone(),
            state.board_search_query.clone(),
        )
    });
    let is_new_task_open = use_shown(&BOARD, (), |state, ()| {
        state.new_task_request_nonce > state.new_task_dismiss_nonce
    });
    let run_order_ids = use_shown(&BOARD, (), |state, ()| Rc::new(run_order_task_ids(state)));

    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let (column_width, shrink_empty) = use_store(page.configs.store(), |state| {
        let width = state
            .config
            .column_width
            .known()
            .unwrap_or(ColumnWidth::Default);
        (width, state.config.shrink_empty_columns)
    });
    let collapsed_lanes = use_store(page.configs.store(), {
        let project_id = project_id.clone();
        move |state| {
            let collapsed = state.config.collapsed_columns_by_project.as_ref();
            let of_project = project_id.as_ref().and_then(|id| collapsed?.get(id));
            Rc::new(
                of_project
                    .into_iter()
                    .flatten()
                    .cloned()
                    .collect::<HashSet<String>>(),
            )
        }
    });
    let run_states: CardStates = use_shown(&SESSIONS, run_order_ids, |state, task_ids| {
        let state_of = |task_id: &String| {
            let session = state.session_by_task_id.get(task_id);
            let label = state.spawn_progress.get(task_id).map(String::as_str);
            (
                task_id.clone(),
                card_run_state(session.map(|session| &**session), label),
            )
        };
        Rc::new(task_ids.iter().map(state_of).collect::<Vec<_>>())
    });

    use_context_provider(|| page.drag_page());
    let run_groups = use_hook(DrawnRunGroups::default);
    let drag = use_board_drag_drop(
        BoardDragDrawn {
            swimlanes: swimlanes.clone(),
            tasks: tasks.clone(),
            archived_tasks,
            collapsed_lanes: Rc::clone(&collapsed_lanes),
        },
        &run_groups,
    );
    let active_task = drag.active_task();
    let dragging = active_task.is_some();

    // Made again only when something it follows from is another one.
    let made = use_hook(|| Rc::new(RefCell::new((None::<Given>, Lanes::default()))));
    let given = Given {
        swimlanes: swimlanes.clone(),
        tasks: tasks.clone(),
        completing_task_ids,
        lane_pins,
        priority_filters,
        label_filters,
        search,
        run_states,
        dragging,
    };
    let lanes = {
        let mut made = made.borrow_mut();
        if made.0.as_ref() != Some(&given) {
            let mut groups = ColumnRunGroups::clone(&run_groups.borrow());
            let lanes = lanes_of(&given, &mut groups, &made.1);
            run_groups.replace(Rc::new(groups));
            *made = (Some(given), lanes);
        }
        made.1.clone()
    };
    let shapes: Vec<LaneShape> = swimlanes
        .iter()
        .map(|lane| {
            lane_shape(LaneShapeInput {
                collapsed: collapsed_lanes.contains(&lane.id),
                occupied: lanes.occupied.contains(&lane.id),
                is_done: lane_role(lane) == Some(SwimlaneRole::Done),
                shrink_empty,
            })
        })
        .collect();

    let row = use_element_ref();
    let root = use_element_ref();
    let column_ids = sortable_column_ids(&swimlanes);
    let names: Vec<&str> = swimlanes.iter().map(|lane| lane.name.as_str()).collect();
    use_lane_width_motion(
        &row,
        format!("{hydrated}:{}", column_ids.join(",")),
        LaneWidthChange {
            shapes_key: lane_shapes_key(
                swimlanes
                    .iter()
                    .map(|lane| lane.id.as_str())
                    .zip(shapes.iter().copied()),
            ),
            shrunk_content_key: format!("{}|{}", column_width.as_str(), names.join("|")),
            project_id: project_id.clone(),
            dragging,
        },
    );
    let orders = swimlanes
        .iter()
        .filter(|lane| sorts_by_run_order(lane.max_agents));
    use_run_order_motion(RunOrders {
        orders: orders
            .map(|lane| {
                let tasks = lanes.tasks.get(&lane.id);
                let ids = tasks.into_iter().flat_map(|tasks| tasks.iter());
                (lane.id.clone(), ids.map(|task| task.id.clone()).collect())
            })
            .collect(),
        project_id,
        dragging,
    });
    use_effect_on((lanes.tasks.clone(), tasks), {
        let drag = drag.clone();
        move |(lanes, tasks)| {
            let shows = |lane_id: &str, task_id: &str| {
                let lane = lanes.get(lane_id);
                lane.is_some_and(|tasks| tasks.iter().any(|task| task.id == task_id))
            };
            drag.settle_drop_handoff(shows, tasks);
        }
    });

    // The copy under the pointer slides home after the drag is over, and then still shows this card.
    let held = use_hook(|| Rc::new(RefCell::new(None::<Shared<Task>>)));
    if let Some(task) = active_task {
        held.replace(Some(task));
    }
    let close_new_task = use_callback({
        let page = page.clone();
        move |()| {
            page.board.set(|state| state.dismiss_new_task());
        }
    });
    if !hydrated {
        return VNode::empty();
    }
    let new_task = new_task_lane(&swimlanes)
        .filter(|_| is_new_task_open)
        .map(|lane_id| page.others.new_task_dialog(&lane_id, close_new_task));
    let columns: Vec<DragId> = column_ids.iter().map(|id| id.as_str().into()).collect();
    let [for_start, for_move, for_over, for_end] =
        [drag.clone(), drag.clone(), drag.clone(), drag.clone()];
    let (for_collision, for_modifier, for_motion, for_cancel) =
        (drag.clone(), drag.clone(), drag.clone(), drag);
    rsx! {
        div {
            class: "relative h-full overflow-x-auto overflow-y-hidden flex flex-col",
            onmounted: {
                let root = root.clone();
                move |event: MountedEvent| root.keep(&event)
            },
            ConfigWarningBanner {}
            div { class: "flex-1 overflow-x-auto overflow-y-hidden py-4 pl-4",
                DragArea {
                    press_distance: DRAG_START_DISTANCE_PX,
                    collision: move |input| for_collision.collision(&input),
                    modifier: move |input: kangentic_ui_kit::drag::ModifierInput| for_modifier.modifier(input.by),
                    drop_motion: move |_| for_motion.drop_motion(),
                    on_start: move |event| for_start.start(&event),
                    on_move: move |event| for_move.moved(&event),
                    on_over: move |event| for_over.over(&event),
                    on_end: move |event| for_end.end(&event),
                    on_cancel: move |_| for_cancel.cancel(),
                    SortableList { items: columns, direction: Direction::Horizontal,
                        div {
                            class: "flex gap-4 h-full after:content-[''] after:flex-shrink-0 after:w-px",
                            "data-board-lanes": "true",
                            onmounted: move |event: MountedEvent| row.keep(&event),
                            for (swimlane, shape) in swimlanes.iter().zip(shapes) {
                                SortableSwimlane {
                                    key: "{swimlane.id}",
                                    swimlane: swimlane.clone(),
                                    tasks: lanes.tasks.get(&swimlane.id).cloned().unwrap_or_default(),
                                    shape,
                                    column_width,
                                }
                            }
                        }
                    }
                    DragOverlay {
                        pointer_events: "none",
                        will_change: "transform",
                        content: move |id: DragId| {
                            let task = held.borrow().clone().filter(|task| *task.id == *id);
                            rsx! {
                                if let Some(task) = task {
                                    div { class: "drag-overlay",
                                        div { class: "drag-overlay-tilt",
                                            TaskCard { task, is_drag_overlay: true }
                                        }
                                    }
                                }
                            }
                        },
                    }
                }
                {
                    // Keyed, so that the next task flies from its own start.
                    let key = completing_task_id.unwrap_or_else(|| "idle".to_owned());
                    rsx! {
                        for key in [key] {
                            FlyingCard { key: "{key}" }
                        }
                    }
                }
            }
            WorkflowLinksOverlay { board: root.clone(), dragging }
            {new_task}
            BoardDialogs {}
        }
    }
}
