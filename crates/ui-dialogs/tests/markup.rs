//! What each component draws first beside what the original draws with the same props and stores.
//! `fixtures/record/markup.ts` has the same cases by the same names.

#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::load;
use kangentic_shared_types::{LeftoverProcess, LeftoverProcessReport, Task};
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_dialogs::app::use_dialogs_app_provider;
use kangentic_ui_dialogs::description_limit_note::DescriptionLimitNote;
use kangentic_ui_dialogs::icon_picker_dialog::IconPickerDialog;
use kangentic_ui_dialogs::leftover_processes_dialog::LeftoverProcessesDialog;
use kangentic_ui_dialogs::project_path_missing_dialog::ProjectPathMissingDialog;
use kangentic_ui_dialogs::task_changes_dialog::TaskChangesDialog;
use kangentic_ui_dialogs::worktree_placement_control::{WorktreePlacement, WorktreePlacementControl};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::open::LeftoverStopState;
use kangentic_ui_stores::{Shared, put};
use serde_json::{Value, json};
use shared::{FakeApp, Queue, project};

mod drawn;
mod shared;

fn placement(value: WorktreePlacement, blocked_reason: Option<&str>) -> Element {
    let blocked_reason = blocked_reason.map(str::to_owned);
    rsx! {
        WorktreePlacementControl { value, onchange: |_| {}, blocked_reason }
    }
}

fn missing(app: &FakeApp, path: Option<&str>) -> Element {
    let project = path.map(|path| project("p", "Sample \"one\"", path));
    app.app
        .projects
        .set(|projects| projects.set_missing_path_project(project));
    rsx! {
        ProjectPathMissingDialog {}
    }
}

fn task(worktree_path: Option<&str>, base_branch: Option<&str>) -> Shared<Task> {
    shared::task(
        &json!({ "title": "Fix <login>", "worktree_path": worktree_path, "base_branch": base_branch }),
    )
}

fn changes(app: &FakeApp, task: Shared<Task>, path: Option<&str>, default_base_branch: &str) -> Element {
    app.app.projects.set(|projects| {
        projects.current_project = path.map(|path| project("p", "Sample \"one\"", path));
    });
    app.app.configs.set(|configs| {
        let mut config = (*configs.config).clone();
        config.git.default_base_branch = default_base_branch.to_owned();
        configs.config = Shared::new(config);
    });
    rsx! {
        TaskChangesDialog { task, onclose: |()| {} }
    }
}

fn left(id: &str, more: Value) -> LeftoverProcess {
    let mut row = json!({
        "id": id, "taskId": "a", "taskTitle": "Fix login", "pid": 48211, "label": "node (vite)",
        "outcome": "stopped", "reason": null, "place": "worktree",
    });
    let more = more.as_object().unwrap().clone();
    row.as_object_mut().unwrap().extend(more);
    serde_json::from_value(row).unwrap()
}

fn leftovers(
    app: &FakeApp,
    processes: Vec<LeftoverProcess>,
    stopping_enabled: bool,
    stop_states: &[(&str, LeftoverStopState)],
) -> Element {
    let report = LeftoverProcessReport {
        id: "r".to_owned(),
        stopping_enabled,
        processes,
        reported_at: "2026-11-02T09:00:00.000Z".to_owned(),
    };
    app.app.leftovers.set(|leftovers| {
        put(&mut leftovers.reports, "r", Shared::new(report));
        for (id, state) in stop_states {
            put(&mut leftovers.stop_states, id, *state);
        }
        leftovers.open_report_id = Some("r".to_owned());
    });
    rsx! {
        LeftoverProcessesDialog {}
    }
}

fn picker(selected_icon: Option<&str>, accent_color: &str, hide_none: bool) -> Element {
    let selected_icon = selected_icon.map(str::to_owned);
    rsx! {
        IconPickerDialog {
            onclose: |()| {},
            onselect: |_| {},
            selected_icon,
            accent_color,
            hide_none,
        }
    }
}

fn component(name: &str, app: &FakeApp) -> Element {
    let kept = || json!({ "outcome": "kept", "reason": "shared" });
    let menu =
        || json!({ "taskId": "b", "taskTitle": "Add \"menu\"", "outcome": "kept", "reason": "shared" });
    match name {
        "limit -1" => rsx! {
            DescriptionLimitNote { overage: -1 }
        },
        "limit 0" => rsx! {
            DescriptionLimitNote { overage: 0 }
        },
        "limit 1" => rsx! {
            DescriptionLimitNote { overage: 1 }
        },
        "limit 1234" => rsx! {
            DescriptionLimitNote { overage: 1234 }
        },
        "placement worktree" => placement(WorktreePlacement::Worktree, None),
        "placement project" => placement(WorktreePlacement::Project, None),
        "placement blocked" => placement(WorktreePlacement::Worktree, Some("Not a git repository")),
        "missing none" => missing(app, None),
        "missing" => missing(app, Some("/work/gone")),
        "changes no project" => changes(app, task(None, None), None, "main"),
        "changes empty path" => changes(app, task(None, None), Some(""), "main"),
        "changes" => changes(app, task(Some("/work/tree"), Some("dev")), Some("/work"), "main"),
        "changes default base" => changes(app, task(None, Some("")), Some("/work"), "trunk"),
        "changes no base" => changes(app, task(None, None), Some("/work"), ""),
        "leftovers none" => rsx! {
            LeftoverProcessesDialog {}
        },
        "leftovers one task" => {
            let redis = json!({ "label": "redis", "outcome": "kept", "reason": "shared" });
            let failed = json!({ "outcome": "failed", "place": "project" });
            leftovers(
                app,
                vec![left("1", json!({})), left("2", redis), left("3", failed)],
                true,
                &[],
            )
        }
        "leftovers stopped" => leftovers(app, vec![left("1", json!({}))], true, &[]),
        "leftovers off" => {
            let here = json!({ "outcome": "kept" });
            let elsewhere = json!({ "outcome": "kept", "place": "project" });
            leftovers(app, vec![left("1", here), left("2", elsewhere)], false, &[])
        }
        "leftovers tasks" => {
            let stopped = json!({ "taskId": "b", "taskTitle": "Add \"menu\"" });
            let processes = vec![
                left("1", kept()),
                left("2", menu()),
                left("3", kept()),
                left("4", stopped),
            ];
            leftovers(app, processes, true, &[])
        }
        "leftovers states" => leftovers(
            app,
            ["1", "2", "3", "4"].map(|id| left(id, kept())).to_vec(),
            true,
            &[
                ("1", LeftoverStopState::Stopping),
                ("2", LeftoverStopState::Stopped),
                ("3", LeftoverStopState::Ended),
                ("4", LeftoverStopState::Failed),
            ],
        ),
        "icons loading" => picker(None, "#3b82f6", false),
        "icons loading selected" => picker(Some("rocket"), "#22c55e", false),
        "icons loading required" => picker(None, "#3b82f6", true),
        other => panic!("{other} is drawn nowhere"),
    }
}

/// An app around it that does nothing.
struct Quiet;

impl Outside for Quiet {}

#[component]
fn Shows(name: String) -> Element {
    use_outside_provider(|| Rc::new(Quiet));
    use_core_provider(|| Core::new(FakeCore::default()));
    let app = use_hook(|| {
        let app = Queue::default().app();
        // Ten minutes after the reports.
        app.elsewhere.now.set(1_793_610_600_000.0);
        app
    });
    use_context_provider(|| app.recheck.clone());
    use_dialogs_app_provider(|| app.app.clone());
    // The stores are filled once. A second drawing reads them again.
    let drawn = use_hook(|| component(&name, &app));
    rsx! {
        {drawn}
    }
}

#[test]
fn a_component_draws_what_the_original_draws() {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), "markup") {
        let name = case.argument(0);
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { name });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        let drawn = drawn::drawn(&dioxus_ssr::render(&page));
        // Every case that differs is printed, not just the first.
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases differ");
}
