//! Dragging cards and columns on the board, and what a drop does.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::use_context;
use kangentic_i18n::t;
use kangentic_shared_domain::sessions::{
    RunDrop, RunGroup, RunOrderAnchor, anchor_to_raw_position, run_drop_at,
};
use kangentic_shared_types::{
    GitPendingChangesInput, GitPendingChangesResult, Number, Swimlane, SwimlaneRole, Task,
    TaskMoveInput, TaskUnarchiveInput,
};
use kangentic_ui_kit::drag::collision::{
    closest_center, closest_corners, pointer_within, rect_intersection,
};
use kangentic_ui_kit::drag::sorting::array_move;
use kangentic_ui_kit::drag::{Collision, CollisionInput, DragEvent, DropMotion, Point, Rect};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores::workflows::WorkflowsState;
use kangentic_ui_stores::{Rows, Shared, Store, Subscription};
use kangentic_ui_stores_board::board::{
    Board, BoardState, CardRect, CompletingTask, PendingChangesInfo,
};
use kangentic_ui_stores_board::window::InProject;
use kangentic_ui_utils_board::board::board_drop_preview::{
    CARD_GAP_PX, DropCollision, DropGapInput, DropMoment, VerticalPlace, apply_drop_gap,
    clear_drop_gap_dom, close_drop_gap, drop_gap_target, get_insertion_index, lane_task_list,
    lane_tasks_for_drop, place_drop_slot, raw_drop_position, release_drop_settle, restore_position,
    settle_drop_gap,
};
use kangentic_ui_utils_board::board::board_workflow::is_locked_on_board;
use kangentic_ui_utils_board::board::column_run_groups::{
    ColumnRunGroups, arriving_run_group, card_run_state, run_group_of_column,
};
use kangentic_ui_utils_board::page::{Page, StyledElement};
use kangentic_ui_utils_text::open::OpeningToasts;
use kangentic_ui_utils_text::page::{Frames, TimerId, Timers};
use kangentic_ui_utils_text::tasks::workflow_refusal::{
    WorkflowStores, board_workflow_now, refuse_restore_if_locked, refused_board_move,
    refused_restore, show_workflow_refusal, task_stopped_now,
};

use kangentic_ui_hooks::reactive::{Live, use_effect_with, use_live};
use kangentic_ui_hooks::session_update_coalescer::SessionUpdates;
use kangentic_ui_hooks::window::{Answer, HooksWindow};

/// For this long after a drop, a change of a card's place still moves it from where it was. A gap that is
/// settled is held past it.
const SORTABLE_WAS_DRAGGING_MS: f64 = 50.0;
/// A gap whose card never comes, as after a move that failed, closes after this.
const DROP_HANDOFF_FALLBACK_MS: f64 = 1000.0;

/// What a drop asks of the window. Each function is one call.
pub trait BoardDragWindow: HooksWindow {
    /// `git.prefetchRemotes`, whose answer nobody reads.
    fn prefetch_remotes(&self, worktree_path: &str);
    /// Says that this task will probably start, so that the core fetches what it starts from.
    fn ready_base_branch(&self, task_id: &str);
    /// `git.checkPendingChanges`
    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult>;
    /// `config.git.autoCleanup`
    fn is_auto_cleanup_on(&self) -> bool;
    /// `Configs::set_column_collapsed(project_id, lane_id, false)`
    fn expand_column(&self, project_id: &str, lane_id: &str);
    /// `Workflows::clear_links`
    fn clear_workflow_links(&self);
}

/// What a drop asks of the board's store. Nobody waits for any of it. [`Board`] does it.
pub trait DropBoard {
    fn state(&self) -> Rc<BoardState>;
    fn load(&self);
    /// `project_id` is the one that was open at the drop.
    fn move_task(&self, input: TaskMoveInput, project_id: Option<String>);
    fn unarchive_task(&self, input: TaskUnarchiveInput);
    fn reorder_swimlanes(&self, ids: Vec<String>);
    /// `group_of` is there for a column with an agent limit.
    fn reorder_task(
        &self,
        task_id: &str,
        lane_id: &str,
        over_id: &str,
        group_of: Option<&dyn Fn(&str) -> RunGroup>,
    );
    fn hide_completing_task(&self, task_id: &str);
    /// Flies the card into Done. A gated one is not saved before [`Self::approve_completion`].
    fn begin_completion(&self, completing: &Shared<CompletingTask>, gated: bool);
    fn approve_completion(&self, task_id: &str);
    /// Asks whether the card may go to Done, with the work that would be lost.
    fn ask_before_done(&self, completing: &Shared<CompletingTask>, changes: PendingChangesInfo);
}

impl DropBoard for Board {
    fn state(&self) -> Rc<BoardState> {
        self.get()
    }
    fn load(&self) {
        drop(self.load_board());
    }
    fn move_task(&self, input: TaskMoveInput, project_id: Option<String>) {
        drop(Board::move_task(
            self,
            input,
            false,
            InProject::Named(project_id),
        ));
    }
    fn unarchive_task(&self, input: TaskUnarchiveInput) {
        drop(Board::unarchive_task(self, input));
    }
    fn reorder_swimlanes(&self, ids: Vec<String>) {
        drop(Board::reorder_swimlanes(self, ids, InProject::Open));
    }
    fn reorder_task(
        &self,
        task_id: &str,
        lane_id: &str,
        over_id: &str,
        group_of: Option<&dyn Fn(&str) -> RunGroup>,
    ) {
        drop(self.reorder_task_in_column(task_id, lane_id, task_id, over_id, group_of));
    }
    fn hide_completing_task(&self, task_id: &str) {
        self.set(|state| state.add_completing_task_id(task_id));
    }
    fn begin_completion(&self, completing: &Shared<CompletingTask>, gated: bool) {
        self.set_completing_task(Some(completing), gated);
    }
    fn approve_completion(&self, task_id: &str) {
        Board::approve_completion(self, task_id);
    }
    fn ask_before_done(&self, completing: &Shared<CompletingTask>, changes: PendingChangesInfo) {
        self.set(|state| state.request_done_confirm_animated(completing, changes));
    }
}

/// An element that also takes a class, which [`StyledElement`] only gives up.
pub trait ClassedElement: StyledElement {
    fn add_class(&self, class: &str);
}

/// The columns and cards as they are on the page. A pointer move writes to them itself, so that it never draws
/// the board again. Every [`Page`] with [`ClassedElement`]s is one.
pub trait DropElements {
    /// Marks the column a card is over, or takes the mark away.
    fn mark_column(&self, lane_id: &str, is_over: bool);
    /// Parts a column's cards at `slot`, and puts a picture of the dragged card there. False when the column
    /// is not on the page.
    fn part_cards(&self, lane_id: &str, lane_tasks: &[&Task], slot: usize, height: f64) -> bool;
    fn close_gap(&self, lane_id: &str);
    /// The dropped card is in the column. See [`settle_drop_gap`].
    fn settle_gap(&self);
    fn release_settle(&self);
    /// Takes away every gap, wherever it is.
    fn clear_gaps(&self);
}

impl<Doc: Page<Element: ClassedElement>> DropElements for Doc {
    fn mark_column(&self, lane_id: &str, is_over: bool) {
        // The original puts the id into the selector as it is, so an id with a quote in it finds no column.
        let Some(column) = self.query(&format!("[data-swimlane-id=\"{lane_id}\"]")) else {
            return;
        };
        if is_over {
            column.add_class("drop-highlight");
        } else {
            column.remove_class("drop-highlight");
        }
    }

    fn part_cards(&self, lane_id: &str, lane_tasks: &[&Task], slot: usize, height: f64) -> bool {
        let Some(list) = lane_task_list(self, lane_id) else {
            return false;
        };
        // The slot first: it reads the layout, and parting the cards changes it.
        place_drop_slot(&list, lane_tasks, slot, height, || {
            self.query(".drag-overlay [data-task-id]")
        });
        apply_drop_gap(&list, lane_tasks, slot, height + CARD_GAP_PX);
        true
    }

    fn close_gap(&self, lane_id: &str) {
        if let Some(list) = lane_task_list(self, lane_id) {
            close_drop_gap(&list);
        }
    }

    fn settle_gap(&self) {
        settle_drop_gap(self);
    }

    fn release_settle(&self) {
        release_drop_settle(self);
    }

    fn clear_gaps(&self) {
        clear_drop_gap_dom(self);
    }
}

/// What the board's drag works with. The root makes one and gives it as a context.
#[derive(Clone)]
pub struct BoardDragPage {
    pub window: Rc<dyn BoardDragWindow>,
    pub elements: Rc<dyn DropElements>,
    pub timers: Rc<dyn Timers>,
    pub frames: Rc<dyn Frames>,
    pub board: Rc<dyn DropBoard>,
    pub sessions: Store<SessionState>,
    pub workflows: Store<WorkflowsState>,
    pub workflow_stores: Rc<dyn WorkflowStores>,
    pub toasts: Rc<dyn OpeningToasts>,
    pub updates: SessionUpdates,
}

/// The columns drawn as a narrow strip.
pub type CollapsedLanes = Rc<HashSet<String>>;
/// The cards of the columns with an agent limit by their group, as they are drawn. The board writes them, and
/// leaves them alone during a drag.
pub type DrawnRunGroups = Rc<RefCell<Rc<ColumnRunGroups>>>;

fn role_of(lane: Option<&Swimlane>) -> Option<SwimlaneRole> {
    lane?.role.as_ref()?.known()
}

/// The column a drag moves, for the drag of a column.
fn column_id(id: &str) -> Option<&str> {
    id.strip_prefix("column:")
}

fn has_text(text: Option<&String>) -> bool {
    text.is_some_and(|text| !text.is_empty())
}

fn plain_lanes(lanes: &[Shared<Swimlane>]) -> Vec<Swimlane> {
    lanes.iter().map(|lane| Swimlane::clone(lane)).collect()
}

/// The ids the columns are sorted by.
#[must_use]
pub fn sortable_column_ids(swimlanes: &[Shared<Swimlane>]) -> Vec<String> {
    swimlanes
        .iter()
        .map(|lane| format!("column:{}", lane.id))
        .collect()
}

/// What the board was last drawn with.
#[derive(Default, Clone, PartialEq)]
pub struct BoardDragDrawn {
    pub swimlanes: Rows<Swimlane>,
    pub tasks: Rows<Task>,
    pub archived_tasks: Rows<Task>,
    pub collapsed_lanes: CollapsedLanes,
}

/// The same, with what each pointer move looks up.
#[derive(Default)]
struct Drawn {
    given: BoardDragDrawn,
    lane_ids: HashSet<String>,
    done_lane_id: Option<String>,
    lane_of_task: HashMap<String, String>,
}

impl Drawn {
    fn new(given: BoardDragDrawn) -> Self {
        let lanes = || given.swimlanes.iter();
        // An archived card counts where it is in both.
        let tasks = given.tasks.iter().chain(given.archived_tasks.iter());
        Self {
            lane_ids: lanes().map(|lane| lane.id.clone()).collect(),
            done_lane_id: lanes()
                .find(|lane| role_of(Some(lane)) == Some(SwimlaneRole::Done))
                .map(|lane| lane.id.clone()),
            lane_of_task: tasks
                .map(|task| (task.id.clone(), task.swimlane_id.clone()))
                .collect(),
            given,
        }
    }

    fn is_lane(&self, id: &str) -> bool {
        self.lane_ids.contains(id)
    }

    /// The column that a column's id or a task's is of.
    fn find_lane(&self, id: &str) -> Option<&str> {
        let own = self.lane_ids.get(id);
        own.or_else(|| self.lane_of_task.get(id))
            .map(String::as_str)
    }

    fn lane(&self, id: &str) -> Option<&Swimlane> {
        let lane = self.given.swimlanes.iter().find(|lane| lane.id == id);
        lane.map(|lane| &**lane)
    }

    fn index_of(&self, lane_id: &str) -> Option<usize> {
        self.given
            .swimlanes
            .iter()
            .position(|lane| lane.id == lane_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DropGap {
    lane_id: String,
    slot: usize,
}

#[derive(Clone)]
struct Handoff {
    lane_id: String,
    task_id: String,
}

/// The cards a drop is placed among, kept while the board's tasks stay the same.
struct LaneTasks {
    tasks: Rows<Task>,
    lane_id: String,
    active_id: String,
    in_order: Rc<Vec<Task>>,
}

/// Where a card from another column lands.
struct Arrival {
    slot: usize,
    /// Its place in a column with an agent limit.
    anchor: Option<RunOrderAnchor>,
}

struct Inner {
    page: BoardDragPage,
    run_groups: DrawnRunGroups,
    drawn: RefCell<Rc<Drawn>>,
    active_task: Live<Option<Shared<Task>>>,
    is_over_done: Cell<bool>,
    hovered_lane: RefCell<Option<String>>,
    /// The column the card came from.
    origin: RefCell<Option<String>>,
    /// The column a workflow holds the card in. It can be sorted there, and goes nowhere else.
    locked_lane: RefCell<Option<String>>,
    /// Set from the start of a drag to its end, which never comes when the board goes away meanwhile.
    is_in_flight: Cell<bool>,
    /// The column whose cards are parted now.
    gap: RefCell<Option<DropGap>>,
    /// Whether the workflow refuses the card each column. It is asked once a drag.
    refusals: RefCell<HashMap<String, bool>>,
    lane_tasks: RefCell<Option<LaneTasks>>,
    /// A drop whose gap stays open until the card is in the column.
    handoff: RefCell<Option<Handoff>>,
    fallback_timer: Cell<Option<TimerId>>,
    settle_timer: Cell<Option<TimerId>>,
    /// Goes up when a hold that waits for its frames is called off.
    hold: Cell<u64>,
}

/// The drag of a board. A clone is the same one.
///
/// A `DragArea` takes its functions by their names: [`Self::collision`], [`Self::modifier`],
/// [`Self::drop_motion`], [`Self::start`], [`Self::moved`], [`Self::over`], [`Self::end`] and [`Self::cancel`].
#[derive(Clone)]
pub struct BoardDrag(Rc<Inner>);

fn lane_tasks(
    state: &BoardState,
    lane_id: &str,
    active_id: &str,
    groups: Option<&ColumnRunGroups>,
) -> Vec<Task> {
    let in_lane = state
        .tasks
        .iter()
        .filter(|task| task.swimlane_id == lane_id);
    let in_lane: Vec<Task> = in_lane.map(|task| Task::clone(task)).collect();
    let group_of = groups.and_then(|groups| run_group_of_column(groups, lane_id));
    let group_of = group_of
        .as_ref()
        .map(|group_of| group_of as &dyn Fn(&str) -> RunGroup);
    let in_order = lane_tasks_for_drop(&in_lane, lane_id, active_id, group_of);
    in_order.into_iter().cloned().collect()
}

fn vertical(rect: Rect) -> VerticalPlace {
    VerticalPlace {
        top: rect.top,
        height: rect.height,
    }
}

fn moment_of(event: &DragEvent) -> DropMoment {
    let collisions = event.collisions.iter().map(|collision| DropCollision {
        id: collision.id.to_string(),
        place: Some(vertical(collision.rect)),
    });
    DropMoment {
        has_target: event.over.is_some(),
        ghost: Some(vertical(event.active.now)),
        collisions: collisions.collect(),
    }
}

impl BoardDrag {
    #[must_use]
    pub fn new(page: BoardDragPage, run_groups: DrawnRunGroups) -> Self {
        Self(Rc::new(Inner {
            page,
            run_groups,
            drawn: RefCell::default(),
            active_task: Live::default(),
            is_over_done: Cell::default(),
            hovered_lane: RefCell::default(),
            origin: RefCell::default(),
            locked_lane: RefCell::default(),
            is_in_flight: Cell::default(),
            gap: RefCell::default(),
            refusals: RefCell::default(),
            lane_tasks: RefCell::default(),
            handoff: RefCell::default(),
            fallback_timer: Cell::default(),
            settle_timer: Cell::default(),
            hold: Cell::default(),
        }))
    }

    /// Tells what the board shows. Everything below goes by the last of these.
    pub fn draw(&self, given: BoardDragDrawn) {
        if self.drawn().given != given {
            self.0.drawn.replace(Rc::new(Drawn::new(given)));
        }
    }

    fn drawn(&self) -> Rc<Drawn> {
        Rc::clone(&self.0.drawn.borrow())
    }

    fn page(&self) -> &BoardDragPage {
        &self.0.page
    }

    fn run_groups(&self) -> Rc<ColumnRunGroups> {
        Rc::clone(&self.0.run_groups.borrow())
    }

    /// The card that is dragged now.
    #[must_use]
    pub fn active_task(&self) -> Option<Shared<Task>> {
        self.0.active_task.get().0.clone()
    }

    fn set_active_task(&self, task: Option<Shared<Task>>) {
        self.0.active_task.set(|active| active.0 = task);
    }

    /// A card that a workflow holds goes up and down only.
    #[must_use]
    pub fn modifier(&self, by: Point) -> Point {
        if self.0.locked_lane.borrow().is_some() {
            Point { x: 0.0, ..by }
        } else {
            by
        }
    }

    /// Over Done the picture of the card goes at once, because the card flies there by itself.
    #[must_use]
    pub fn drop_motion(&self) -> DropMotion {
        if self.0.is_over_done.get() {
            DropMotion::Hide
        } else {
            DropMotion::Slide
        }
    }

    /// What the dragged card or column is over, the nearest first.
    #[must_use]
    pub fn collision(&self, input: &CollisionInput) -> Vec<Collision> {
        if column_id(&input.active).is_some() {
            return closest_corners(input);
        }
        let drawn = self.drawn();
        let is_card_of = |id: &str, lane_id: &str| {
            column_id(id).is_none() && !drawn.is_lane(id) && drawn.find_lane(id) == Some(lane_id)
        };
        let done_lane_id = drawn.done_lane_id.as_deref();
        if let Some(locked) = &*self.0.locked_lane.borrow() {
            // From Done it has nowhere to go.
            if Some(locked.as_str()) == done_lane_id {
                return Vec::new();
            }
            return closest_center(&input.only(|id| is_card_of(id, locked)));
        }
        // By the pointer, so that a card over the column beside it is not over Done.
        if let Some(done_lane_id) = done_lane_id {
            let hits = pointer_within(&input.only(|id| id == done_lane_id));
            if !hits.is_empty() {
                return hits;
            }
        }
        // By the pointer as well: a card covers more of the wide column beside a strip than of the strip. A
        // drag by keyboard has no pointer, and goes on below.
        let collapsed = &drawn.given.collapsed_lanes;
        if !collapsed.is_empty() {
            let hits = pointer_within(&input.only(|id| collapsed.contains(id)));
            if !hits.is_empty() {
                return hits;
            }
        }
        // First the column it covers most, then the nearest card in that column.
        let from_lane = drawn.find_lane(&input.active);
        let columns = input.only(|id| {
            column_id(id)
                .is_some_and(|lane_id| drawn.is_lane(lane_id) && Some(lane_id) != done_lane_id)
        });
        let hits = rect_intersection(&columns);
        if let Some(target_id) = hits.first().and_then(|hit| column_id(&hit.id)) {
            // The column itself is a target only for a card from another one. For its own it is so large that
            // it would win over the cards.
            let takes_lane = Some(target_id) != from_lane;
            return closest_center(
                &input.only(|id| is_card_of(id, target_id) || (takes_lane && id == target_id)),
            );
        }
        closest_center(&input.only(|id| drawn.is_lane(id) && Some(id) != from_lane))
    }

    /// The column shows the mark by its own style, so only the class changes.
    fn mark_column(&self, lane_id: Option<&str>) {
        let before = self.0.hovered_lane.borrow().clone();
        if before.as_deref() == lane_id {
            return;
        }
        let elements = &self.page().elements;
        if let Some(before) = before {
            elements.mark_column(&before, false);
        }
        if let Some(lane_id) = lane_id {
            elements.mark_column(lane_id, true);
        }
        self.0.hovered_lane.replace(lane_id.map(str::to_owned));
    }

    fn cancel_drop_timers(&self) {
        for timer in [&self.0.fallback_timer, &self.0.settle_timer] {
            if let Some(timer) = timer.take() {
                self.page().timers.clear_timeout(timer);
            }
        }
        self.0.hold.set(self.0.hold.get() + 1);
    }

    fn clear_drop_gap(&self) {
        self.cancel_drop_timers();
        self.0.handoff.replace(None);
        self.0.gap.replace(None);
        self.page().elements.clear_gaps();
    }

    /// The cards of a column in the order a drop counts them.
    fn lane_tasks(
        &self,
        lane_id: &str,
        active_id: &str,
        groups: &ColumnRunGroups,
    ) -> Rc<Vec<Task>> {
        let state = self.page().board.state();
        if let Some(known) = &*self.0.lane_tasks.borrow()
            && known.tasks == state.tasks
            && known.lane_id == lane_id
            && known.active_id == active_id
        {
            return Rc::clone(&known.in_order);
        }
        let in_order = Rc::new(lane_tasks(&state, lane_id, active_id, Some(groups)));
        self.0.lane_tasks.replace(Some(LaneTasks {
            tasks: state.tasks.clone(),
            lane_id: lane_id.to_owned(),
            active_id: active_id.to_owned(),
            in_order: Rc::clone(&in_order),
        }));
        in_order
    }

    /// Where the card lands, for the gap and for the drop alike. A column with an agent limit takes it into its
    /// line wherever the pointer is.
    fn arrival_at(
        &self,
        event: &DragEvent,
        lane_tasks: &[&Task],
        lane: Option<&Swimlane>,
        groups: &ColumnRunGroups,
    ) -> Arrival {
        let slot = get_insertion_index(&moment_of(event), lane_tasks);
        let group_of = lane.and_then(|lane| Some((lane, run_group_of_column(groups, &lane.id)?)));
        let Some((lane, group_of)) = group_of else {
            return Arrival { slot, anchor: None };
        };
        let page = self.page();
        let (task_id, sessions) = (&*event.active.id, page.sessions.get());
        // One restored from Done starts its agent whatever paused it.
        let is_restored = !page
            .board
            .state()
            .tasks
            .iter()
            .any(|task| task.id == task_id);
        let session = sessions.session_by_task_id.get(task_id);
        let progress = sessions.spawn_progress.get(task_id).map(String::as_str);
        let run_state = card_run_state(session.map(|session| &**session), progress);
        let group = arriving_run_group(lane.auto_spawn, run_state.paused_by_user && !is_restored);
        let RunDrop { slot, anchor } = run_drop_at(lane_tasks, group_of, slot, group);
        Arrival {
            slot,
            anchor: Some(anchor),
        }
    }

    /// Whether the workflow would refuse the card this column.
    fn is_refused(&self, task_id: &str, lane_id: &str, drawn: &Drawn) -> bool {
        if let Some(known) = self.0.refusals.borrow().get(lane_id) {
            return *known;
        }
        let page = self.page();
        let state = page.board.state();
        let find = |tasks: &Rows<Task>| tasks.iter().find(|task| task.id == task_id).cloned();
        let is_refused = if let Some(moving) = find(&state.tasks) {
            self.move_refusal(&moving, lane_id, drawn).is_some()
        } else if let Some(restoring) = find(&state.archived_tasks) {
            // It leaves Done, which is no move of a card that is on the board.
            refused_restore(&restoring, drawn.lane(lane_id), &*page.workflow_stores).is_some()
        } else {
            false
        };
        self.0
            .refusals
            .borrow_mut()
            .insert(lane_id.to_owned(), is_refused);
        is_refused
    }

    fn move_refusal(&self, task: &Task, lane_id: &str, drawn: &Drawn) -> Option<String> {
        // Without a workflow nothing is refused, and the columns need no copy.
        task.workflow_id.as_ref()?;
        let lanes = plain_lanes(&drawn.given.swimlanes);
        refused_board_move(task, lane_id, &lanes, &*self.page().workflow_stores)
    }

    /// Parts the cards of the column the card is over, where it would land. The page is written to only when
    /// the column or the place is another one.
    fn update_drop_gap(&self, event: &DragEvent) {
        let drawn = self.drawn();
        let active_id = &*event.active.id;
        let origin = self.0.origin.borrow().clone();
        let target = event
            .over
            .as_ref()
            .and_then(|over| drawn.find_lane(&over.id));
        // Only a column that could part at all is asked about.
        let is_refused = target.is_some_and(|target| {
            origin.as_deref().is_some_and(|origin| origin != target)
                && column_id(active_id).is_none()
                && self.is_refused(active_id, target, &drawn)
        });
        let input = DropGapInput {
            active_id: active_id.to_owned(),
            origin_lane_id: origin,
            target_lane_id: target.map(str::to_owned),
            done_lane_id: drawn.done_lane_id.clone(),
            locked_lane_id: self.0.locked_lane.borrow().clone(),
            refused: is_refused,
        };
        let elements = &self.page().elements;
        let previous = self.0.gap.borrow().clone();
        let Some(lane_id) = drop_gap_target(&input) else {
            if let Some(previous) = previous {
                elements.close_gap(&previous.lane_id);
                self.0.gap.replace(None);
            }
            return;
        };
        let groups = self.run_groups();
        let cards = self.lane_tasks(lane_id, active_id, &groups);
        let cards: Vec<&Task> = cards.iter().collect();
        let Arrival { slot, .. } = self.arrival_at(event, &cards, drawn.lane(lane_id), &groups);
        let gap = DropGap {
            lane_id: lane_id.to_owned(),
            slot,
        };
        if previous.as_ref() == Some(&gap) {
            return;
        }
        if let Some(previous) = previous.filter(|previous| previous.lane_id != lane_id) {
            elements.close_gap(&previous.lane_id);
        }
        let is_parted = elements.part_cards(lane_id, &cards, slot, event.active.now.height);
        self.0.gap.replace(is_parted.then_some(gap));
    }

    /// Leaves the gap open until [`Self::settle_drop_handoff`] sees the card in the column.
    fn begin_drop_handoff(&self, lane_id: String, task_id: String) {
        self.cancel_drop_timers();
        self.0.gap.replace(None);
        self.0.handoff.replace(Some(Handoff { lane_id, task_id }));
        let this = self.clone();
        let give_up = Box::new(move || {
            this.0.fallback_timer.set(None);
            this.clear_drop_gap();
        });
        let timer = self
            .page()
            .timers
            .set_timeout(DROP_HANDOFF_FALLBACK_MS, give_up);
        self.0.fallback_timer.set(Some(timer));
    }

    /// Closes the gap once the dropped card is in its column. The board calls it after each drawing, before the
    /// page shows it.
    ///
    /// `shows(lane_id, task_id)` says whether the column draws the card. `board_tasks` has every task, also the
    /// ones a filter hides.
    pub fn settle_drop_handoff(
        &self,
        shows: impl FnOnce(&str, &str) -> bool,
        board_tasks: &[Shared<Task>],
    ) {
        let handoff = self.0.handoff.borrow().clone();
        let Some(Handoff { lane_id, task_id }) = handoff else {
            return;
        };
        if !shows(&lane_id, &task_id) {
            // It is in the column, and a filter hides it. It never takes the place that is held for it.
            let is_there = |task: &Shared<Task>| task.id == task_id && task.swimlane_id == lane_id;
            if board_tasks.iter().any(is_there) {
                self.clear_drop_gap();
            }
            return;
        }
        self.0.handoff.replace(None);
        self.cancel_drop_timers();
        let page = self.page();
        page.elements.settle_gap();
        let (this, hold) = (self.clone(), self.0.hold.get());
        let is_held = move |this: &Self| this.0.hold.get() == hold;
        let release = Box::new(move || {
            this.0.settle_timer.set(None);
            let frames = Rc::clone(&this.page().frames);
            let next = Rc::clone(&frames);
            frames.request_frame(Box::new(move |_| {
                if !is_held(&this) {
                    return;
                }
                next.request_frame(Box::new(move |_| {
                    if is_held(&this) {
                        this.page().elements.release_settle();
                    }
                }));
            }));
        });
        let timer = page.timers.set_timeout(SORTABLE_WAS_DRAGGING_MS, release);
        self.0.settle_timer.set(Some(timer));
    }

    /// The board goes away, which can be in the middle of a drag.
    pub fn leave(&self) {
        self.mark_column(None);
        self.clear_drop_gap();
        if self.0.is_in_flight.replace(false) {
            self.page().updates.end_board_drag();
        }
    }

    pub fn start(&self, event: &DragEvent) {
        self.0.is_over_done.set(false);
        // A gap that is still held would keep this drag's own cards from moving.
        self.clear_drop_gap();
        self.0.refusals.take();
        self.0.lane_tasks.replace(None);
        let page = self.page();
        page.updates.begin_board_drag();
        self.0.is_in_flight.set(true);
        let id = &*event.active.id;
        let workflows = page.workflows.get();
        let focus = workflows.link_focus.as_ref();
        // The lines of the dragged card itself follow it.
        let is_own_focus = focus.is_some_and(|focus| focus.task_id == id);
        if !is_own_focus && (focus.is_some() || workflows.link_focus_loading) {
            page.window.clear_workflow_links();
        }
        self.0.locked_lane.replace(None);
        if column_id(id).is_none() && self.drawn().lane_of_task.contains_key(id) {
            self.pick_up(id);
        }
    }

    fn pick_up(&self, id: &str) {
        let page = self.page();
        let state = page.board.state();
        let find = |tasks: &Rows<Task>| tasks.iter().find(|task| task.id == id).cloned();
        let on_board = find(&state.tasks);
        // An archived card shows in Done, whatever column it names.
        let role = if let Some(task) = &on_board {
            let lane = state
                .swimlanes
                .iter()
                .find(|lane| lane.id == task.swimlane_id);
            role_of(lane.map(|lane| &**lane))
        } else {
            Some(SwimlaneRole::Done)
        };
        let Some(task) = on_board.or_else(|| find(&state.archived_tasks)) else {
            return;
        };
        let stores = &*page.workflow_stores;
        let is_locked = board_workflow_now(&task, stores).is_some_and(|workflow| {
            is_locked_on_board(&workflow, task_stopped_now(&task.id, role, stores), role)
        });
        self.0
            .locked_lane
            .replace(is_locked.then(|| task.swimlane_id.clone()));
        self.0.origin.replace(Some(task.swimlane_id.clone()));
        self.set_active_task(Some(task.clone()));
        // The card may be on its way to Done, which asks the remotes. They answer sooner when they are asked now.
        if let Some(worktree_path) = task.worktree_path.as_ref().filter(|path| !path.is_empty()) {
            page.window.prefetch_remotes(worktree_path);
        } else {
            // A task without one starts from a fetch of its base.
            page.window.ready_base_branch(&task.id);
        }
    }

    /// The card moved.
    pub fn moved(&self, event: &DragEvent) {
        self.update_drop_gap(event);
    }

    /// The card is over something else than before, or over nothing.
    pub fn over(&self, event: &DragEvent) {
        self.update_drop_gap(event);
        let Some(over) = &event.over else {
            self.mark_column(None);
            self.0.is_over_done.set(false);
            return;
        };
        if column_id(&event.active.id).is_some() {
            return;
        }
        let drawn = self.drawn();
        let target = drawn.find_lane(&over.id);
        // Done shows a drop in its own way.
        let is_done = target.is_some() && target == drawn.done_lane_id.as_deref();
        self.mark_column(target.filter(|_| !is_done));
        self.0.is_over_done.set(is_done);
    }

    fn end_drag(&self) {
        self.0.is_in_flight.set(false);
        self.page().updates.end_board_drag();
    }

    pub fn end(&self, event: &DragEvent) {
        let drawn = self.drawn();
        self.0.locked_lane.replace(None);
        let origin = self.0.origin.take();
        self.set_active_task(None);
        self.mark_column(None);
        let active_id = &*event.active.id;
        let target = event
            .over
            .as_ref()
            .and_then(|over| drawn.find_lane(&over.id));
        // The cards stay parted until the card is among them. They would close up for a moment otherwise.
        let gap = self.0.gap.borrow().clone();
        match gap {
            Some(gap) if target == Some(gap.lane_id.as_str()) => {
                self.begin_drop_handoff(gap.lane_id, active_id.to_owned());
            }
            _ => self.clear_drop_gap(),
        }
        self.end_drag();
        match (&event.over, column_id(active_id)) {
            (Some(over), Some(moved)) => self.drop_column(moved, &over.id, &drawn),
            (Some(over), None) if target.is_some() => {
                let is_over_card = over.kind == Some("task");
                self.drop_card(
                    event,
                    &over.id,
                    is_over_card,
                    target.unwrap_or_default(),
                    origin,
                    &drawn,
                );
            }
            _ if origin.is_some() => self.page().board.load(),
            _ => {}
        }
    }

    fn drop_column(&self, moved_id: &str, over_id: &str, drawn: &Drawn) {
        let Some(over_id) = column_id(over_id).filter(|over_id| *over_id != moved_id) else {
            return;
        };
        let lanes = &drawn.given.swimlanes;
        let (Some(from), Some(to)) = (drawn.index_of(moved_id), drawn.index_of(over_id)) else {
            return;
        };
        let is_to_do = |lane: &Shared<Swimlane>| role_of(Some(lane)) == Some(SwimlaneRole::Todo);
        if lanes.get(from).is_some_and(is_to_do) {
            return;
        }
        let ordered = array_move(lanes, from, to);
        if !ordered.first().is_some_and(is_to_do) {
            self.page().window.add_toast(NewToast::timed(
                ToastVariant::Warning,
                t!("Can't move To Do"),
                t!("To Do must stay the first column."),
            ));
            return;
        }
        let ids = ordered.iter().map(|lane| lane.id.clone()).collect();
        self.page().board.reorder_swimlanes(ids);
    }

    /// Opens the column a card was dropped on, when it is a strip.
    fn expand_column(&self, lane_id: &str) {
        let window = &self.page().window;
        if let Some(project_id) = window.current_project_id().filter(|id| !id.is_empty()) {
            window.expand_column(&project_id, lane_id);
        }
    }

    fn drop_card(
        &self,
        event: &DragEvent,
        over_id: &str,
        is_over_card: bool,
        target_id: &str,
        origin: Option<String>,
        drawn: &Drawn,
    ) {
        let page = self.page();
        let task_id = &*event.active.id;
        let state = page.board.state();
        let archived = state.archived_tasks.iter().find(|task| task.id == task_id);
        if let Some(archived) = archived {
            self.restore_card(event, archived, target_id, drawn);
            return;
        }
        let groups = self.run_groups();
        if origin.as_deref() == Some(target_id) {
            if !is_over_card {
                page.board.load();
                return;
            }
            let group_of = run_group_of_column(&groups, target_id);
            let group_of = group_of
                .as_ref()
                .map(|group_of| group_of as &dyn Fn(&str) -> RunGroup);
            page.board
                .reorder_task(task_id, target_id, over_id, group_of);
            return;
        }
        let task = state.tasks.iter().find(|task| task.id == task_id);
        // Asked before anything moves, so a refused card goes straight back.
        if let Some(task) = task
            && let Some(refusal) = self.move_refusal(task, target_id, drawn)
        {
            self.clear_drop_gap();
            page.board.load();
            show_workflow_refusal(task, refusal, &page.workflow_stores, &*page.toasts);
            return;
        }
        let cards = lane_tasks(&state, target_id, task_id, Some(&groups));
        let cards: Vec<&Task> = cards.iter().collect();
        let arrival = self.arrival_at(event, &cards, drawn.lane(target_id), &groups);
        let target_position = match &arrival.anchor {
            Some(anchor) => anchor_to_raw_position(&cards, anchor, None),
            None => Some(raw_drop_position(&cards, arrival.slot)),
        };
        // Read now: another project can be open when the card has landed in Done.
        let project_id = page.window.current_project_id();
        self.expand_column(target_id);
        let input = TaskMoveInput {
            task_id: task_id.to_owned(),
            target_swimlane_id: target_id.to_owned(),
            target_position,
        };
        match origin.filter(|_| drawn.done_lane_id.as_deref() == Some(target_id)) {
            Some(origin) => {
                if let Some(task) = task {
                    self.drop_on_done(event, task, input, origin, project_id);
                }
            }
            None => page.board.move_task(input, project_id),
        }
    }

    fn restore_card(&self, event: &DragEvent, task: &Shared<Task>, target_id: &str, drawn: &Drawn) {
        let page = self.page();
        if drawn.done_lane_id.as_deref() == Some(target_id) {
            return;
        }
        let lane = drawn.lane(target_id);
        if refuse_restore_if_locked(task, lane, &page.workflow_stores, &*page.toasts) {
            self.clear_drop_gap();
            page.board.load();
            return;
        }
        self.expand_column(target_id);
        let (state, groups) = (page.board.state(), self.run_groups());
        let cards = lane_tasks(&state, target_id, &task.id, Some(&groups));
        let arrival = self.arrival_at(event, &cards.iter().collect::<Vec<_>>(), lane, &groups);
        let by_position = lane_tasks(&state, target_id, &task.id, None);
        let by_position: Vec<&Task> = by_position.iter().collect();
        let position = restore_position(
            &by_position,
            &task.id,
            arrival.slot,
            arrival.anchor.as_ref(),
        );
        page.board.unarchive_task(TaskUnarchiveInput {
            id: task.id.clone(),
            target_swimlane_id: target_id.to_owned(),
            position: Some(Number::from(position)),
        });
    }

    /// Flies the card into Done, and asks meanwhile whether its worktree holds work that would be lost.
    fn drop_on_done(
        &self,
        event: &DragEvent,
        task: &Shared<Task>,
        input: TaskMoveInput,
        origin: String,
        project_id: Option<String>,
    ) {
        let page = self.page();
        // The card's own lines have no card to go to while it flies.
        let focus = page.workflows.get().link_focus.clone();
        if focus.is_some_and(|focus| focus.task_id == task.id) {
            page.window.clear_workflow_links();
        }
        // At once, so that the card never shows in its old column again.
        page.board.hide_completing_task(&task.id);
        let Rect {
            left,
            top,
            width,
            height,
        } = event.active.picked_up.moved(event.by);
        let completing = Shared::new(CompletingTask {
            task_id: input.task_id,
            target_swimlane_id: input.target_swimlane_id,
            target_position: input.target_position,
            origin_swimlane_id: origin,
            task: task.clone(),
            start_rect: CardRect {
                left,
                top,
                width,
                height,
            },
            project_id,
        });
        let worktree_path = task.worktree_path.clone().filter(|path| !path.is_empty());
        page.board
            .begin_completion(&completing, worktree_path.is_some());
        let Some(check_path) = worktree_path else {
            return;
        };
        let head_shas = [&task.pr_head_sha, &task.pr_head_local_sha];
        let head_shas = head_shas.into_iter().filter(|sha| has_text(sha.as_ref()));
        let changes = page.window.check_pending_changes(&GitPendingChangesInput {
            check_path,
            task_id: Some(task.id.clone()),
            auto_cleanup: Some(page.window.is_auto_cleanup_on()),
            pr_number: Some(task.pr_number),
            pr_state: Some(task.pr_state.clone()),
            pr_url: Some(task.pr_url.clone()),
            pr_head_shas: Some(Some(head_shas.flatten().cloned().collect())),
        });
        let board = Rc::clone(&page.board);
        page.window.spawn(Box::pin(async move {
            // When git cannot say, the user is asked.
            let changes = changes.await.unwrap_or(GitPendingChangesResult {
                has_pending_changes: true,
                uncommitted_file_count: Number::ZERO,
                unpushed_commit_count: Number::ZERO,
                current_branch: None,
            });
            if changes.has_pending_changes {
                let changes = PendingChangesInfo {
                    has_pending_changes: true,
                    uncommitted_file_count: changes.uncommitted_file_count,
                    unpushed_commit_count: changes.unpushed_commit_count,
                    current_branch: changes.current_branch,
                };
                board.ask_before_done(&completing, changes);
            } else {
                board.approve_completion(&completing.task_id);
            }
        }));
    }

    pub fn cancel(&self) {
        self.end_drag();
        self.set_active_task(None);
        self.mark_column(None);
        self.clear_drop_gap();
        self.0.locked_lane.replace(None);
        self.0.origin.replace(None);
        self.page().board.load();
    }
}

/// The drag of the board a component shows: `useBoardDragDrop`. The component is drawn again when another card
/// is dragged, or none.
#[must_use]
pub fn use_board_drag_drop(drawn: BoardDragDrawn, run_groups: &DrawnRunGroups) -> BoardDrag {
    let page = use_context::<BoardDragPage>();
    let drag = use_hook(|| BoardDrag::new(page, Rc::clone(run_groups)));
    drag.draw(drawn);
    let _ = use_live(&drag.0.active_task);
    let leaves = drag.clone();
    use_effect_with((), move |()| {
        Some(Subscription::new(move || leaves.leave()))
    });
    drag
}
