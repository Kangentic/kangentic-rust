//! The Branch field, and how a task runs, beside what the originals draw. The recordings hold the properties and
//! the stores of each case, so both sides read the same ones.

#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a case that does not read as expected fails its test"
)]

use std::panic::AssertUnwindSafe;
use std::rc::Rc;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::TaskRunMode;
use kangentic_ui_common::outside::{Outside, use_outside_provider};
use kangentic_ui_dialogs::advanced_overrides_section::{AdvancedOverridesBoard, AdvancedOverridesSection};
use kangentic_ui_dialogs::branch_picker::{
    BranchMenu, BranchPicker, BranchPickerVariant, BranchSearch, TypedRefCheck, TypedRefState,
};
use kangentic_ui_dialogs::task_branch_row::TaskBranchRow;
use kangentic_ui_helpers_text::worktree_placement::WorktreeBlocker;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_stores::Shared;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared::{FakeApp, Queue};

mod drawn;
mod shared;

/// An app around it that does nothing.
struct Quiet;

impl Outside for Quiet {}

#[derive(Clone)]
struct Draws {
    app: FakeApp,
    draw: Rc<dyn Fn(&FakeApp) -> Element>,
}

impl PartialEq for Draws {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[component]
fn Shows(draws: Draws) -> Element {
    use_outside_provider(|| Rc::new(Quiet));
    use_core_provider(|| Core::new(FakeCore::default()));
    draws.app.provide();
    (draws.draw)(&draws.app)
}

/// Compares every case, and prints each that differs. `fill` readies the app before anything is drawn.
fn compare(
    recording: &str,
    fill: impl Fn(&Case, &FakeApp, &Queue),
    draw: impl Fn(&Case, &FakeApp) -> Element + Clone + 'static,
) {
    let mut different = 0;
    for case in load(env!("CARGO_MANIFEST_DIR"), recording) {
        let queue = Queue::default();
        let app = queue.app();
        fill(&case, &app, &queue);
        let case = Rc::new(case);
        let (given, draw) = (Rc::clone(&case), draw.clone());
        let draws = Draws {
            app,
            draw: Rc::new(move |app| draw(&given, app)),
        };
        let mut page = VirtualDom::new_with_props(Shows, ShowsProps { draws });
        page.rebuild_in_place();
        // A panic of a component is caught and drawn as nothing, and some come only with a second drawing.
        page.mark_all_dirty();
        page.render_immediate(&mut NoOpMutations);
        let drawn = drawn::drawn(&dioxus_ssr::render(&page));
        let is_same = std::panic::catch_unwind(AssertUnwindSafe(|| case.assert_returns(&drawn)));
        different += usize::from(is_same.is_err());
    }
    assert_eq!(different, 0, "cases of {recording} differ");
}

/// A property of the original, or `otherwise` when the case leaves it out.
fn given<T: DeserializeOwned>(props: &Value, name: &str, otherwise: T) -> T {
    match props.get(name) {
        Some(value) => serde_json::from_value(value.clone()).unwrap(),
        None => otherwise,
    }
}

fn text(props: &Value, name: &str) -> String {
    given(props, name, String::new())
}

#[test]
fn a_shut_picker_draws_what_the_original_draws() {
    let fill = |case: &Case, app: &FakeApp, queue: &Queue| {
        // What git said of the base before.
        let Some(kind) = case.argument::<Option<String>>(1) else {
            return;
        };
        let sha = "0123456789abcdef0123456789abcdef01234567";
        app.window
            .answer("git.resolveRef", json!({ "ok": true, "kind": kind, "sha": sha }));
        let base = text(&case.argument(0), "value");
        drop(app.branches.base_refs.resolve(&base, None, false));
        queue.run();
    };
    compare("branch-picker", fill, |case, _| {
        let props: Value = case.argument(0);
        let variant = match text(&props, "variant").as_str() {
            "" => BranchPickerVariant::Chip,
            "input" => BranchPickerVariant::Input,
            "segment" => BranchPickerVariant::Segment,
            "subtitle" => BranchPickerVariant::Subtitle,
            other => panic!("no variant {other}"),
        };
        rsx! {
            BranchPicker {
                value: text(&props, "value"),
                default_branch: given(&props, "defaultBranch", "main".to_owned()),
                onchange: |_| {},
                variant,
                class: text(&props, "className"),
                hide_trigger: given(&props, "hideTrigger", false),
                accepts_typed_ref: given(&props, "acceptsTypedRef", false),
            }
        }
    });
}

#[test]
fn an_open_menu_holds_what_the_originals_holds() {
    compare(
        "branch-menu",
        |_, _, _| {},
        |case, _| {
            let current: String = case.argument(0);
            let branches: Option<_> = case.argument(2);
            let check = case.argument::<Option<Value>>(5).map(|check| TypedRefCheck {
                query: text(&check, "query"),
                state: match text(&check, "status").as_str() {
                    "checking" => TypedRefState::Checking,
                    _ => TypedRefState::Failed {
                        reason: serde_json::from_value(check["reason"].clone()).unwrap(),
                        error: text(&check, "error"),
                    },
                },
            });
            let search = BranchSearch {
                query: case.argument(1),
                is_loading: branches.is_none(),
                branches: Rc::new(branches.unwrap_or_default()),
                list_failure: case.argument(3),
                accepts_typed_ref: case.argument(4),
                check,
            };
            rsx! {
                BranchMenu {
                    search,
                    current: if current.is_empty() { "main".to_owned() } else { current },
                    onquery: |_| {},
                    onkey: |_| {},
                    onpick: |_| {},
                    ontaketyped: |()| {},
                }
            }
        },
    );
}

#[test]
fn a_branch_field_draws_what_the_original_draws() {
    compare(
        "branch-row",
        |_, _, _| {},
        |case, _| {
            let props: Value = case.argument(0);
            let set_custom_branch_name = case
                .argument::<bool>(1)
                .then(|| EventHandler::new(|_: String| {}));
            let hint: Option<String> = given(&props, "branchHint", None);
            rsx! {
                TaskBranchRow {
                    custom_branch_name: text(&props, "customBranchName"),
                    set_custom_branch_name,
                    fixed_branch_name: given::<Option<String>>(&props, "fixedBranchName", None),
                    branch_placeholder: given::<Option<String>>(&props, "branchPlaceholder", None),
                    branch_name_error: given::<Option<String>>(&props, "branchNameError", None),
                    branch_hint: hint.map(|hint| rsx! {
                        {hint}
                    }),
                    base_branch: text(&props, "baseBranch"),
                    set_base_branch: |_| {},
                    default_base_branch: text(&props, "defaultBaseBranch"),
                    effective_worktree: given(&props, "effectiveWorktree", true),
                    set_use_worktree: |_| {},
                    show_worktree: given(&props, "showWorktree", true),
                    worktree_blocker: given::<Option<WorktreeBlocker>>(&props, "worktreeBlocker", None),
                }
            }
        },
    );
}

#[test]
fn how_a_task_runs_draws_what_the_original_draws() {
    let fill = |case: &Case, app: &FakeApp, _: &Queue| {
        let state: Value = case.argument(1);
        app.app.projects.set(|projects| {
            projects.current_project = given::<Option<_>>(&state, "project", None).map(Shared::new);
        });
        app.app.board.set(|board| {
            let lanes: Vec<_> = given(&state, "swimlanes", Vec::new());
            board.swimlanes = Shared::new(lanes.into_iter().map(Shared::new).collect());
            board.board_profiles = Shared::new(given(&state, "boardProfiles", Vec::new()));
        });
        app.app.configs.set(|configs| {
            configs.agent_list = Shared::new(given(&state, "agentList", Vec::new()));
            let mut config = (*configs.config).clone();
            let mode = given(&state, "permissionMode", json!("acceptEdits"));
            config.agent.permission_mode = serde_json::from_value(mode).unwrap();
            configs.config = Shared::new(config);
        });
    };
    compare("how-it-runs", fill, |case, _| {
        let props: Value = case.argument(0);
        let board = props.get("board").map(|board| AdvancedOverridesBoard {
            project: given::<Option<_>>(board, "project", None).map(Shared::new),
            lane: given::<Option<_>>(board, "lane", None).map(Shared::new),
            board_profiles: Shared::new(given(board, "boardProfiles", Vec::new())),
            permission_mode: serde_json::from_value(board["permissionMode"].clone()).unwrap(),
            is_open_board: given(board, "isOpenBoard", false),
            is_loading: given(board, "loading", false),
        });
        rsx! {
            AdvancedOverridesSection {
                swimlane_id: "lane",
                run_mode: given(&props, "runMode", TaskRunMode::ColumnSettings),
                set_run_mode: |_| {},
                agent_override: text(&props, "agentOverride"),
                set_agent_override: |_| {},
                model_override: text(&props, "modelOverride"),
                set_model_override: |_| {},
                effort_override: text(&props, "effortOverride"),
                set_effort_override: |_| {},
                permission_override: text(&props, "permissionOverride"),
                set_permission_override: |_| {},
                profile_id: given::<Option<String>>(&props, "profileId", None),
                set_profile_id: |_| {},
                board,
            }
        }
    });
}
