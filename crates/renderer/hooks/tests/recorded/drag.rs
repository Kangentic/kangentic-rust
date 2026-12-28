//! Dragging a panel's edge, the backlog's rows, and the board's cards and columns.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{
    ActivityState, GitPendingChangesInput, GitPendingChangesResult, Session, Swimlane, Task,
    TaskMoveInput, TaskUnarchiveInput, WorkflowSummary,
};
use kangentic_ui_hooks::datetime::LocalTime;
use kangentic_ui_hooks::panel_drag::{PanelCursor, PanelDrag, PanelDragPage, follow_panel_drag};
use kangentic_ui_hooks::session_update_coalescer::{ReloadKey, SessionUpdates};
use kangentic_ui_hooks::task_split_ratio::{
    clamp_split_ratio, displayed_split_ratio, split_ratio_from_pointer,
};
use kangentic_ui_hooks::use_backlog_drag_drop::{BacklogDrag, compute_slot_reorder};
use kangentic_ui_hooks::use_board_drag_drop::{
    BoardDrag, BoardDragDrawn, BoardDragPage, BoardDragWindow, ClassedElement, DrawnRunGroups,
    DropBoard, sortable_column_ids, use_board_drag_drop,
};
use kangentic_ui_hooks::window::{Answer, HooksWindow};
use kangentic_ui_kit::drag::collision::Target;
use kangentic_ui_kit::drag::{CollisionInput, DragEvent, DropMotion, Held, Over, Point, Rect};
use kangentic_ui_stores::sessions::SessionState;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::workflows::{LinkFocus, WorkflowsState};
use kangentic_ui_stores::{Rows, Shared, Store, Subscription, rows};
use kangentic_ui_stores_board::board::{BoardState, CompletingTask, PendingChangesInfo};
use kangentic_ui_utils_board::column_run_groups::ColumnRunGroups;
use kangentic_ui_utils_board::open::{PersistentToastInput, TimedToastInput, Toasts};
use kangentic_ui_utils_board::page::{Spawn, StyledElement as _};
use kangentic_ui_utils_text::open::{OpeningToast, OpeningToasts};
use kangentic_ui_utils_text::workflow_refusal::{TaskSessionNow, WorkflowStores};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_page::{FakeElement, FakePage};
use crate::play::{FakeWindow, play, read};
use crate::reactive::draw_twice;
use crate::samples::{backlog_task, session, swimlane, task};
use crate::sessions::updates_of;
use crate::{check, samples};

/// `look` follows each step, as in the recorder.
fn with_looks(steps: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let looked = |step| [step, vec![json!("look")]];
    steps.into_iter().flat_map(looked).collect()
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

// ---- A panel's edge ----

type Hears<Heard> = Rc<RefCell<Vec<(u32, Rc<dyn Fn(Heard)>)>>>;

#[derive(Default)]
struct PanelPage {
    window: Rc<FakeWindow>,
    next_id: Cell<u32>,
    moves: Hears<Point>,
    releases: Hears<()>,
}

impl PanelPage {
    fn hear<Heard: 'static>(&self, hears: &Hears<Heard>, run: Rc<dyn Fn(Heard)>) -> Subscription {
        let id = self.next_id.get();
        self.next_id.set(id + 1);
        hears.borrow_mut().push((id, run));
        let hears = Rc::clone(hears);
        Subscription::new(move || hears.borrow_mut().retain(|(known, _)| *known != id))
    }
}

fn tell<Heard: Copy>(hears: &Hears<Heard>, heard: Heard) {
    let runs: Vec<_> = hears
        .borrow()
        .iter()
        .map(|(_, run)| Rc::clone(run))
        .collect();
    runs.into_iter().for_each(|run| run(heard));
}

impl PanelDragPage for PanelPage {
    fn set_body_style(&self, name: &str, value: &str) {
        self.window.note(json!(["style", name, value]));
    }
    fn on_mouse_move(&self, run: Box<dyn Fn(Point)>) -> Subscription {
        self.hear(&self.moves, run.into())
    }
    fn on_mouse_up(&self, run: Box<dyn Fn()>) -> Subscription {
        self.hear(&self.releases, Rc::new(move |()| run()))
    }
}

#[test]
fn a_panel_follows_the_pointer() {
    check("panel-drag", |case| {
        let window = Rc::new(FakeWindow::default());
        let page = Rc::new(PanelPage {
            window: Rc::clone(&window),
            ..PanelPage::default()
        });
        let steps: Vec<Vec<Value>> = case.argument(0);
        play(&window, &steps, |name, values| match name {
            "press" => {
                // The press itself is the thin part, which only a browser has.
                window.note(json!(["prevented"]));
                let cursors = [PanelCursor::Column, PanelCursor::Row];
                let (moves, released) = (Rc::clone(&window), Rc::clone(&window));
                let drag = PanelDrag {
                    cursor: cursors.into_iter().find(|cursor| values[0] == cursor.css()),
                    on_move: Box::new(move |at| moves.note(json!(["moves", at.x, at.y]))),
                    on_release: Box::new(move || released.note(json!(["released"]))),
                };
                follow_panel_drag(&(Rc::clone(&page) as Rc<dyn PanelDragPage>), drag);
            }
            "move" => tell(
                &page.moves,
                Point::new(number(&values[0]), number(&values[1])),
            ),
            "up" => tell(&page.releases, ()),
            other => panic!("no step {other}"),
        })
    });
}

#[test]
fn a_split_stays_between_its_ends() {
    check("clamp-split-ratio", |case| {
        clamp_split_ratio(case.argument(0))
    });
    check("split-ratio-from-pointer", |case| {
        split_ratio_from_pointer(case.argument(0), case.argument(1), case.argument(2))
    });
    check("displayed-split-ratio", |case| {
        displayed_split_ratio(case.argument(0), case.argument(1), case.argument(2))
    });
}

// ---- The backlog ----

fn texts(ids: &[String]) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

#[test]
fn hidden_rows_keep_their_places() {
    check("slot-reorder", |case| {
        let (order, all): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        compute_slot_reorder(&texts(&order), &texts(&all))
    });
}

fn event_of(active: &str, over: Option<&str>) -> DragEvent {
    DragEvent {
        active: Held {
            id: active.into(),
            kind: None,
            picked_up: Rect::default(),
            now: Rect::default(),
        },
        over: over.map(|id| Over {
            id: id.into(),
            kind: None,
            rect: Rect::default(),
            place: None,
        }),
        collisions: Vec::new(),
        by: Point::default(),
    }
}

#[test]
fn a_backlog_row_goes_where_it_is_dropped() {
    check("backlog-drag", |case| {
        let window = Rc::new(FakeWindow::default());
        let notes = Rc::clone(&window);
        let drag = BacklogDrag::new(Rc::new(move |ids, moved| {
            notes.note(json!(["order", ids, moved]))
        }));
        let backlog = |ids: &Value| {
            let ids: Vec<String> = read(ids);
            ids.iter()
                .map(|id| Shared::new(backlog_task(&json!({ "id": id }))))
                .collect::<Vec<_>>()
        };
        let start: Value = case.argument(0);
        let shown = RefCell::new((backlog(&start["display"]), backlog(&start["all"])));
        let steps = with_looks(case.argument(1));
        play(&window, &steps, |name, values| match name {
            "start" => drag.start(&event_of(text(&values[0]), None)),
            "end" => {
                let (display, all) = &*shown.borrow();
                drag.end(
                    &event_of(text(&values[0]), values[1].as_str()),
                    display,
                    all,
                );
            }
            "cancel" => drag.cancel(),
            "rows" => drop(shown.replace((backlog(&values[0]), backlog(&values[1])))),
            "look" => {
                let item = drag.active_item(&shown.borrow().0);
                window.note(json!([
                    "drags",
                    drag.active_id(),
                    item.map(|item| item.id.clone())
                ]));
            }
            other => panic!("no step {other}"),
        })
    });
}

// ---- The board ----

impl ClassedElement for FakeElement {
    /// The recorder writes a given class down as an attribute, because its page only takes classes away.
    fn add_class(&self, class: &str) {
        self.set_attribute("added-class", class);
    }
}

#[derive(Clone, Deserialize)]
struct Place {
    id: String,
    rect: Rect,
    r#type: String,
}

impl Place {
    fn kind(&self) -> &'static str {
        let kinds = ["column", "swimlane", "task"];
        kinds.into_iter().find(|kind| *kind == self.r#type).unwrap()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BoardStart {
    lanes: Vec<Value>,
    tasks: Vec<Value>,
    archived: Vec<Value>,
    collapsed: HashSet<String>,
    groups: IndexMap<String, IndexMap<String, RunGroup>>,
    project: Option<String>,
    sessions: Vec<Value>,
    activity: HashMap<String, ActivityState>,
    progress: IndexMap<String, String>,
    summaries: Vec<WorkflowSummary>,
    links: Option<String>,
    links_loading: bool,
    auto_cleanup: bool,
    targets: Vec<Place>,
    page: Value,
}

fn tasks_of(fields: &[Value]) -> Rows<Task> {
    rows(fields.iter().map(task).collect()).into()
}

/// The stores and the main process of a scene. What the drag asks of them is written down.
struct BoardWorld {
    window: Rc<FakeWindow>,
    board: Store<BoardState>,
    sessions: Store<SessionState>,
    workflows: Store<WorkflowsState>,
    activity: HashMap<String, ActivityState>,
    summaries: Rc<Vec<WorkflowSummary>>,
    auto_cleanup: bool,
}

impl Spawn for BoardWorld {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.window.spawn(work);
    }
}

impl HooksWindow for BoardWorld {
    fn current_project_id(&self) -> Option<String> {
        self.window.current_project_id()
    }
    fn add_toast(&self, toast: NewToast) {
        self.window.add_toast(toast);
    }
    fn open_task(&self, project_id: &str, task_id: &str) {
        self.window.open_task(project_id, task_id);
    }
    fn local_time(&self) -> LocalTime {
        self.window.local_time()
    }
}

impl BoardDragWindow for BoardWorld {
    fn prefetch_remotes(&self, worktree_path: &str) {
        drop(
            self.window
                .call::<Value>("git.prefetchRemotes", &[json!(worktree_path)]),
        );
    }
    fn check_pending_changes(
        &self,
        input: &GitPendingChangesInput,
    ) -> Answer<GitPendingChangesResult> {
        self.window.call("git.checkPendingChanges", &[json!(input)])
    }
    fn is_auto_cleanup_on(&self) -> bool {
        self.auto_cleanup
    }
    fn expand_column(&self, project_id: &str, lane_id: &str) {
        self.window
            .note(json!(["collapsed", project_id, lane_id, false]));
    }
    fn clear_workflow_links(&self) {
        self.window.note(json!(["no links"]));
        self.workflows.set(|state| {
            state.link_focus = None;
            state.link_focus_loading = false;
        });
    }
}

impl DropBoard for BoardWorld {
    fn state(&self) -> Rc<BoardState> {
        self.board.get()
    }
    fn load(&self) {
        self.window.note(json!(["loads"]));
    }
    fn move_task(&self, input: TaskMoveInput, project_id: Option<String>) {
        self.window.note(json!(["moves", input, false, project_id]));
    }
    fn unarchive_task(&self, input: TaskUnarchiveInput) {
        self.window.note(json!(["restores", input]));
    }
    fn reorder_swimlanes(&self, ids: Vec<String>) {
        self.window.note(json!(["columns", ids]));
    }
    fn reorder_task(
        &self,
        task_id: &str,
        lane_id: &str,
        over_id: &str,
        group_of: Option<&dyn Fn(&str) -> RunGroup>,
    ) {
        let group = group_of.map(|group_of| group_of(over_id));
        self.window
            .note(json!(["sorts", task_id, lane_id, task_id, over_id, group]));
    }
    fn hide_completing_task(&self, task_id: &str) {
        self.window.note(json!(["hides", task_id]));
    }
    fn begin_completion(&self, completing: &Shared<CompletingTask>, gated: bool) {
        let mut line = json!(**completing);
        line["task"] = json!(completing.task.id);
        self.window.note(json!(["flies", line, gated]));
    }
    fn approve_completion(&self, task_id: &str) {
        self.window.note(json!(["approved", task_id]));
    }
    fn ask_before_done(&self, completing: &Shared<CompletingTask>, changes: PendingChangesInfo) {
        self.window
            .note(json!(["asks", completing.task_id, changes]));
    }
}

impl WorkflowStores for BoardWorld {
    fn current_project_id(&self) -> Option<String> {
        self.window.current_project_id()
    }
    fn summaries(&self) -> Rc<Vec<WorkflowSummary>> {
        Rc::clone(&self.summaries)
    }
    fn home_summaries(&self) -> Rc<IndexMap<String, Vec<WorkflowSummary>>> {
        Rc::default()
    }
    fn session_of_task(&self, task_id: &str) -> Option<TaskSessionNow> {
        let sessions = self.sessions.get();
        let session = sessions.session_by_task_id.get(task_id)?;
        Some(TaskSessionNow {
            status: session.status,
            activity: self.activity.get(&session.id).copied(),
        })
    }
    fn is_starting(&self, task_id: &str) -> bool {
        self.sessions.get().spawn_progress.contains_key(task_id)
    }
    fn open_workflow(&self, home_project_id: &str, workflow_id: &str, task_id: Option<&str>) {
        self.window
            .note(json!(["workflow", home_project_id, workflow_id, task_id]));
    }
    fn show_links(&self, task_id: &str, home_project_id: &str, workflow_id: &str) {
        self.window
            .note(json!(["links", task_id, home_project_id, workflow_id]));
    }
}

fn no_such_toast() -> ! {
    unreachable!("a refusal says so in one toast that opens the workflow")
}

impl Toasts for BoardWorld {
    fn add_toast(&self, _toast: TimedToastInput) {
        no_such_toast()
    }
    fn add_persistent_toast(&self, _toast: PersistentToastInput) -> String {
        no_such_toast()
    }
    fn dismiss_toast(&self, _id: &str) {
        no_such_toast()
    }
    fn is_toast_shown(&self, _id: &str) -> bool {
        no_such_toast()
    }
}

impl OpeningToasts for BoardWorld {
    fn add_opening_toast(&self, toast: OpeningToast) {
        assert!(!toast.is_persistent);
        self.window.note(json!(["toast", toast.toast]));
        (toast.on_open)();
    }
}

fn link_focus(task_id: String) -> Shared<LinkFocus> {
    let detail = json!({
        "workflow": samples::workflow(), "homeProjectId": "p", "tasks": [], "links": [], "projectNames": {},
        "boardEnds": {}, "startedWaiters": [],
    });
    Shared::new(LinkFocus {
        task_id,
        home_project_id: "p".to_owned(),
        detail: Shared::new(read(&detail)),
        kept: false,
    })
}

/// One scene. It does what the drag area does between the pointer and the board.
struct BoardScene {
    window: Rc<FakeWindow>,
    world: Rc<BoardWorld>,
    context: BoardDragPage,
    drag: BoardDrag,
    page: FakePage,
    updates: SessionUpdates,
    drawn: RefCell<BoardDragDrawn>,
    targets: RefCell<Vec<Place>>,
    event: RefCell<Option<DragEvent>>,
}

impl BoardScene {
    fn new(start: BoardStart) -> Self {
        let window = Rc::new(FakeWindow::default());
        window.project.replace(start.project);
        let swimlanes: Rows<Swimlane> = rows(start.lanes.iter().map(swimlane).collect()).into();
        let drawn = BoardDragDrawn {
            swimlanes,
            tasks: tasks_of(&start.tasks),
            archived_tasks: tasks_of(&start.archived),
            collapsed_lanes: Rc::new(start.collapsed),
        };
        let board = Store::<BoardState>::default();
        board.set(|state| {
            state.swimlanes = drawn.swimlanes.clone();
            state.tasks = drawn.tasks.clone();
            state.archived_tasks = drawn.archived_tasks.clone();
        });
        let sessions = Store::<SessionState>::default();
        sessions.set(|state| {
            let by_task = |fields: &Value| {
                let session: Session = session(fields);
                (session.task_id.clone(), Shared::new(session))
            };
            state.session_by_task_id = Shared::new(start.sessions.iter().map(by_task).collect());
            state.spawn_progress = Shared::new(start.progress);
        });
        let workflows = Store::<WorkflowsState>::default();
        workflows.set(|state| {
            state.link_focus = start.links.map(link_focus);
            state.link_focus_loading = start.links_loading;
        });
        let world = Rc::new(BoardWorld {
            window: Rc::clone(&window),
            board,
            sessions: sessions.clone(),
            workflows: workflows.clone(),
            activity: start.activity,
            summaries: Rc::new(start.summaries),
            auto_cleanup: start.auto_cleanup,
        });
        let (page, updates) = (FakePage::new(start.page), updates_of(&window));
        let groups: ColumnRunGroups = start.groups;
        let run_groups: DrawnRunGroups = Rc::new(RefCell::new(Rc::new(groups)));
        let context = BoardDragPage {
            window: Rc::clone(&world) as _,
            elements: Rc::new(page.clone()),
            timers: Rc::clone(&window) as _,
            frames: Rc::clone(&window) as _,
            board: Rc::clone(&world) as _,
            sessions,
            workflows,
            workflow_stores: Rc::clone(&world) as _,
            toasts: Rc::clone(&world) as _,
            updates: updates.clone(),
        };
        let drag = BoardDrag::new(context.clone(), run_groups);
        drag.draw(drawn.clone());
        Self {
            window,
            world,
            context,
            drag,
            page,
            updates,
            drawn: RefCell::new(drawn),
            targets: RefCell::new(start.targets),
            event: RefCell::default(),
        }
    }

    fn start(&self, id: &str) {
        let targets = self.targets.borrow();
        let rect = targets.iter().find(|target| target.id == id).unwrap().rect;
        let mut event = event_of(id, None);
        (event.active.picked_up, event.active.now) = (rect, rect);
        self.drag.start(&event);
        self.event.replace(Some(event));
    }

    fn move_to(&self, x: f64, y: f64, by_key: bool) {
        let Held { id, picked_up, .. } = self.event.borrow().as_ref().unwrap().active.clone();
        let by = self.drag.modifier(Point::new(x, y));
        let now = picked_up.moved(by);
        let targets = self.targets.borrow();
        let target = |place: &Place| Target {
            id: place.id.as_str().into(),
            rect: place.rect,
        };
        let collisions = self.drag.collision(&CollisionInput {
            active: id.clone(),
            dragged: now,
            targets: targets.iter().map(target).collect(),
            pointer: (!by_key).then(|| picked_up.center() + Point::new(x, y)),
        });
        let nearest = collisions.first();
        let nearest =
            nearest.and_then(|nearest| targets.iter().find(|target| *target.id == *nearest.id));
        let over = nearest.map(|target| Over {
            id: target.id.as_str().into(),
            kind: Some(target.kind()),
            rect: target.rect,
            place: None,
        });
        let ids: Vec<&str> = collisions.iter().map(|collision| &*collision.id).collect();
        self.window.note(json!(["near", ids]));
        let event = DragEvent {
            active: Held {
                id,
                kind: None,
                picked_up,
                now,
            },
            over,
            collisions,
            by,
        };
        let before = self.event.replace(Some(event.clone()));
        self.drag.moved(&event);
        let id_of = |event: &DragEvent| event.over.as_ref().map(|over| over.id.clone());
        if before.as_ref().and_then(id_of) != id_of(&event) {
            self.drag.over(&event);
        }
    }

    fn look(&self) {
        let motion = match self.drag.drop_motion() {
            DropMotion::Hide => "hide",
            DropMotion::Slide => "slide",
        };
        self.window.note(json!([
            "shows",
            self.drag.active_task().map(|task| task.id.clone()),
            self.updates.is_board_drag_active(),
            self.drag.modifier(Point::new(7.0, 9.0)),
            motion,
            sortable_column_ids(&self.drawn.borrow().swimlanes),
        ]));
        self.window.note(json!(["page", self.page.take_log()]));
    }

    fn act(&self, name: &str, values: &[Value]) {
        match name {
            "start" => self.start(text(&values[0])),
            "to" => self.move_to(number(&values[0]), number(&values[1]), values[2] == true),
            "drop" => self.drag.end(self.event.borrow().as_ref().unwrap()),
            "cancel" => self.drag.cancel(),
            "targets" => drop(self.targets.replace(read(&values[0]))),
            "tasks" => {
                let tasks = tasks_of(values[0].as_array().unwrap());
                self.world.board.set(|state| state.tasks = tasks.clone());
                self.drawn.borrow_mut().tasks = tasks;
                self.drag.draw(self.drawn.borrow().clone());
            }
            "lands" => {
                let lanes: HashMap<String, Vec<String>> = read(&values[0]);
                let shows = |lane: &str, id: &str| {
                    lanes
                        .get(lane)
                        .is_some_and(|ids| ids.iter().any(|own| own == id))
                };
                let tasks = self.drawn.borrow().tasks.clone();
                self.drag.settle_drop_handoff(shows, &tasks);
            }
            "reload" => {
                let window = Rc::clone(&self.window);
                let reload = move || window.note(json!(["reloaded"]));
                self.updates.enqueue_reload(ReloadKey::Board, reload);
            }
            "leave" => self.drag.leave(),
            "look" => self.look(),
            other => unreachable!("{other}"),
        }
    }
}

#[test]
fn a_card_or_column_goes_where_it_is_dropped() {
    check("board-drag", |case| {
        let scene = BoardScene::new(case.argument(0));
        let steps = with_looks(case.argument(1));
        play(&scene.window, &steps, |name, values| {
            scene.act(name, values)
        })
    });
}

#[test]
fn the_drag_of_the_board_is_drawn() {
    let cases = kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "board-drag");
    let scene = BoardScene::new(cases[0].argument(0));
    let drawn = scene.drawn.take();
    let groups = DrawnRunGroups::default();
    draw_twice(
        |dom| dom.with_root_context(scene.context),
        move || {
            let drag = use_board_drag_drop(drawn.clone(), &groups);
            assert!(drag.active_task().is_none());
        },
    );
}
