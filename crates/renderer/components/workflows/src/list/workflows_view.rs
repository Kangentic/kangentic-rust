//! One workflow: its bar, its agent, its canvas and the panel beside it, with the dialogs they open.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::FutureExt;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::workflows::refusals;
use kangentic_shared_types::{
    ConfigPatch, PlanApproval, SwimlaneRole, Task, WorkflowDeleteOptions, WorkflowDetail,
    WorkflowDraftTask, WorkflowSummary, WorkflowTaskInput, WorkflowTaskPlace,
    WorkflowTaskRunSettings,
};
use kangentic_ui_board::board_page::lane_role;
use kangentic_ui_board::task_menus::delete_task_dialog::DeleteTaskDialog;
use kangentic_ui_common::overlays::context_menu_placement::Pointer;
use kangentic_ui_common::page::{SizeWatch, use_element_ref};
use kangentic_ui_dialogs::new_task_dialog::{NewTaskDialog, NewTaskWorkflow, use_close_form};
use kangentic_ui_dialogs::workflow_task_form::WorkflowTaskInitial;
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error, ipc_error_was_reported};
use kangentic_ui_hooks::reactive::{use_memo_with, use_store};
use kangentic_ui_pop_out::app::use_pop_out_app;
use kangentic_ui_pop_out::read_descriptor::read_pop_out_descriptor;
use kangentic_ui_stores::toasts::{Callback as ToastCallback, NewToast};
use kangentic_ui_stores::workflows::summary_of;
use kangentic_ui_stores::workflows_page::WorkflowsPageView;
use kangentic_ui_stores_board::screen::{BOARD, use_effect_on, use_shown};
use kangentic_ui_stores_board::window::ToastVariant;
use kangentic_ui_stores_board::{BoardState, Shared};
use kangentic_window_api::messages::tasks;
use serde_json::{Map, Value, json};

use crate::app::{WorkflowsApp, use_workflows_app};
use crate::canvas::workflow_canvas::{MoveCards, WorkflowCanvas};
use crate::canvas::workflow_card_menu::{TaskToDelete, WorkflowCardMenu};
use crate::canvas::workflow_graph::{DONE_COLOR_FALLBACK, find_task, first_in_run_order};
use crate::canvas::workflow_layout::Point;
use crate::detail::use_workflows_detail_ownership::request_workflows_detail;
use crate::detail::workflow_agent_pane::{
    WORKFLOW_CANVAS_MIN_WIDTH, WorkflowAgentPane, use_stored_width, workflow_agent_pane_docked_min,
    workflow_agent_pane_width,
};
use crate::detail::workflow_back::{go_to_workflow_back_target, workflows_page_back_blocked};
use crate::detail::workflow_breadcrumb::{
    FirstCrumbInput, first_crumb_back_target, page_back_target, resolve_first_crumb,
};
use crate::detail::workflow_dialogs::{
    DeleteWorkflowDialog, RemoveTaskDialog, RenameWorkflowDialog, StartWorkflowDialog, WaiterLine,
};
use crate::detail::workflow_header::WorkflowHeader;
use crate::detail::workflow_inspector::{InspectorActions, LinkChange, WorkflowInspector};
use crate::list::no_workflows_illustration::NoWorkflowsIllustration;
use crate::list::show_project_board::show_project_board;

/// The dialog that is open.
#[derive(Clone, PartialEq)]
enum ViewDialog {
    Start,
    Delete,
    Rename,
    Remove { key: String },
    AddTask,
    EditPlanned { key: String },
    DeleteTask(TaskToDelete),
}

/// What an empty canvas says.
#[component]
fn EmptyWorkflowWelcome() -> Element {
    let steps = [
        t!("Tell the workflow agent what to build, and it plans the tasks."),
        t!("Review the plan, and click a task to change its route or blockers."),
        t!("Press Start and the tasks run automatically in order until complete."),
    ];
    rsx! {
        div {
            class: "pointer-events-none absolute inset-0 overflow-hidden",
            "data-testid": "workflow-canvas-welcome",
            div { class: "absolute left-1/2 top-[47%] flex w-max max-w-full -translate-x-1/2 -translate-y-1/2 flex-col items-center px-4",
                NoWorkflowsIllustration {}
                div {
                    class: "mt-[18px] text-lg font-semibold text-fg",
                    "data-testid": "workflow-canvas-welcome-title",
                    {t!("Nothing planned yet")}
                }
                ol { class: "mt-3 flex flex-col gap-2",
                    for (index , step) in steps.into_iter().enumerate() {
                        li {
                            key: "{index}",
                            class: "flex items-start gap-2.5",
                            "data-testid": "workflow-canvas-welcome-step",
                            span { class: "flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-fg-faint/20 text-[11px] font-semibold text-fg-muted",
                                "{index + 1}"
                            }
                            span { class: "text-sm leading-5 text-fg-muted", {step} }
                        }
                    }
                }
            }
        }
    }
}

/// Says that a task is still there, and why.
fn report_delete_failure(app: &WorkflowsApp, gone: &TaskToDelete, error: &CaughtError) {
    let message = t!(
        "\"{taskTitle}\": {reason}",
        taskTitle = gone.task.title.as_str(),
        reason = as_sentence(&describe_ipc_error(error, None))
    );
    let (page, project_id, task_id) = (
        app.board.clone(),
        gone.project_id.clone(),
        gone.task.id.clone(),
    );
    app.board.toasts.add_toast(NewToast {
        reported: ipc_error_was_reported(error),
        on_open: Some(ToastCallback::new(move || {
            page.open_task(&project_id, &task_id)
        })),
        ..NewToast::timed(ToastVariant::Warning, t!("Couldn't delete task"), message)
    });
}

/// Deletes a task for good. One of the open board loses its agent first, and leaves that board at once.
fn delete_workflow_task(app: &WorkflowsApp, gone: TaskToDelete) {
    let this = app.clone();
    drop(app.board.start(async move {
        let board = &this.board;
        if board.project_id().as_ref() != Some(&gone.project_id) {
            let deleted = board.ask(tasks::Delete {
                id: gone.task.id.clone(),
                project_id: Some(gone.project_id.clone()),
            });
            if let Err(error) = deleted.await {
                report_delete_failure(&this, &gone, &error);
            }
            return;
        }
        let session = board
            .sessions
            .get()
            .session_by_task_id
            .get(&gone.task.id)
            .map(|session| session.id.clone());
        if let Some(session) = session
            && let Err(error) = board.session_replica.kill_session(&session).await
        {
            report_delete_failure(&this, &gone, &error);
            return;
        }
        // The board says itself when this fails.
        let _ = board.board.delete_task(&gone.task.id).await;
    }));
}

/// The parts of a planned task that its form starts with.
/// It opens on `board_id`, the board its columns are read from, and not on the one it names itself.
fn form_of(planned: &WorkflowDraftTask, board_id: Option<String>) -> WorkflowTaskInitial {
    WorkflowTaskInitial {
        title: planned.title.clone(),
        description: planned.description.clone(),
        labels: planned.labels.clone(),
        priority: planned.priority,
        project_id: planned.project_id.clone(),
        board_id,
        existing_task_id: planned.existing_task_id.clone(),
        run_settings: WorkflowTaskRunSettings {
            base_branch: planned.base_branch.clone(),
            use_worktree: planned.use_worktree,
            run_mode: planned.run_mode.clone(),
            profile_id: planned.profile_id.clone(),
            agent_override: planned.agent_override.clone(),
            model_override: planned.model_override.clone(),
            effort_override: planned.effort_override.clone(),
            permission_mode: planned.permission_mode.clone(),
        },
    }
}

/// What the form gives, as a change of a planned task.
fn as_edit(input: &WorkflowTaskInput) -> Map<String, Value> {
    match serde_json::to_value(input) {
        Ok(Value::Object(edit)) => edit,
        _ => Map::new(),
    }
}

/// Whether the agent's pane lies over the canvas, because the view is too narrow for both. It is drawn again only
/// when that changes, not for each pixel.
fn use_pane_floats(
    row: &kangentic_ui_common::page::ElementRef,
    docked_min: f64,
) -> (bool, Callback<()>) {
    let mut floats = use_signal(|| false);
    let row_width = use_hook(|| Rc::new(Cell::new(f64::INFINITY)));
    let needed = use_hook(|| Rc::new(Cell::new(docked_min)));
    let watch = use_hook(|| Rc::new(RefCell::new(None::<SizeWatch>)));
    let decide = use_hook(|| {
        let (row_width, needed) = (row_width.clone(), needed.clone());
        Callback::new(move |()| {
            let now = row_width.get() < needed.get();
            if *floats.peek() != now {
                floats.set(now);
            }
        })
    });
    use_effect_on(docked_min.to_bits(), move |_| {
        needed.set(docked_min);
        decide.call(());
    });
    let row = row.clone();
    let start = use_callback(move |()| {
        let Some(element) = row.get() else { return };
        let row_width = row_width.clone();
        let measured = element.clone();
        let measure = move || {
            row_width.set(measured.get_bounding_client_rect().width());
            decide.call(());
        };
        measure();
        let sizes = SizeWatch::new(measure);
        if let Some(sizes) = &sizes {
            sizes.watch(&element);
        }
        *watch.borrow_mut() = sizes;
    });
    (floats(), start)
}

/// What decides whether the first task gets picked by itself.
#[derive(Default)]
struct Picking {
    opened_workflow: Option<String>,
    /// The workflow that was drawn last, and how many tasks it had.
    seen: Option<(String, usize)>,
    /// The task that was picked last. `None` once a person let go of it.
    last_key: Option<String>,
}

impl Picking {
    /// Whether to pick the first task now: the workflow opens, its first cards land, or the picked task is gone.
    fn picks_first(&mut self, detail: &WorkflowDetail, has_pick: bool) -> bool {
        let workflow_id = &detail.workflow.id;
        let task_count = detail.tasks.len();
        let opening = self.opened_workflow.as_ref() != Some(workflow_id);
        self.opened_workflow = Some(workflow_id.clone());
        let seen = self.seen.replace((workflow_id.clone(), task_count));
        let first_cards_landed = !opening
            && task_count > 0
            && seen.is_some_and(|(seen_id, count)| seen_id == *workflow_id && count == 0);
        if has_pick {
            return false;
        }
        let last_key = self.last_key.as_deref();
        let vanished = last_key.is_some_and(|key| find_task(detail, key).is_none());
        if !opening && !vanished && !first_cards_landed {
            return false;
        }
        self.last_key = None;
        true
    }
}

/// The search as it compares: `#12` finds task 12 too.
fn trimmed_find(query: &str) -> String {
    let query = js::trim(query).to_lowercase();
    query.strip_prefix('#').map_or(query.clone(), str::to_owned)
}

/// The tasks the search finds. `None` without one.
fn keys_found(detail: &WorkflowDetail, find: &str) -> Option<Rc<HashSet<String>>> {
    if find.is_empty() {
        return None;
    }
    let found = detail.tasks.iter().filter(|task| {
        let display_id = task.task.as_ref().map(|task| task.display_id.to_string());
        task.title.to_lowercase().contains(find) || display_id.as_deref() == Some(find)
    });
    Some(Rc::new(found.map(|task| task.key.clone()).collect()))
}

/// What the board that is open says about a workflow.
#[derive(Debug, Clone, PartialEq)]
struct OnBoard {
    todo_lane_id: Option<String>,
    done_color: Option<String>,
    has_task: bool,
    /// The task the workflow was made from, while it is in To Do.
    source_task_label: Option<String>,
}

/// `home_board_id` is the board Start makes the planned tasks on. Before a workflow is read, it is the first one.
fn on_board(
    state: &BoardState,
    workflow_id: &Option<String>,
    source_task_id: Option<&str>,
    home_board_id: Option<&str>,
) -> OnBoard {
    let first_board_id = || state.swimlanes.first().map(|lane| lane.board_id.as_str());
    let home_board_id = home_board_id.or_else(first_board_id);
    let lane = |role| {
        let mut lanes = state.swimlanes.iter();
        lanes.find(|lane| {
            Some(lane.board_id.as_str()) == home_board_id && lane_role(lane) == Some(role)
        })
    };
    // The card it was made from can be on any board.
    let is_to_do = |lane_id: &String| {
        let mut lanes = state.swimlanes.iter();
        lanes.any(|lane| lane.id == *lane_id && lane_role(lane) == Some(SwimlaneRole::Todo))
    };
    let source = source_task_id.filter(|id| !id.is_empty());
    let source = source.and_then(|id| state.tasks.iter().find(|task| task.id == id));
    let source = source.filter(|task| is_to_do(&task.swimlane_id));
    OnBoard {
        todo_lane_id: lane(SwimlaneRole::Todo).map(|lane| lane.id.clone()),
        done_color: lane(SwimlaneRole::Done).map(|lane| lane.color.clone()),
        has_task: state
            .tasks
            .iter()
            .any(|task| task.workflow_id == *workflow_id),
        source_task_label: source.map(|task| format!("#{}", task.display_id)),
    }
}

fn use_on_board(
    workflow_id: Option<String>,
    source_task_id: Option<String>,
    home_board_id: Option<String>,
) -> OnBoard {
    use_shown(
        &BOARD,
        (workflow_id, source_task_id, home_board_id),
        |state, (workflow_id, source_task_id, home_board_id)| {
            on_board(
                state,
                workflow_id,
                source_task_id.as_deref(),
                home_board_id.as_deref(),
            )
        },
    )
}

#[component]
pub fn WorkflowsView() -> Element {
    let app = use_workflows_app();
    let workflows = app.board.workflows.clone();
    let detail = use_store(workflows.store(), |state| state.detail.clone());
    let selected = use_store(workflows.store(), |state| {
        summary_of(&state.entries, state.selected_workflow_id.as_deref()).cloned()
    });
    let selected_id = use_store(workflows.store(), |state| {
        state.selected_workflow_id.clone()
    });
    let selected_id = selected_id.filter(|id| !id.is_empty());
    let home_project_id = use_store(workflows.store(), |state| state.view_project_id.clone());
    let selected_task_key = use_store(workflows.store(), |state| state.selected_task_key.clone());
    let origin = use_store(app.board.workflows_page.store(), |state| {
        state.origin.clone()
    });
    let current_project_id = use_store(app.board.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let projects = use_store(app.board.projects.store(), |state| state.projects.clone());
    let current = current_project_id.clone();
    let is_listed_here = use_store(workflows.store(), move |state| {
        let (Some(current), Some(selected)) = (&current, &state.selected_workflow_id) else {
            return false;
        };
        let mut entries = state.entries.iter();
        entries
            .find(|entry| entry.summary.workflow.id == *selected)
            .is_some_and(|entry| entry.project_ids.contains(current))
    });
    let mut find = use_signal(|| (selected_id.clone(), String::new()));
    let mut dialog = use_signal(|| None::<ViewDialog>);
    let mut card_menu = use_signal(|| None::<(String, Pointer)>);
    let plan_held = app
        .others
        .use_workflow_agent_working(selected_id.as_deref());

    let pane_width = workflow_agent_pane_width(use_stored_width());
    let body_row = use_element_ref();
    let (pane_floats, watch_row) =
        use_pane_floats(&body_row, workflow_agent_pane_docked_min(pane_width));

    use_effect_on((), {
        let workflows = workflows.clone();
        move |()| {
            if !workflows.get().entries_loaded {
                drop(workflows.load_all_workflows());
            }
        }
    });

    // Another window can delete the workflow. It was in the list, and then it is not.
    let seen_in_list = use_hook(|| Rc::new(Cell::new(None::<String>)));
    use_effect_on((selected.is_some(), selected_id.clone()), {
        let page = app.board.workflows_page.clone();
        move |(is_listed, selected_id)| {
            let Some(selected_id) = selected_id else {
                return;
            };
            if *is_listed {
                seen_in_list.set(Some(selected_id.clone()));
                return;
            }
            let seen = seen_in_list.take();
            if seen.as_ref() == Some(selected_id) {
                page.show_list();
            } else {
                seen_in_list.set(seen);
            }
        }
    });

    // The search belongs to one workflow.
    use_effect_on(selected_id.clone(), move |selected_id| {
        if find.peek().0 != *selected_id {
            find.set((selected_id.clone(), String::new()));
        }
    });
    let find_query = {
        let (of, query) = &*find.read();
        if *of == selected_id {
            query.clone()
        } else {
            String::new()
        }
    };

    let source_task_id = selected
        .as_ref()
        .and_then(|summary| summary.workflow.source_task_id.clone());
    let home_board_id = detail
        .as_ref()
        .and_then(|detail| detail.home_board_id.clone());
    let on_board = use_on_board(selected_id.clone(), source_task_id, home_board_id);
    // The store has the columns of one project, and the workflow can be another's.
    let done_column_color = on_board
        .done_color
        .clone()
        .or_else(|| {
            let detail = detail.as_ref()?;
            let ends = detail.board_ends.get(detail.home_board_id.as_ref()?)?;
            ends.done.as_ref()?.color.clone()
        })
        .unwrap_or_else(|| DONE_COLOR_FALLBACK.to_owned());
    let visible_keys = use_memo_with(
        (detail.clone(), trimmed_find(&find_query)),
        |(detail, find)| detail.as_ref().and_then(|detail| keys_found(detail, find)),
    );

    let picking = use_hook(|| Rc::new(RefCell::new(Picking::default())));
    let select_task_by_hand = use_callback({
        let (picking, workflows) = (picking.clone(), workflows.clone());
        move |key: Option<String>| {
            if key.is_none() {
                picking.borrow_mut().last_key = None;
            }
            workflows.set(|state| state.select_task(key.as_deref()));
        }
    });
    use_effect_on(selected_task_key.clone(), {
        let picking = picking.clone();
        move |key| {
            if key.is_some() {
                picking.borrow_mut().last_key.clone_from(key);
            }
        }
    });
    use_effect_on(
        (
            detail.clone(),
            selected_id.clone(),
            selected_task_key.clone(),
            visible_keys.clone(),
        ),
        {
            let workflows = workflows.clone();
            move |(detail, selected_id, selected_task_key, visible_keys)| {
                let detail = detail.as_ref();
                let detail =
                    detail.filter(|detail| Some(&detail.workflow.id) == selected_id.as_ref());
                let Some(detail) = detail else { return };
                let picks = picking
                    .borrow_mut()
                    .picks_first(detail, selected_task_key.is_some());
                if !picks {
                    return;
                }
                if let Some(first) = first_in_run_order(detail, visible_keys.as_deref()) {
                    workflows.set(|state| state.select_task(Some(&first)));
                }
            }
        },
    );

    let open_task = use_callback({
        let app = app.clone();
        move |key: String| {
            let state = app.board.workflows.get();
            let Some(view_task) = state
                .detail
                .as_ref()
                .and_then(|detail| find_task(detail, &key))
            else {
                return;
            };
            match &view_task.task {
                Some(task) => {
                    let initial_edit = view_task.place == WorkflowTaskPlace::Todo;
                    request_workflows_detail(&app, &view_task.project_id, &task.id, initial_edit);
                }
                None if view_task.planned.is_some() => {
                    dialog.set(Some(ViewDialog::EditPlanned { key }));
                }
                None => {}
            }
        }
    });
    let pop_out = use_pop_out_app();
    let detached = read_pop_out_descriptor(&*pop_out.page).is_some();

    let delete_task = use_callback({
        let app = app.clone();
        move |gone: TaskToDelete| {
            if app.board.configs.get().config.skip_delete_confirm {
                delete_workflow_task(&app, gone);
            } else {
                dialog.set(Some(ViewDialog::DeleteTask(gone)));
            }
        }
    });
    let show_card_menu = use_callback({
        let workflows = workflows.clone();
        move |(key, at): (String, Point)| {
            let state = workflows.get();
            let detail = state.detail.as_ref();
            let view_task = detail.and_then(|detail| find_task(detail, &key));
            if view_task.is_some_and(|view_task| view_task.task.is_some()) {
                card_menu.set(Some((key, Pointer { x: at.x, y: at.y })));
            }
        }
    });
    let move_cards = use_hook(|| {
        let workflows = workflows.clone();
        MoveCards::new(move |positions, target| {
            let state = workflows.get();
            let is_shown = state.selected_workflow_id.as_ref() == Some(&target.workflow_id)
                && state.view_project_id.as_ref() == Some(&target.home_project_id);
            if is_shown {
                drop(workflows.set_positions(Some(&positions)));
            } else {
                drop(workflows.set_positions_in(
                    &target.home_project_id,
                    &target.workflow_id,
                    &positions,
                ));
            }
        })
    });
    let link = use_callback({
        let app = app.clone();
        move |(blocker_key, blocked_key): (String, String)| {
            let workflows = app.board.workflows.clone();
            let linked_in = workflows.get().selected_workflow_id.clone();
            let linked = workflows.set_link(&blocker_key, &blocked_key, true);
            drop(app.board.start(async move {
                if linked.await && workflows.get().selected_workflow_id == linked_in {
                    workflows.set(|state| state.select_task(Some(&blocked_key)));
                }
            }));
        }
    });

    let actions = InspectorActions {
        onselecttask: use_callback(move |key| select_task_by_hand.call(Some(key))),
        onopentask: open_task,
        onrequestremove: use_callback(move |key| dialog.set(Some(ViewDialog::Remove { key }))),
        onsetroute: use_callback({
            let workflows = workflows.clone();
            move |(key, columns): (String, Vec<String>)| drop(workflows.set_route(&key, &columns))
        }),
        onsetwait: use_callback({
            let workflows = workflows.clone();
            move |(key, columns): (String, Vec<String>)| drop(workflows.set_wait(&key, &columns))
        }),
        onsetlink: use_callback({
            let workflows = workflows.clone();
            move |change: LinkChange| {
                drop(workflows.set_link(&change.blocker_key, &change.blocked_key, change.linked));
            }
        }),
        onrefuse: use_callback({
            let toasts = app.board.toasts.clone();
            move |message| {
                toasts.add_toast(NewToast::timed(
                    ToastVariant::Warning,
                    t!("Route step refused"),
                    message,
                ));
            }
        }),
        onopenworkflow: None,
        onsettaskplanapproval: Some(use_callback({
            let workflows = workflows.clone();
            move |(key, next): (String, Option<PlanApproval>)| {
                drop(workflows.set_task_plan_approval(&key, next));
            }
        })),
    };

    let first_crumb = match (&home_project_id, &selected_id) {
        (Some(home_project_id), Some(_)) if !home_project_id.is_empty() => {
            let names = projects.iter();
            resolve_first_crumb(&FirstCrumbInput {
                origin,
                detached,
                current_project_id,
                home_project_id: home_project_id.clone(),
                project_names: names
                    .map(|project| (project.id.clone(), project.name.clone()))
                    .collect(),
                workflow_on_current_board: on_board.has_task || is_listed_here,
            })
        }
        _ => None,
    };
    use_effect_on((selected_id.clone(), detached), {
        let app = app.clone();
        move |(selected_id, detached)| {
            selected_id.as_ref()?;
            let (this, detached) = (app.clone(), *detached);
            Some(app.page_backs.register(Rc::new(move || {
                if workflows_page_back_blocked(&this) {
                    return false;
                }
                let page = this.board.workflows_page.get();
                if !matches!(page.view, WorkflowsPageView::Workflow { .. }) {
                    return false;
                }
                let known = this.board.projects.get();
                let target = page_back_target(page.origin.as_ref(), detached, |project_id| {
                    known
                        .projects
                        .iter()
                        .any(|project| project.id == project_id)
                });
                go_to_workflow_back_target(&this, &target);
                true
            })))
        }
    });

    let close_dialog = use_callback(move |()| dialog.set(None));
    let agent_line = if plan_held {
        "pointer-events-none absolute inset-0 z-10 transition-opacity duration-200 opacity-100"
    } else {
        "pointer-events-none absolute inset-0 z-10 transition-opacity duration-200 opacity-0"
    };
    let is_empty = detail
        .as_ref()
        .is_some_and(|detail| detail.tasks.is_empty());
    rsx! {
        div { class: "flex h-full min-h-0 flex-col", "data-testid": "workflows-view",
            WorkflowHeader {
                summary: selected.clone(),
                task_count: detail.as_ref().map(|detail| detail.tasks.len()),
                plan_held,
                home_project_id: home_project_id.clone(),
                workflow_id: selected_id.clone(),
                find_query,
                onfindchange: {
                    let selected_id = selected_id.clone();
                    move |query| find.set((selected_id.clone(), query))
                },
                first_crumb: first_crumb.clone(),
                onfirstcrumb: {
                    let app = app.clone();
                    move |()| {
                        if let Some(first_crumb) = &first_crumb {
                            go_to_workflow_back_target(&app, &first_crumb_back_target(first_crumb));
                        }
                    }
                },
                onworkflows: {
                    let page = app.board.workflows_page.clone();
                    move |()| page.show_list()
                },
                onrename: move |()| dialog.set(Some(ViewDialog::Rename)),
                onstart: move |()| dialog.set(Some(ViewDialog::Start)),
                onpause: {
                    let workflows = workflows.clone();
                    move |()| drop(workflows.pause_workflow())
                },
                onresume: {
                    let workflows = workflows.clone();
                    move |()| drop(workflows.resume_workflow())
                },
                ondelete: move |()| dialog.set(Some(ViewDialog::Delete)),
            }
            div {
                onmounted: move |event| {
                    body_row.keep(&event);
                    watch_row.call(());
                },
                class: "flex min-h-0 flex-1",
                if let Some(workflow_id) = selected_id.clone() {
                    WorkflowAgentPane { workflow_id, floating: pane_floats }
                }
                div {
                    class: "relative min-w-0 flex-1",
                    min_width: (!pane_floats).then(|| format!("{WORKFLOW_CANVAS_MIN_WIDTH}px")),
                    div {
                        class: agent_line,
                        "data-testid": "workflow-agent-working",
                        "data-working": "{plan_held}",
                        "aria-hidden": "{!plan_held}",
                        div { class: if plan_held { "absolute inset-0 ring-2 ring-inset ring-accent/70 kng-drive-pulse" } else { "absolute inset-0 ring-2 ring-inset ring-accent/70 " } }
                        span {
                            class: "absolute left-3 top-3 flex items-center gap-1.5 rounded bg-surface-raised/95 px-2.5 py-1 text-xs text-fg-secondary shadow",
                            "data-testid": "workflow-agent-working-label",
                            span { class: if plan_held { "h-1.5 w-1.5 rounded-full bg-active kng-drive-pulse" } else { "h-1.5 w-1.5 rounded-full bg-active " } }
                            {t!("Workflow agent is working")}
                        }
                    }
                    if let Some(detail) = detail.clone() {
                        WorkflowCanvas {
                            detail,
                            selected_task_key: selected_task_key.clone(),
                            editable: true,
                            plan_held,
                            on_select_task: select_task_by_hand,
                            on_open_task: open_task,
                            on_move_cards: move_cards,
                            on_link: link,
                            visible_keys: visible_keys.clone(),
                            add_task_refusal: plan_held.then(|| refusals::agent_working().show()),
                            on_add_task: move |()| dialog.set(Some(ViewDialog::AddTask)),
                            on_auto_layout: {
                                let workflows = workflows.clone();
                                move |()| drop(workflows.set_positions(None))
                            },
                            on_card_context_menu: Some(show_card_menu),
                            done_column_color: done_column_color.clone(),
                        }
                    }
                    if is_empty {
                        EmptyWorkflowWelcome {}
                    }
                }
                if let Some(detail) = detail.clone() {
                    WorkflowInspector {
                        detail,
                        selected_task_key,
                        plan_held,
                        done_column_color,
                        visible_keys,
                        actions,
                        drawn_at: app.board.others.local_time().now,
                    }
                }
            }
            if let Some((key, position)) = card_menu() {
                CardMenu {
                    detail: detail.clone(),
                    task_key: key,
                    position,
                    detached,
                    onclose: move |()| card_menu.set(None),
                    ondelete: delete_task,
                }
            }
            if let Some(open) = dialog() {
                OpenDialog {
                    open,
                    selected,
                    selected_id,
                    detail,
                    home_project_id,
                    todo_lane_id: on_board.todo_lane_id.unwrap_or_default(),
                    source_task_label: on_board.source_task_label,
                    onclose: close_dialog,
                }
            }
        }
    }
}

#[component]
fn CardMenu(
    detail: Option<Shared<WorkflowDetail>>,
    task_key: String,
    position: Pointer,
    detached: bool,
    onclose: Callback<()>,
    ondelete: EventHandler<TaskToDelete>,
) -> Element {
    let app = use_workflows_app();
    // The same card for as long as the workflow is not read again, so its menu is not drawn again either.
    let card = use_memo_with((detail, task_key), |(detail, task_key)| {
        let view_task = detail
            .as_ref()
            .and_then(|detail| find_task(detail, task_key))?;
        let task: Shared<Task> = Shared::new(view_task.task.clone()?);
        Some((Rc::new(view_task.clone()), task))
    });
    let open_on_board = EventHandler::new(move |view_task: Rc<_>| {
        let view_task: Rc<kangentic_shared_types::WorkflowViewTask> = view_task;
        if let Some(task) = &view_task.task {
            show_project_board(&app, &view_task.project_id, Some(&task.id));
        }
    });
    rsx! {
        for (view_task , task) in card {
            WorkflowCardMenu {
                key: "{view_task.key}",
                view_task,
                task,
                position,
                onclose,
                onopenonboard: (!detached).then_some(open_on_board),
                ondelete,
            }
        }
    }
}

#[component]
fn OpenDialog(
    open: ViewDialog,
    selected: Option<WorkflowSummary>,
    selected_id: Option<String>,
    detail: Option<Shared<WorkflowDetail>>,
    home_project_id: Option<String>,
    todo_lane_id: String,
    source_task_label: Option<String>,
    onclose: Callback<()>,
) -> Element {
    let app = use_workflows_app();
    let workflows = app.board.workflows.clone();
    let close_form = use_close_form(move || onclose.call(()));
    let cancel = move |()| onclose.call(());
    let task_of = |key: &str| {
        let detail = detail.as_ref()?;
        find_task(detail, key).cloned()
    };
    match open {
        ViewDialog::DeleteTask(gone) => rsx! {
            DeleteTaskDialog {
                title: gone.task.title.clone(),
                onconfirm: move |dont_ask_again| {
                    if dont_ask_again {
                        let patch = Map::from_iter([("skipDeleteConfirm".to_owned(), json!(true))]);
                        drop(app.board.configs.update_config(ConfigPatch(patch)));
                    }
                    onclose.call(());
                    delete_workflow_task(&app, gone.clone());
                },
                oncancel: cancel,
            }
        },
        ViewDialog::Start => {
            let Some(summary) = selected else {
                return VNode::empty();
            };
            let shown = detail.filter(|detail| Some(&detail.workflow.id) == selected_id.as_ref());
            let waiters = shown
                .as_ref()
                .map(|detail| detail.started_waiters.as_slice());
            let waiters = waiters.unwrap_or_default();
            let lines: Vec<WaiterLine> = waiters
                .iter()
                .map(|waiter| {
                    let names = shown.as_ref().map(|detail| &detail.project_names);
                    let names =
                        names.filter(|_| Some(&waiter.project_id) != home_project_id.as_ref());
                    let name = names.and_then(|names| names.get(&waiter.project_id));
                    WaiterLine::new(waiter, name.cloned())
                })
                .collect();
            let reset: Vec<String> = waiters
                .iter()
                .map(|waiter| waiter.task_id.clone())
                .collect();
            rsx! {
                StartWorkflowDialog {
                    summary,
                    started_waiters: lines,
                    source_task_label,
                    onconfirm: move |()| {
                        onclose.call(());
                        drop(workflows.start_workflow(&reset));
                    },
                    oncancel: cancel,
                }
            }
        }
        ViewDialog::Delete => {
            let Some(summary) = selected else {
                return VNode::empty();
            };
            rsx! {
                DeleteWorkflowDialog {
                    summary,
                    onconfirm: move |never_started| {
                        onclose.call(());
                        let options = WorkflowDeleteOptions {
                            delete_never_started: Some(never_started),
                        };
                        let deleted = workflows.delete_workflow(Some(&options));
                        let page = app.board.workflows_page.clone();
                        drop(
                            app
                                .board
                                .start(async move {
                                    if deleted.await {
                                        page.show_list();
                                    }
                                }),
                        );
                    },
                    oncancel: cancel,
                }
            }
        }
        ViewDialog::Rename => {
            let Some(summary) = selected else {
                return VNode::empty();
            };
            rsx! {
                RenameWorkflowDialog {
                    name: summary.workflow.title,
                    onrename: move |title: String| {
                        onclose.call(());
                        drop(workflows.rename_workflow(&title));
                    },
                    oncancel: cancel,
                }
            }
        }
        ViewDialog::Remove { key } => {
            let (Some(summary), Some(task)) = (selected, task_of(&key)) else {
                return VNode::empty();
            };
            rsx! {
                RemoveTaskDialog {
                    workflow: summary.workflow,
                    task,
                    onconfirm: move |()| {
                        onclose.call(());
                        drop(workflows.remove_task(&key));
                    },
                    oncancel: cancel,
                }
            }
        }
        ViewDialog::AddTask => rsx! {
            NewTaskDialog {
                swimlane_id: todo_lane_id,
                onclose: close_form,
                workflow: NewTaskWorkflow {
                    title: None,
                    submit_label: None,
                    initial: None,
                    home_project_id,
                    onsubmit: Callback::new(move |input: WorkflowTaskInput| {
                        let added = workflows.add_task(&input);
                        async move { added.await.is_some() }.boxed_local()
                    }),
                },
            }
        },
        ViewDialog::EditPlanned { key } => {
            let edited = task_of(&key);
            let board_id = edited.as_ref().and_then(|task| task.board_id.clone());
            let planned = edited.and_then(|task| task.planned);
            rsx! {
                for planned in planned {
                    NewTaskDialog {
                        key: "{key}",
                        swimlane_id: todo_lane_id.clone(),
                        onclose: close_form.clone(),
                        workflow: NewTaskWorkflow {
                            title: Some(t!("Edit Task")),
                            submit_label: Some(t!("Save")),
                            initial: Some(form_of(&planned, board_id.clone())),
                            home_project_id: home_project_id.clone(),
                            onsubmit: Callback::new({
                                let (workflows, key) = (workflows.clone(), key.clone());
                                move |input: WorkflowTaskInput| {
                                    workflows.update_task(&key, &as_edit(&input)).boxed_local()
                                }
                            }),
                        },
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::Swimlane;
    use kangentic_ui_stores_board::rows;

    use super::*;
    use crate::canvas::workflow_canvas_card::planned_as_task;

    fn lane(board: &str, role: &str) -> Swimlane {
        serde_json::from_value(json!({
            "id": format!("{board}-{role}"), "board_id": board, "name": role, "description": null, "role": role,
            "position": 0, "color": format!("{board} {role}"), "icon": null, "is_archived": false, "is_ghost": false,
            "permission_mode": null, "auto_spawn": true, "auto_command": null, "auto_command_mode": "immediate",
            "first_message_enabled": true, "first_message": null, "first_message_filter": null,
            "first_message_condition": null, "plan_exit_target_id": null, "plan_approval": "ask",
            "agent_override": null, "model_override": null, "effort_override": null, "handoff_context": false,
            "session_target": "main", "session_spawn_strategy": "resume", "max_agents": null, "created_at": "",
        }))
        .unwrap()
    }

    /// The boards can be in any order, and the card a workflow was made from can be on any of them.
    #[test]
    fn a_plan_goes_to_the_home_board_and_its_source_is_found_on_every_board() {
        let lanes = ["bugs", "home"].map(|board| [lane(board, "todo"), lane(board, "done")]);
        let planned = &load(env!("CARGO_MANIFEST_DIR"), "planned-as-task")[0];
        let mut source = planned_as_task(&planned.argument(0));
        source.id = "source".to_owned();
        source.display_id = 12.0.into();
        source.swimlane_id = "bugs-todo".to_owned();
        let mut state = BoardState {
            swimlanes: rows(lanes.concat()).into(),
            tasks: rows(vec![source.clone()]).into(),
            ..BoardState::default()
        };
        let workflow = Some("w".to_owned());
        let seen = on_board(&state, &workflow, Some("source"), Some("home"));
        let expected = OnBoard {
            todo_lane_id: Some("home-todo".to_owned()),
            done_color: Some("home done".to_owned()),
            has_task: false,
            source_task_label: Some("#12".to_owned()),
        };
        assert_eq!(seen, expected);

        // One that works has left To Do, and a workflow that is not read yet takes the first board.
        source.swimlane_id = "bugs-done".to_owned();
        source.workflow_id = workflow.clone();
        state.tasks = rows(vec![source]).into();
        let seen = on_board(&state, &workflow, Some("source"), None);
        let expected = OnBoard {
            todo_lane_id: Some("bugs-todo".to_owned()),
            done_color: Some("bugs done".to_owned()),
            has_task: true,
            source_task_label: None,
        };
        assert_eq!(seen, expected);
    }
}
