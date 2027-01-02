//! The form of a new task, beside what the original draws and what its own handlers do.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::ready;
use std::rc::Rc;

use compare::{Around, compare, each_case, given, text};
use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_port_fixtures::Case;
use kangentic_shared_content::board::task_description_limit::task_description_overage;
use kangentic_shared_domain::git::is_valid_git_branch_name;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    BoardsByProject, Project, ProjectBoardSummary, ProjectBoards, ProjectGroup, Swimlane,
};
use kangentic_ui_dialogs::new_task_dialog::{
    CloseForm, LocalFile, NewTaskDialog, NewTaskDraft, NewTaskForm, NewTaskStart, NewTaskWorkflow,
    PastedFile, PendingAttachment, Sending, branch_from, is_dirty, planned_task,
    projects_in_sidebar_order, use_close_form,
};
use kangentic_ui_dialogs::workflow_task_form::{
    TaskBoard, WorkflowTaskInitial, opening_board_id, run_settings_from, shows_planned_task_rows,
};
use kangentic_ui_hooks::git::use_branch_settings::{
    BranchChoice, BranchSettings, BranchSettingsOptions,
};
use kangentic_ui_stores::Shared;
use serde_json::{Value, json};
use shared::{FakeApp, Queue};

use crate::compare;
use crate::shared;

fn rows<Row>(rows: Vec<Row>) -> Shared<Vec<Shared<Row>>> {
    Shared::new(rows.into_iter().map(Shared::new).collect())
}

/// Puts what a case says the stores hold in them.
fn fill(state: &Value, app: &FakeApp) {
    app.app.projects.set(|projects| {
        projects.current_project =
            given::<Option<Project>>(state, "project", None).map(Shared::new);
        projects.projects = rows(given(state, "projects", Vec::<Project>::new()));
        projects.groups = rows(given(state, "groups", Vec::<ProjectGroup>::new()));
        let boards = given(state, "boards", IndexMap::<String, Vec<_>>::new());
        let boards = boards.into_iter().map(|(project, boards)| {
            let boards = ProjectBoards {
                boards,
                ..ProjectBoards::default()
            };
            (project, boards)
        });
        projects.apply_boards(boards.collect::<BoardsByProject>());
    });
    app.app.board.set(|board| {
        board.swimlanes = rows(given(state, "swimlanes", Vec::<Swimlane>::new()));
        let profiles = json!([
            { "id": "fast", "name": "Fast <one>", "columns": {} },
            { "id": "deep", "name": "Deep", "columns": {} },
        ]);
        board.board_profiles = Shared::new(serde_json::from_value(profiles).unwrap());
    });
    app.app.configs.set(|configs| {
        configs.agent_list = Shared::new(given(state, "agentList", Vec::new()));
        let mut config = (*configs.config).clone();
        config.git.worktrees_enabled = given(state, "worktreesEnabled", true);
        config.git.default_base_branch = given(state, "defaultBaseBranch", "main".to_owned());
        config.agent.execution = given(state, "execution", IndexMap::new());
        config.agent.permission_mode = serde_json::from_value(json!("acceptEdits")).unwrap();
        configs.config = Shared::new(config);
        configs.global_config = configs.config.clone();
    });
    if given(state, "maximized", false) {
        app.app.sessions.set(|sessions| {
            sessions.toggle_maximized("new-task-dialog");
        });
    }
    app.app.workflows.set(|workflows| {
        workflows.selected_workflow_id = Some("w".to_owned());
    });
    app.elsewhere
        .is_agent_working
        .set(given(state, "working", false));
}

fn attachment(row: &Value) -> PendingAttachment {
    PendingAttachment {
        id: text(row, "id"),
        filename: text(row, "filename"),
        data: Rc::new(text(row, "data")),
        media_type: text(row, "media_type"),
        preview_url: text(row, "previewUrl"),
    }
}

fn attachments(rows: &Value) -> Vec<PendingAttachment> {
    let rows = rows.as_array().into_iter().flatten();
    rows.map(attachment).collect()
}

/// The planned task a case opens the form with.
fn initial(planned: Option<&Value>) -> Option<WorkflowTaskInitial> {
    let row = planned?.get("initial")?;
    let run_settings = serde_json::from_value(row.clone()).unwrap();
    Some(WorkflowTaskInitial {
        title: text(row, "title"),
        description: text(row, "description"),
        labels: given(row, "labels", Vec::new()),
        priority: given(row, "priority", 0.into()),
        project_id: given(row, "project_id", None),
        board_id: given(row, "board_id", None),
        existing_task_id: given(row, "existing_task_id", None),
        run_settings,
    })
}

/// Whether something keeps the form back. That the form itself says so is in the recording `new-task`, where its
/// button is off.
fn is_held(case: &Case, filled: &Filled) -> bool {
    let (before, now) = (&filled.before.draft, &filled.now);
    let name = js::trim(&now.branch.custom_branch_name);
    let is_working = given(&case.argument(2), "working", false);
    let planned = filled.is_workflow.then_some(before.description.as_str());
    let overage = task_description_overage(js::trim(&now.draft.description), planned);
    (!name.is_empty() && !is_valid_git_branch_name(name))
        || (filled.is_workflow && is_working)
        || overage > 0
}

/// A form as it opens, and as somebody left it.
struct Filled {
    before: NewTaskStart,
    now: NewTaskStart,
    is_workflow: bool,
    shows_rows: bool,
    board: TaskBoard,
}

/// The first three arguments of a case: what was typed, the planned task, and the stores.
fn filled(case: &Case) -> Filled {
    let (typed, planned, state) = (
        case.argument::<Value>(0),
        case.argument::<Option<Value>>(1),
        case.argument::<Value>(2),
    );
    let initial = initial(planned.as_ref());
    let run = run_settings_from(initial.as_ref().map(|initial| &initial.run_settings));
    let project = initial
        .as_ref()
        .and_then(|initial| initial.project_id.clone())
        .or_else(|| given(planned.as_ref()?, "homeProjectId", None))
        .or_else(|| state["project"]["id"].as_str().map(str::to_owned));
    let before = NewTaskStart {
        draft: NewTaskDraft::new(initial.as_ref(), &run, project),
        branch: branch_from(&run),
    };
    let NewTaskStart { draft, branch } = before.clone();
    let now = NewTaskStart {
        draft: NewTaskDraft {
            title: given(&typed, "title", draft.title),
            description: given(&typed, "description", draft.description),
            priority: given(&typed, "priority", draft.priority),
            labels: given(&typed, "labels", draft.labels),
            attachments: attachments(&typed["attachments"]),
            preview: typed.get("preview").map(attachment),
            is_drag_over: given(&typed, "dragOver", false),
            is_submitting: given(&typed, "submitting", false),
            confirms_discard: given(&typed, "confirmDiscard", false),
            agent_override: given(&typed, "agent", draft.agent_override),
            model_override: given(&typed, "model", draft.model_override),
            effort_override: given(&typed, "effort", draft.effort_override),
            permission_override: given(&typed, "permission", draft.permission_override),
            profile_id: given(&typed, "profile", draft.profile_id),
            run_mode: given(&typed, "runMode", draft.run_mode),
            project_id: given(&typed, "project", draft.project_id),
            picked_board_id: given(&typed, "board", None),
        },
        branch: BranchChoice {
            base_branch: given(&typed, "baseBranch", branch.base_branch),
            custom_branch_name: given(&typed, "customBranchName", branch.custom_branch_name),
            use_worktree: given(&typed, "useWorktree", branch.use_worktree),
        },
    };
    let is_workflow = planned.is_some();
    let project = now.draft.project_id.clone().filter(|_| is_workflow);
    let boards: Vec<ProjectBoardSummary> =
        given(&state["boards"], &project.unwrap_or_default(), Vec::new());
    let planned_board = initial
        .as_ref()
        .and_then(|initial| initial.board_id.as_deref())
        .filter(|_| now.draft.project_id == before.draft.project_id);
    let board = TaskBoard::of(&boards, planned_board, now.draft.picked_board_id.as_deref());
    Filled {
        board,
        before,
        now,
        is_workflow,
        shows_rows: shows_planned_task_rows(is_workflow, initial.as_ref()),
    }
}

fn form(app: &FakeApp, draft: NewTaskDraft) -> NewTaskForm {
    NewTaskForm::new(app.app.clone(), Rc::new(Around(app.clone())), draft)
}

#[test]
fn the_form_draws_what_the_original_draws() {
    each_form_is_drawn("new-task");
}

#[test]
fn the_form_of_a_planned_task_draws_what_the_newer_original_draws() {
    each_form_is_drawn("newer/planned-task");
}

#[test]
fn a_form_opens_on_the_board_the_newer_original_opens_it_on() {
    each_case("newer/opening-board", |case| {
        let (boards, planned): (Vec<Value>, Option<String>) = (case.argument(0), case.argument(1));
        let boards: Vec<ProjectBoardSummary> = serde_json::from_value(boards.into()).unwrap();
        case.assert_returns(&opening_board_id(&boards, planned.as_deref()));
    });
}

fn each_form_is_drawn(recording: &str) {
    compare(
        recording,
        |case, app, _| fill(&case.argument(2), app),
        |case, _| {
            let planned: Option<Value> = case.argument(1);
            let workflow = planned.as_ref().map(|planned| NewTaskWorkflow {
                title: given(planned, "title", None),
                submit_label: given(planned, "submitLabel", None),
                initial: initial(Some(planned)),
                home_project_id: given(planned, "homeProjectId", None),
                onsubmit: Callback::new(|_| -> LocalBoxFuture<'static, bool> {
                    Box::pin(ready(true))
                }),
            });
            // A form nobody typed in has to open the way it does in the app.
            let is_untouched = case.argument::<Value>(0) == json!({});
            let start = (!is_untouched).then(|| filled(case).now);
            rsx! {
                NewTaskDialog {
                    swimlane_id: "lane",
                    onclose: use_close_form(|| {}),
                    workflow,
                    start,
                }
            }
        },
    );
}

#[test]
fn a_form_with_something_in_it_asks_before_it_closes() {
    each_close_is_asked("new-task-closing");
    each_close_is_asked("newer/planned-task-closing");
}

fn each_close_is_asked(recording: &str) {
    each_case(recording, |case| {
        let app = Queue::default().app();
        let Filled {
            before,
            now,
            is_workflow,
            board,
            ..
        } = filled(case);
        let form = form(&app, now.draft.clone());
        let is_dirty = is_dirty(
            &now.draft,
            &now.branch,
            &before.draft,
            &before.branch,
            is_workflow,
        ) || board.is_changed();
        let may_close = form.may_close(is_dirty);
        case.assert_returns(&json!([may_close, form.draft().confirms_discard]));
    });
}

/// With its keys in the order of the alphabet, as the recorder writes it.
fn sorted(value: &Value) -> Value {
    let Some(members) = value.as_object() else {
        return value.as_array().map_or_else(
            || value.clone(),
            |items| items.iter().map(sorted).collect::<Vec<_>>().into(),
        );
    };
    let members: BTreeMap<_, _> = members.iter().collect();
    let members = members.into_iter();
    members
        .map(|(key, member)| (key.clone(), sorted(member)))
        .collect()
}

/// The toasts with what they report and whether they open something.
fn toasts(app: &FakeApp) -> Vec<Value> {
    let toasts = app.toasts.get();
    let shown = toasts.toasts.iter();
    shown
        .map(|toast| {
            json!([
                toast.variant,
                toast.title,
                toast.message,
                toast.reported,
                toast.on_open.is_some()
            ])
        })
        .collect()
}

/// Counts how often a form closed.
fn counter() -> (Rc<Cell<u32>>, impl FnOnce() + 'static) {
    let closed = Rc::new(Cell::new(0));
    let counts = Rc::clone(&closed);
    (closed, move || counts.set(counts.get() + 1))
}

fn created() -> Value {
    serde_json::to_value(&*shared::task(&json!({ "id": "new" }))).unwrap()
}

#[test]
fn a_form_that_is_sent_does_what_the_original_does() {
    each_sent_form("new-task-submitted");
    each_sent_form("newer/planned-task-submitted");
}

fn each_sent_form(recording: &str) {
    each_case(recording, |case| {
        let queue = Queue::default();
        let app = queue.app();
        fill(&case.argument(2), &app);
        let failure: Option<String> = case.argument(3);
        match &failure {
            Some(message) => app.window.fail("tasks.create", message),
            None => app.window.answer("tasks.create", created()),
        }
        let filled = filled(case);
        let sending = filled.now.draft.sending(is_held(case, &filled));
        let Filled {
            now: NewTaskStart { draft, branch },
            is_workflow,
            shows_rows,
            board,
            ..
        } = filled;
        let form = form(&app, draft.clone());
        let (closed, onclose) = counter();
        let mut sent = Value::Null;
        if sending == Sending::Goes {
            drop(if is_workflow {
                sent = serde_json::to_value(planned_task(&draft, board.id, &branch, shows_rows))
                    .unwrap();
                form.plan(Box::pin(ready(failure.is_none())), onclose)
            } else {
                form.create(&branch, "lane", onclose)
            });
            assert!(is_workflow || form.draft().is_submitting);
        }
        queue.run();
        let mut reports = Vec::new();
        for asked in app.asked() {
            match asked[0].as_str().unwrap() {
                "tasks.create" => sent = asked[1][0].clone(),
                "report" => reports.push(asked[1].clone()),
                other => panic!("nothing here asks for {other}"),
            }
        }
        case.assert_returns(&json!({
            "sent": sorted(&sent),
            "closed": closed.get(),
            "focused": u8::from(sending == Sending::AsksForTitle),
            "submitting": form.draft().is_submitting,
            "toasts": toasts(&app),
            "reports": reports,
        }));
    });
}

#[test]
fn a_task_for_another_project_loses_its_branch_and_its_profile() {
    each_case("new-task-moved", |case| {
        let app = Queue::default().app();
        fill(&case.argument(2), &app);
        let NewTaskStart { draft, branch } = filled(case).now;
        let form = form(&app, draft);
        let settings = BranchSettings::new(app.branches.clone(), branch);
        form.change_project(case.argument(3), &settings);
        let draft = form.draft();
        let base_branch = settings.draw(&BranchSettingsOptions::default()).base_branch;
        case.assert_returns(&json!([draft.project_id, draft.profile_id, base_branch]));
    });
}

#[test]
fn a_task_for_another_project_loses_the_picked_board_too() {
    each_case("newer/planned-task-moved", |case| {
        let app = Queue::default().app();
        fill(&case.argument(2), &app);
        let NewTaskStart { draft, branch } = filled(case).now;
        let form = form(&app, draft);
        let settings = BranchSettings::new(app.branches.clone(), branch);
        form.change_project(case.argument(3), &settings);
        let draft = form.draft();
        let base_branch = settings.draw(&BranchSettingsOptions::default()).base_branch;
        case.assert_returns(&json!([
            draft.project_id,
            draft.profile_id,
            base_branch,
            draft.picked_board_id
        ]));
    });
}

/// The original reads the project before it asks, because another can be opened meanwhile.
#[test]
fn the_toast_opens_the_task_in_the_project_it_was_made_in() {
    let queue = Queue::default();
    let app = queue.app();
    app.app.projects.set(|projects| {
        projects.current_project = Some(shared::project("p", "Sample", "/work"));
    });
    app.window.answer("tasks.create", created());
    let form = form(&app, NewTaskDraft::default());
    drop(form.create(&branch_from(&run_settings_from(None)), "lane", || {}));
    app.app.projects.set(|projects| {
        projects.current_project = Some(shared::project("q", "Other", "/other"));
    });
    queue.run();
    drop(app.asked());
    let shown = app.toasts.get();
    shown.toasts[0].on_open.as_ref().unwrap().run();
    assert_eq!(app.asked(), [json!(["openTask", ["p", "new"]])]);
}

/// What `Opener` below is given: what it hands out, how often each closed its form, and whether it is there.
#[derive(Clone, Default)]
struct Opened {
    close: Rc<RefCell<Option<[CloseForm; 2]>>>,
    closed: Rc<Cell<u32>>,
    closed_in_store: Rc<Cell<u32>>,
    is_gone: Rc<Cell<bool>>,
}

/// Opens a form and closes it at once, so only `Opened` holds on to what closes it.
#[component]
fn Opener() -> Element {
    let opened = use_context::<Opened>();
    let (closed, in_store) = (
        Rc::clone(&opened.closed),
        Rc::clone(&opened.closed_in_store),
    );
    let close = use_close_form(move || closed.set(closed.get() + 1));
    let of_store = use_hook(|| CloseForm::of_store(move || in_store.set(in_store.get() + 1)));
    opened.close.replace(Some([close, of_store]));
    VNode::empty()
}

/// The walk `task saved after close` of the example pages shows that the original does this.
#[test]
fn a_form_is_closed_by_its_owner_while_that_is_there_and_by_a_store_for_good() {
    let opened = Opened::default();
    let mut page = VirtualDom::new(|| {
        let opened = use_context::<Opened>();
        rsx! {
            if !opened.is_gone.get() {
                Opener {}
            }
        }
    });
    page.insert_any_root_context(Box::new(opened.clone()));
    page.rebuild_in_place();
    let [close, of_store] = opened.close.take().unwrap();
    close.call();
    of_store.call();
    assert_eq!((opened.closed.get(), opened.closed_in_store.get()), (1, 1));

    opened.is_gone.set(true);
    page.mark_dirty(ScopeId::APP);
    page.render_immediate(&mut NoOpMutations);
    close.call();
    of_store.call();
    assert_eq!((opened.closed.get(), opened.closed_in_store.get()), (1, 2));
}

fn local_file(row: &Value) -> LocalFile {
    let name = text(row, "name");
    let content = text(row, "text").into_bytes();
    let is_unreadable = given(row, "unreadable", false);
    let preview_url = format!("blob:{name}");
    #[expect(clippy::cast_precision_loss, reason = "a short text")]
    let size = content.len() as f64;
    let read = if is_unreadable {
        Err("NotReadableError".to_owned())
    } else {
        Ok(content)
    };
    LocalFile {
        browser_type: text(row, "type"),
        size: given(row, "size", size),
        bytes: Box::new(move || Box::pin(ready(read))),
        preview_url: Box::new(move || preview_url),
        name,
    }
}

/// The file a pasted one becomes. Making a picture smaller gives a WebP of the same name.
fn made_smaller(row: &Value) -> Value {
    let Some(smaller) = row.get("smaller") else {
        return row.clone();
    };
    let name = text(row, "name");
    let stem = name
        .rsplit_once('.')
        .map_or(name.as_str(), |(stem, _)| stem);
    json!({ "name": format!("{stem}.webp"), "type": "image/webp", "text": smaller })
}

#[test]
fn files_are_attached_as_the_original_attaches_them() {
    each_case("new-task-attached", |case| {
        let queue = Queue::default();
        let app = queue.app();
        let form = form(
            &app,
            NewTaskDraft {
                attachments: attachments(&case.argument(0)),
                ..NewTaskDraft::default()
            },
        );
        let is_paste = case.argument::<String>(1) == "paste";
        let batches: Vec<Vec<Value>> = case.argument(2);
        for batch in batches {
            if is_paste {
                form.add_pasted(batch.iter().map(|row| PastedFile {
                    name: text(row, "name"),
                    browser_type: text(row, "type"),
                    made_smaller: Box::pin(ready(local_file(&made_smaller(row)))),
                }));
            } else {
                for row in &batch {
                    drop(form.add_file(local_file(row)));
                }
            }
        }
        queue.run();
        let attached = form.draft().attachments;
        let attached: Vec<_> = attached
            .iter()
            .map(|attachment| {
                json!({
                    "id": attachment.id, "filename": attachment.filename, "data": *attachment.data,
                    "media_type": attachment.media_type, "previewUrl": attachment.preview_url,
                })
            })
            .collect();
        case.assert_returns(&json!({ "attachments": attached, "toasts": toasts(&app) }));
    });
}

#[test]
fn projects_are_offered_in_the_order_of_the_sidebar() {
    each_case("newer/new-task-projects", |case| {
        let projects = rows(case.argument::<Vec<Project>>(0));
        let groups = rows(case.argument::<Vec<ProjectGroup>>(1));
        let ordered = projects_in_sidebar_order(&projects, &groups);
        let ids: Vec<_> = ordered.iter().map(|project| project.id.clone()).collect();
        case.assert_returns(&ids);
    });
}
