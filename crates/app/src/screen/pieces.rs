//! What the dialogs ask of screens that are not ported yet, drawn as the originals draw it.

use std::cell::RefCell;

use dioxus::prelude::*;
use kangentic_shared_types::{GitResolveRefResultOkKind, Swimlane, SwimlaneRole};
use kangentic_ui_dialogs::app::{DialogsApp, Elsewhere, Pieces, SelectField, TaskBoardFacts};
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, GIT_BRANCH, GIT_COMMIT_HORIZONTAL, MILESTONE};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::pop_out::app::ChangesPanel;

use super::others::use_clock;
use crate::messages::NOT_YET;

/// `BaseKindIcon`, `ReportedError` and `Select`.
pub struct AppPieces;

impl Pieces for AppPieces {
    fn base_kind_icon(&self, kind: GitResolveRefResultOkKind, size: f64, shows_branch: bool) -> Element {
        let icon = match kind {
            GitResolveRefResultOkKind::Tag => MILESTONE,
            GitResolveRefResultOkKind::Commit => GIT_COMMIT_HORIZONTAL,
            GitResolveRefResultOkKind::Branch if shows_branch => GIT_BRANCH,
            GitResolveRefResultOkKind::Branch => return VNode::empty(),
        };
        rsx! {
            Icon { icon, size, class: "shrink-0" }
        }
    }

    fn reported_error(&self, error: &str, test_id: &'static str) -> Element {
        rsx! {
            div { class: "mt-1 flex",
                span {
                    class: "select-text rounded border border-edge px-2 py-px text-xs leading-[18px] text-fg-muted [overflow-wrap:anywhere]",
                    "data-testid": test_id,
                    {ipc_error::capitalize_first_word(error)}
                }
            }
        }
    }

    fn select(&self, field: SelectField) -> Element {
        let faded = if field.disabled { " opacity-60" } else { "" };
        rsx! {
            div { class: "{field.wrapper_class}{faded}",
                select {
                    disabled: field.disabled,
                    onchange: move |event| field.onchange.call(event.value()),
                    class: field.class,
                    ..field.attributes,
                    {field.options}
                }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: 16.0,
                    class: "absolute right-3 top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
                }
            }
        }
    }
}

/// `useNow`, `useTaskBoardFacts`, `useWorkflowAgentWorking` and `ChangesPanel`.
#[derive(Default)]
pub struct AppElsewhere {
    /// Set once the dialogs' stores are made, which need this first.
    pub app: RefCell<Option<DialogsApp>>,
}

impl Elsewhere for AppElsewhere {
    fn use_now(&self, tick_ms: u32) -> f64 {
        use_clock(tick_ms, true)
    }

    /// Another project's facts never arrive, since this window opens one project.
    #[expect(clippy::expect_used, reason = "the page sets it before it draws anything")]
    fn use_task_board_facts(&self, project_id: Option<&str>) -> TaskBoardFacts {
        let app = self.app.borrow().clone().expect("the dialogs have their stores");
        let (open_project, projects) = use_store(app.projects.store(), |state| {
            (state.current_project.clone(), state.projects.clone())
        });
        let (swimlanes, board_profiles) = use_store(app.board.store(), |state| {
            (state.swimlanes.clone(), state.board_profiles.clone())
        });
        let (open_config, global_config) = use_store(app.configs.store(), |state| {
            (state.config.clone(), state.global_config.clone())
        });
        let is_open_board =
            project_id.is_none_or(|id| open_project.as_ref().is_some_and(|project| project.id == id));
        let config = if is_open_board { open_config } else { global_config };
        let is_todo = |lane: &&Shared<Swimlane>| lane.role == Some(SwimlaneRole::Todo.into());
        TaskBoardFacts {
            project: if is_open_board {
                open_project
            } else {
                let mut projects = projects.iter();
                projects
                    .find(|project| Some(project.id.as_str()) == project_id)
                    .cloned()
            },
            todo_lane: swimlanes.iter().filter(|_| is_open_board).find(is_todo).cloned(),
            board_profiles: if is_open_board {
                board_profiles
            } else {
                Shared::default()
            },
            default_base_branch: config.git.default_base_branch.clone(),
            worktrees_enabled: config.git.worktrees_enabled,
            agent_execution: config.agent.execution.clone(),
            permission_mode: config.agent.permission_mode.clone(),
            is_open_board,
            is_loading: !is_open_board,
        }
    }

    /// No agent starts yet.
    fn use_workflow_agent_working(&self, _: Option<&str>) -> bool {
        false
    }

    fn changes_panel(&self, _: ChangesPanel, _: String) -> Element {
        rsx! {
            div { class: "flex h-full items-center justify-center text-sm text-fg-muted",
                {NOT_YET}
            }
        }
    }
}
