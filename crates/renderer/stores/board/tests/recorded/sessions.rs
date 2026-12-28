//! `src/renderer/stores/session-store/`

use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_types::{ActivityState, Number, Session, ShellPaneOwner, Task};
use kangentic_ui_stores_board::open::ArtifactNotesDraft;
use kangentic_ui_stores_board::sessions::*;
use kangentic_ui_stores_board::{Shared, rows};
use serde::Deserialize;
use serde_json::{Value, json};

use super::play::{Arguments, Gave, Stage, play_all};
use super::rows::grow;

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Options {
    hold: bool,
    respawn: bool,
    project_id: Option<String>,
    branch: Option<String>,
    grid: Option<Grid>,
    resume_agent_session_id: Option<String>,
    board_prompt_id: Option<String>,
    has_moved_on: Option<bool>,
}

#[derive(Deserialize)]
struct Grid {
    cols: Number,
    rows: Number,
}

#[expect(
    clippy::too_many_lines,
    reason = "a table with one line for each action"
)]
fn act(stage: &Stage, name: &str, with: &Arguments) -> Gave {
    let sessions = &stage.sessions;
    let change = |change: &dyn Fn(&mut SessionState)| {
        sessions.set(|state| change(state));
        Gave::nothing(())
    };
    let first = with.maybe_text(0).unwrap_or_default();
    let second = with.maybe_text(1).unwrap_or_default();
    let options = |index| with.at::<Option<Options>>(index).unwrap_or_default();
    match name {
        "toggleChangesOpen" => Gave::nothing(sessions.toggle_changes_open(first)),
        "setChangesOpen" => {
            Gave::nothing(sessions.set_changes_open(first, with.flag(1), with.maybe_text(2)))
        }
        "toggleArtifactsOpen" => Gave::nothing(sessions.toggle_artifacts_open(first)),
        "openArtifacts" => Gave::nothing(sessions.open_artifacts(first, second, with.text(2))),
        "closeArtifacts" => Gave::nothing(sessions.close_artifacts(first, second)),
        "setArtifactsSelected" => {
            Gave::nothing(sessions.set_artifacts_selected(first, with.maybe_text(1)))
        }
        "setArtifactsLink" => change(&|state| state.set_artifacts_link(first, with.maybe_text(1))),
        "setArtifactsShowVersion" => {
            change(&|state| state.set_artifacts_show_version(first, with.at(1)))
        }
        "setArtifactsPicked" => change(&|state| state.set_artifacts_picked(first, with.at(1))),
        "setArtifactsTyped" => {
            Gave::nothing(sessions.set_artifacts_typed(first, second, with.at(2), with.text(3)))
        }
        "setArtifactsPlace" => Gave::nothing(sessions.set_artifacts_place(first, with.at(1))),
        "setArtifactNotes" => {
            let draft: Option<Shared<ArtifactNotesDraft>> = with.at(2);
            let draft = draft.unwrap_or_else(ArtifactNotesDraft::empty);
            Gave::nothing(sessions.set_artifact_notes(first, second, draft))
        }
        "setChangesSelectedFile" => {
            Gave::nothing(sessions.set_changes_selected_file(first, with.maybe_text(1), with.at(2)))
        }
        "setChangesScope" => Gave::nothing(sessions.set_changes_scope(first, with.at(1))),
        "setChangesFileTreeWidth" => {
            Gave::nothing(sessions.set_changes_file_tree_width(first, with.at(1)))
        }
        "toggleChangesFileViewed" => {
            Gave::nothing(sessions.toggle_changes_file_viewed(first, second))
        }
        "markChangesFileViewed" => Gave::nothing(sessions.mark_changes_file_viewed(first, second)),
        "setChangesViewMode" => Gave::nothing(sessions.set_changes_view_mode(first, with.at(1))),
        "setDividerRatio" => Gave::nothing(sessions.set_divider_ratio(first, with.at(1))),
        "toggleBrowserOpen" => Gave::nothing(sessions.toggle_browser_open(first)),
        "setBrowserOpen" => {
            let options = options(2);
            let options = BrowserOpenOptions {
                hold: options.hold,
                project_id: options.project_id,
            };
            Gave::nothing(sessions.set_browser_open(first, with.flag(1), &options))
        }
        "releaseBrowserHold" => change(&|state| state.release_browser_hold(first)),
        "setBrowserGuest" => change(&|state| state.set_browser_guest(first, with.at(1))),
        "clearBrowserGuest" => change(&|state| state.clear_browser_guest(first, with.at(1))),
        "setBrowserCrashedTasks" => change(&|state| state.set_browser_crashed_tasks(with.at(0))),
        "loadBrowserCrashedTasks" => Gave::later(sessions.load_browser_crashed_tasks()),
        "setBrowserOffscreenTasks" => {
            change(&|state| state.set_browser_offscreen_tasks(with.at(0)))
        }
        "loadBrowserOffscreenTasks" => Gave::later(sessions.load_browser_offscreen_tasks()),
        "refreshBrowserUrl" => change(&|state| state.refresh_browser_url(first)),
        "requestBrowserNavigate" => Gave::nothing(sessions.request_browser_navigate(first, second)),
        "clearBrowserNavigate" => change(&|state| state.clear_browser_navigate(first, with.at(1))),
        "setChangesSelectedCommit" => {
            Gave::nothing(sessions.set_changes_selected_commit(first, with.maybe_text(1)))
        }
        "setChangesHistoryHeight" => {
            Gave::nothing(sessions.set_changes_history_height(first, with.at(1)))
        }
        "requestCompletedView" => change(&|state| state.request_completed_view(with.at(0))),
        "clearCompletedViewRequest" => change(&|state| state.clear_completed_view_request(first)),
        "toggleMaximized" => change(&|state| state.toggle_maximized(first)),
        "hydrateDetailViewStateForTasks" => Gave::nothing(
            sessions.hydrate_detail_view_state_for_tasks(&rows(with.at::<Vec<Task>>(0))),
        ),
        "reloadDetailViewState" => {
            let task: Option<Shared<Task>> = with.at(1);
            Gave::nothing(sessions.reload_detail_view_state(first, task.as_ref()))
        }
        "flushDetailViewSave" => {
            let save = sessions.flush_detail_view_save(first);
            Gave::or_error(async { save.await.map_err(|error| error.message) })
        }
        "flushAllDetailViewSaves" => Gave::nothing(sessions.flush_all_detail_view_saves()),
        "setDetailViewSaveProject" => Gave::nothing(sessions.set_detail_view_save_project(first)),

        "setShellOpen" => change(&|state| state.set_shell_open(first, with.flag(1))),
        "setShellViewMode" => change(&|state| state.set_shell_view_mode(first, with.at(1))),
        "showShell" => Gave::later(sessions.show_shell(first, &with.at(1))),
        "registerShellPaneMount" => change(&|state| state.register_shell_pane_mount(first)),
        "releaseShellPaneMount" => change(&|state| state.release_shell_pane_mount(first)),

        "requestHideCommandBar" => change(&SessionState::request_hide_command_bar),
        "spawnTransientSession" => {
            let options = options(1);
            Gave::or_error(sessions.spawn_transient_session(
                first,
                TransientSpawnOptions {
                    branch: options.branch,
                    grid: options.grid.map(|grid| (grid.cols, grid.rows)),
                    resume_agent_session_id: options.resume_agent_session_id,
                    board_prompt_id: options.board_prompt_id,
                    has_moved_on: options.has_moved_on.map(|moved| {
                        let has_moved_on: Box<dyn Fn() -> bool> = Box::new(move || moved);
                        has_moved_on
                    }),
                },
            ))
        }
        "requestCommandTerminalResume" => {
            change(&|state| state.request_command_terminal_resume(first, second, with.text(2)))
        }
        "takeCommandTerminalResume" => {
            Gave::now(sessions.take_command_terminal_resume(first, second))
        }
        "dropCommandTerminalResumesExcept" => {
            change(&|state| state.drop_command_terminal_resumes_except(first, &with.at(1)))
        }
        "requestCommandTerminalPromptLaunch" => {
            change(&|state| state.request_command_terminal_prompt_launch(first, second))
        }
        "takeCommandTerminalPromptLaunch" => {
            Gave::now(sessions.take_command_terminal_prompt_launch(with.maybe_text(0)))
        }
        "requestCommandTerminalPrompt" => {
            change(&|state| state.request_command_terminal_prompt(first, second, with.text(2)))
        }
        "takeCommandTerminalPrompt" => {
            Gave::now(sessions.take_command_terminal_prompt(first, second))
        }
        "dropCommandTerminalPromptsExcept" => {
            change(&|state| state.drop_command_terminal_prompts_except(first, &with.at(1)))
        }
        "requestCommandTerminalWindowAction" => {
            change(&|state| state.request_command_terminal_window_action(first, second, with.at(2)))
        }
        "takeCommandTerminalWindowAction" => {
            Gave::now(sessions.take_command_terminal_window_action(first, second))
        }
        "adoptTransientSession" => {
            change(&|state| state.adopt_transient_session(first, second, &with.at(2)))
        }
        "requestCommandTerminalReveal" => {
            Gave::nothing(sessions.request_command_terminal_reveal(&with.at(0)))
        }
        "clearCommandTerminalReveal" => change(&|state| state.clear_command_terminal_reveal(first)),
        "killTransientSessionBySlot" => {
            Gave::later(sessions.kill_transient_session_by_slot(first, second, options(2).respawn))
        }
        "clearTransientSessionById" => change(&|state| state.clear_transient_session_by_id(first)),
        "killTransientSessionForProject" => {
            Gave::later(sessions.kill_transient_session_for_project(first))
        }
        "refreshTransientBranchesFromHead" => {
            Gave::later(sessions.refresh_transient_branches_from_head(first, second))
        }
        "injectTransientSettings" => Gave::later(sessions.inject_transient_settings(with.at(0))),
        _ => panic!("no action {name}"),
    }
}

#[test]
fn every_scenario_plays_as_the_original() {
    play_all(&cases("session-scenarios"), act);
}

fn grown(case: &Case, index: usize) -> Vec<Shared<Session>> {
    serde_json::from_value(grow(case.argument(index))).unwrap()
}

fn id_of(session: Option<&Shared<Session>>) -> Option<&str> {
    Some(&session?.id)
}

#[test]
fn what_is_read_from_the_sessions() {
    for case in cases("session-readings") {
        let sessions = grown(&case, 0);
        let activity: IndexMap<String, ActivityState> = case.argument(1);
        let entries: IndexMap<String, Shared<TransientSessionEntry>> = case.argument(2);
        let project_id: Option<String> = case.argument(3);
        let project_id = project_id.as_deref();
        let task_id: String = case.argument(4);
        let session_id: String = case.argument(5);
        let task_owner = ShellPaneOwner::Task {
            task_id: "t1".to_owned(),
        };
        let slot_owner = ShellPaneOwner::CommandTerminal {
            slot: "slot-1".to_owned(),
        };

        let reasons: serde_json::Map<String, Value> = sessions
            .iter()
            .enumerate()
            .map(|(since, session)| {
                (
                    session.id.clone(),
                    json!({ "kind": "idle", "since": since }),
                )
            })
            .collect();
        let mut state = SessionState {
            session_activity: Shared::new(activity.clone()),
            session_activity_reason: serde_json::from_value(reasons.into()).unwrap(),
            shell_open_entities: Shared::new(IndexSet::from(["t1".to_owned()])),
            mounted_shell_panes: Shared::new(IndexMap::from([
                ("b".to_owned(), 1),
                (session_id.clone(), 2),
                ("a".to_owned(), 1),
            ])),
            ..SessionState::default()
        };
        set_sessions(&mut state, sessions.clone());
        let toast = |now: ActivityState| {
            let reason = serde_json::from_value(json!({ "kind": "idle", "since": 1000 })).unwrap();
            idle_toast_subject(&state, &session_id, now, Some(reason))
                .map(|subject| json!([subject.session.id, subject.state, subject.reason]))
        };
        case.assert_returns(&json!({
            "forTask": id_of(find_session_for_task(&sessions, &task_id)),
            "byTask": build_session_by_task_id(&sessions)
                .iter()
                .map(|(task_id, session)| (task_id.clone(), json!(session.id)))
                .collect::<Value>(),
            "hasState": has_session_state(&state, &session_id),
            "designAgent":
                id_of(select_design_agent_session(&sessions, project_id.unwrap_or_default(), &task_id)),
            "workingDesignAgent": working_design_agent_id(&state, &task_id),
            "shownActivity": shown_activity_session_id(&state, &task_id, Some(&session_id)),
            "shownWithNoSession": shown_activity_session_id(&state, &task_id, None),
            "idleToast": toast(ActivityState::Idle),
            "permissionToast": toast(ActivityState::Permission),
            "thinkingToast": toast(ActivityState::Thinking),
            "liveSlots": select_live_command_terminal_slots(&sessions, project_id),
            "projectSessions": select_current_project_transient_session_ids(&entries, project_id),
            "summary": select_command_terminal_summary(&sessions, &activity, project_id),
            "adoptable": id_of(find_adoptable_transient_session(
                &sessions,
                &entries,
                project_id.unwrap_or_default(),
                "slot-1",
            )),
            "recovered": plan_transient_recovery(&sessions, &entries),
            "taskShell": id_of(select_shell_pane_session(&sessions, project_id, Some(&task_owner))),
            "slotShell": id_of(select_shell_pane_session(&sessions, project_id, Some(&slot_owner))),
            "shellOpen": select_shell_pane_open(&state, project_id, &task_owner),
            "mounted": mounted_shell_pane_ids(&state),
            "noneMounted": mounted_shell_pane_ids(&SessionState::default()),
        }));
    }
}

#[test]
fn sessions_that_come_and_go() {
    for case in cases("session-lists") {
        let next: Shared<Session> = serde_json::from_value(grow(case.argument(1))).unwrap();
        let after = |change: &dyn Fn(&mut SessionState)| {
            let mut state = SessionState::default();
            set_sessions(&mut state, grown(&case, 0));
            change(&mut state);
            let ids: Vec<&str> = state
                .sessions
                .iter()
                .map(|session| session.id.as_str())
                .collect();
            let by_task: Vec<(&String, &String)> = state
                .session_by_task_id
                .iter()
                .map(|(task_id, session)| (task_id, &session.id))
                .collect();
            let rows = state
                .sessions
                .iter()
                .chain(state.session_by_task_id.values());
            let is_next: Vec<bool> = rows.map(|row| *row == next).collect();
            json!([ids, by_task, is_next])
        };
        let task_ids: HashSet<String> = case.argument(2);
        case.assert_returns(&json!({
            "upserted": after(&|state| upsert_session(state, &next)),
            "withoutTasks":
                after(&|state| remove_sessions_of_tasks(state, |task_id| task_ids.contains(task_id))),
            "withoutTask": after(&|state| remove_sessions_of_tasks(state, |task_id| task_id == "t1")),
        }));
    }
}
