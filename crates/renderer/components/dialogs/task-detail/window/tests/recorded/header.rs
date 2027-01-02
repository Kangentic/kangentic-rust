//! The bar on top of a task's window, with its menu. The components here are those of `fixtures/record/header.tsx`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_types::{BoardConfigGetShortcutsResultItem, BrowserCrashKind, Swimlane, Task};
use kangentic_ui_common::issue_links::issue_links_focus::take_issue_links_focus;
use kangentic_ui_stores::{Shared, rows};
use kangentic_ui_stores_board::{MoveTargets, OtherBoard};
use kangentic_ui_task_detail::TaskDetailHostProvider;
use kangentic_ui_task_detail::task_detail_header::TaskDetailHeader;
use serde_json::{Value, json};

use super::shared::elsewhere::part;
use super::stage::{Scene, Shown, Stage, put_sessions, read, scene_host};

/// The columns to move to, by board. 0.74.0 gave a list, and no scene of it has one.
fn targets(given: &Value) -> MoveTargets {
    let lanes = |lanes: &Value| rows(read::<Vec<Swimlane>>(lanes));
    let text = |text: &Value| text.as_str().unwrap().to_owned();
    let Some(others) = given["others"].as_array() else {
        return MoveTargets::default();
    };
    let others = others.iter().map(|board| OtherBoard {
        board_id: text(&board["boardId"]),
        board_name: text(&board["boardName"]),
        lanes: lanes(&board["lanes"]),
    });
    MoveTargets {
        own: lanes(&given["own"]),
        others: others.collect(),
    }
}

/// A callback that writes this line down.
fn says(line: Value) -> Callback<()> {
    let scene = use_context::<Rc<Scene>>();
    use_callback(move |()| scene.note(line.clone()))
}

/// The host of a scene, with the members of `change` in place of its own.
pub fn use_changed_host(change: &Value) -> kangentic_ui_task_detail::TaskDetailHost {
    let mut host = scene_host();
    host.actions = use_hook(|| host.actions.clone());
    for (name, value) in change.as_object().into_iter().flatten() {
        match name.as_str() {
            "projectId" => host.project_id = read(value),
            "canOpenConversation" => host.can_open_conversation = read(value),
            "config" => {
                let mut config = (*host.config).clone();
                config.default_base_branch = read(&value["defaultBaseBranch"]);
                config.worktrees_enabled = value["worktreesEnabled"] != false;
                host.config = Rc::new(config);
            }
            other => unreachable!("{other}"),
        }
    }
    host
}

#[component]
fn Header(with: Value) -> Element {
    let host = use_changed_host(&with["host"]);
    let scene = use_context::<Rc<Scene>>();
    let hears = Rc::clone(&scene);
    let oncommand = use_callback(move |command: kangentic_shared_types::AgentCommand| {
        hears.note(json!(["command", command.name]));
    });
    let hears = Rc::clone(&scene);
    let onmoveto = use_callback(move |id: String| hears.note(json!(["moves to", id])));
    let onshortcut = use_callback(move |shortcut: BoardConfigGetShortcutsResultItem| {
        scene.note(json!(["shortcut", shortcut.label]));
    });
    let description = says(json!(["toggles description"]));
    let workflow = says(json!(["toggles workflow"]));
    let undocks = says(json!(["undocks"]));
    let is = |name: &str| with[name] == true;
    // What a scene leaves out is on in the header it draws.
    let is_not_off = |name: &str| with[name] != false;
    let project_path = match with.get("projectPath") {
        Some(path) => path.as_str().map(str::to_owned),
        None => Some("/mock/project".to_owned()),
    };
    let shortcuts: Vec<BoardConfigGetShortcutsResultItem> =
        with.get("headerShortcuts").map(read).unwrap_or_default();
    let crash: Option<BrowserCrashKind> = with.get("browserCrash").map(read);
    let artifacts_project_id = with["artifactsProjectId"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    rsx! {
        TaskDetailHostProvider { value: host,
            TaskDetailHeader {
                task: Shared::new(read::<Task>(&with["task"])),
                onclose: says(json!(["closed"])),
                onedit: says(json!(["edits", true])),
                can_toggle: is_not_off("canToggle"),
                is_session_active: is("isSessionActive"),
                is_queued: is("isQueued"),
                is_thinking: is("isThinking"),
                is_idle: is("isIdle"),
                turn_ended: is("turnEnded"),
                is_archived: is("isArchived"),
                is_isolated: is("isIsolated"),
                toggling: is("toggling"),
                ontoggle: says(json!(["toggled"])),
                oncommand,
                onarchive: says(json!(["archives"])),
                onsendtobacklog: says(json!(["to the backlog"])),
                ondelete: says(json!(["deletes"])),
                onmoveto,
                move_targets: targets(&with["moveTargets"]),
                shortcuts,
                onshortcut,
                project_path,
                can_show_changes: is("canShowChanges"),
                window_showing: is_not_off("windowShowing"),
                changes_open: is("changesOpen"),
                ontogglechanges: says(json!(["toggles changes"])),
                can_show_shell: is("canShowShell"),
                shell_open: is("shellOpen"),
                ontoggleshell: says(json!(["toggles shell"])),
                can_show_browser: is("canShowBrowser"),
                browser_open: is("browserOpen"),
                ontogglebrowser: says(json!(["toggles browser"])),
                artifacts_open: is("artifactsOpen"),
                ontoggleartifacts: says(json!(["toggles artifacts"])),
                artifacts_project_id,
                browser_alive: is("browserAlive"),
                browser_crash: crash,
                browser_driving: is("browserDriving"),
                onclosebrowser: says(json!(["closes browser"])),
                can_show_description: is("canShowDescription"),
                description_open: is("descriptionPeekOpen"),
                ontoggledescription: is("describes").then_some(description),
                can_show_workflow: is("canShowWorkflow"),
                workflow_open: is("workflowPanelOpen"),
                ontoggleworkflow: is("hasWorkflow").then_some(workflow),
                is_maximized: is("isMaximized"),
                ontogglemaximized: says(json!(["maximizes"])),
                onundock: is("isTiled").then_some(undocks),
                pop_out_button: is("canPopOut").then(|| part("PopOutButton", json!({}), None)),
                owns_os_window: is("ownsOsWindow"),
            }
        }
    }
}

fn step(stage: &Stage, name: &str, values: &[Value]) {
    let app = &stage.fake.app;
    let text = |index: usize| values[index].as_str().unwrap();
    match name {
        "sessions" => put_sessions(stage, values),
        "finds" => {
            let (scene, id) = (Rc::clone(&stage.scene), text(0).to_owned());
            let toggle = move || scene.note(json!(["toggles find", id]));
            stage.scene.find.take();
            let find = app.finds.register(text(0), toggle);
            stage.scene.find.replace(Some(find));
        }
        "findOpen" => app.finds.set_open(text(0), read(&values[1])),
        "noFind" => drop(stage.scene.find.take()),
        "focus" => {
            let asks = take_issue_links_focus("task-1");
            stage.scene.note(json!(["asks for the issues", asks]));
        }
        "conversation" => {
            let shown = app.replica.get().conversation_session_id.clone();
            stage.scene.note(json!(["conversation", shown]));
        }
        "toasts" => stage.scene.note(json!(["toasts", stage.toasts()])),
        other => unreachable!("{other}"),
    }
}

pub const HEADER: Shown = Shown {
    view: |with| {
        rsx! {
            Header { with: with.clone() }
        }
    },
    step,
};

#[test]
fn the_bar_of_a_window_is_the_one_of_the_original() {
    super::play::check_drawn("task-detail-header", HEADER);
}

#[test]
fn the_menu_of_a_window_does_what_the_one_of_the_original_does() {
    super::play::check_drawn("task-detail-menu", HEADER);
}

#[test]
fn a_task_moves_to_a_column_of_its_board_or_of_another() {
    super::play::check_drawn("newer/moves-to-a-column", HEADER);
}

#[test]
fn an_open_view_takes_the_designers_badge_from_its_button() {
    super::play::check_drawn("newer/open-artifacts", HEADER);
}

#[test]
fn the_pause_mark_is_gray_while_only_the_designer_is_busy() {
    super::play::check_drawn("newer/pause-mark", HEADER);
}
