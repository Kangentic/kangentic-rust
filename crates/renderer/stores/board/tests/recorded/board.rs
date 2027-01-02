//! `src/renderer/stores/board-store/`

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_content::automations::final_line_match::condition_kinds_as_stored;
use kangentic_shared_content::automations::manifest::{AutomationColumnFacts, can_column_run};
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{AutomationTrigger, ColumnAutomation, Swimlane, Task};
use kangentic_ui_stores_board::board::*;
use kangentic_ui_stores_board::window::InProject;
use kangentic_ui_stores_board::{Rows, Shared, rows};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::play::{Arguments, Gave, Stage, play_all};
use super::rows::grow;

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// The project an action names, or the open one when the step leaves it out.
fn project(with: &Arguments, index: usize) -> InProject {
    if with.0.len() > index {
        InProject::Named(with.maybe_text(index).map(str::to_owned))
    } else {
        InProject::Open
    }
}

fn tried<T: Serialize>(work: impl Future<Output = Result<T, CaughtError>> + 'static) -> Gave {
    Gave::or_error(async { work.await.map_err(|error| error.message) })
}

fn whether_ok(work: impl Future<Output = bool> + 'static) -> Gave {
    Gave::later(async { json!({ "ok": work.await }) })
}

#[expect(
    clippy::too_many_lines,
    reason = "a table with one line for each action"
)]
fn act(stage: &Stage, name: &str, with: &Arguments) -> Gave {
    let board = &stage.board;
    let change = |change: &dyn Fn(&mut BoardState)| {
        board.set(|state| change(state));
        Gave::nothing(())
    };
    let first = with.maybe_text(0).unwrap_or_default();
    let second = with.maybe_text(1).unwrap_or_default();
    match name {
        "createTask" => tried(board.create_task(with.at(0))),
        "updateTask" => tried(board.update_task(with.at(0))),
        "deleteTask" => tried(board.delete_task(first)),
        "moveTask" => {
            let skip_confirmation: Option<bool> = with.at(1);
            let skip_confirmation = skip_confirmation.unwrap_or_default();
            whether_ok(board.move_task(with.at(0), skip_confirmation, project(with, 2)))
        }
        "updateAttachmentCount" => {
            change(&|state| state.update_attachment_count(first, with.at(1)))
        }
        "getTasksBySwimlane" => {
            let tasks = board.get().tasks_by_swimlane(first);
            Gave::now(tasks.iter().map(|task| &task.id).collect::<Vec<_>>())
        }
        "setTaskRuntimeOverride" => {
            let mut input: Value = with.at(1);
            input["taskId"] = json!(first);
            tried(board.set_task_runtime_override(serde_json::from_value(input).unwrap()))
        }
        "reorderTaskInColumn" => {
            let groups: Option<HashMap<String, String>> = with.at(4);
            let group_of = groups.map(|groups| {
                move |task_id: &str| match groups.get(task_id).map(String::as_str) {
                    Some("holding") => RunGroup::Holding,
                    Some("inLine") => RunGroup::InLine,
                    _ => RunGroup::Parked,
                }
            });
            let group_of = group_of
                .as_ref()
                .map(|group_of| group_of as &dyn Fn(&str) -> _);
            Gave::later(board.reorder_task_in_column(
                first,
                second,
                with.text(2),
                with.text(3),
                group_of,
            ))
        }

        "createSwimlane" => tried(board.create_swimlane(with.at(0), project(with, 1))),
        "updateSwimlane" => tried(board.update_swimlane(with.at(0), project(with, 1))),
        "deleteSwimlane" => tried(board.delete_swimlane(first, project(with, 1))),
        "reorderSwimlanes" => Gave::later(board.reorder_swimlanes(with.at(0), project(with, 1))),
        "loadBoardProfiles" => Gave::later(board.load_board_profiles()),
        "saveBoardProfiles" => Gave::later(board.save_board_profiles(with.at(0), project(with, 1))),

        "loadAutomations" => Gave::later(board.load_automations()),
        "replaceAutomationsForColumn" => {
            tried(board.replace_automations_for_column(first, with.at(1), project(with, 2)))
        }
        "runAutomationAgain" => {
            tried(board.run_automation_again(first, second, with.maybe_text(2)))
        }

        "loadArchivedTasks" => tried(board.load_archived_tasks()),
        "acquireArchiveView" => change(&BoardState::acquire_archive_view),
        "releaseArchiveView" => change(&BoardState::release_archive_view),
        "archiveTask" => Gave::nothing(board.archive_task(first)),
        "unarchiveTask" => whether_ok(board.unarchive_task(with.at(0))),
        "deleteArchivedTask" => Gave::later(board.delete_archived_task(first)),
        "bulkDeleteArchivedTasks" => Gave::later(board.bulk_delete_archived_tasks(with.at(0))),
        "bulkUnarchiveTasks" => Gave::later(board.bulk_unarchive_tasks(with.at(0), second)),

        "setCompletingTask" => {
            let completing: Option<Shared<CompletingTask>> = with.at(0);
            let options: Option<HashMap<String, bool>> = with.at(1);
            let gated = options.is_some_and(|options| options["gated"]);
            Gave::nothing(board.set_completing_task(completing.as_ref(), gated))
        }
        "markCompletionAnimationDone" => Gave::nothing(board.mark_completion_animation_done(first)),
        "approveCompletion" => Gave::nothing(board.approve_completion(first)),
        "cancelCompletion" => Gave::nothing(board.cancel_completion(first)),
        "finalizeCompletion" => Gave::later(board.finalize_completion()),
        "clearRecentlyArchived" => change(&BoardState::clear_recently_archived),
        "addCompletingTaskId" => change(&|state| state.add_completing_task_id(first)),
        "removeCompletingTaskId" => change(&|state| state.remove_completing_task_id(first)),

        "requestDoneConfirmAnimated" => {
            change(&|state| state.request_done_confirm_animated(&with.at(0), with.at(1)))
        }
        "requestDoneConfirmDirect" => {
            change(&|state| state.request_done_confirm_direct(&with.at(0), with.at(1), with.at(2)))
        }
        "confirmPendingDone" => Gave::later(board.confirm_pending_done()),
        "cancelPendingDone" => Gave::nothing(board.cancel_pending_done()),
        "enqueueMoveConfirm" => change(&|state| state.enqueue_move_confirm(with.at(0))),
        "confirmPendingMove" => Gave::later(board.confirm_pending_move()),
        "cancelPendingMove" => Gave::nothing(board.cancel_pending_move()),

        "setConfigWarnings" => change(&|state| state.set_config_warnings(with.at(0))),
        "receiveOpenConfigWarnings" => {
            Gave::nothing(board.receive_open_config_warnings(first, with.at(1)))
        }
        "fetchOpenConfigWarnings" => Gave::later(board.fetch_open_config_warnings(first)),
        "dismissConfigWarnings" => change(&BoardState::dismiss_config_warnings),
        "setPendingConfigChange" => change(&|state| state.pending_config_change = with.at(0)),
        "applyConfigChange" => Gave::later(board.apply_config_change()),
        "dismissConfigChange" => change(&BoardState::dismiss_config_change),
        "loadBoard" => Gave::later(board.load_board()),
        "loadShortcuts" => Gave::later(board.load_shortcuts()),

        "setActiveView" => Gave::nothing(board.set_active_view(with.at(0))),
        "openBoardManager" => change(&|state| state.open_board_manager(with.maybe_text(0))),
        "closeBoardManager" => change(&BoardState::close_board_manager),
        "togglePriorityFilter" => change(&|state| state.toggle_priority_filter(with.at(0))),
        "toggleLabelFilter" => change(&|state| state.toggle_label_filter(first)),
        "clearBoardFilters" => change(&BoardState::clear_board_filters),
        "setBoardSearchQuery" => change(&|state| state.board_search_query = with.at(0)),
        "requestBoardSearchFocus" => change(&BoardState::request_board_search_focus),
        "requestNewTask" => change(&BoardState::request_new_task),
        "dismissNewTask" => change(&BoardState::dismiss_new_task),
        "pinTaskLane" => change(&|state| state.pin_task_lane(first, with.at(1))),
        "dropTaskLanePin" => change(&|state| state.drop_task_lane_pin(first, second)),
        "showBoard" => Gave::nothing(board.show_board(first)),
        "showBoardOfTask" => Gave::nothing(board.show_board_of_task(first)),
        "readOpenBoard" => Gave::now(read_open_board(stage)),
        "clearLanePins" => change(&BoardState::clear_lane_pins),
        _ => panic!("no action {name}"),
    }
}

/// What a screen of one board reads, which of it is the very list of the read before, and which is the store's own.
fn read_open_board(stage: &Stage) -> Value {
    fn ids_of<T: Serialize>(rows: &Rows<T>) -> Vec<Value> {
        rows.iter().map(|row| json!(row)["id"].take()).collect()
    }
    let state = stage.board.get();
    let lists = (
        state.open_lanes(),
        state.open_tasks(),
        state.open_archived_tasks(),
        state.other_board_task_ids(),
    );
    let (lanes, tasks, archived, others) = &lists;
    let mut sorted: Vec<&String> = others.iter().collect();
    sorted.sort();
    let last = stage.read_last.borrow();
    let same = last.as_ref().map_or([false; 4], |last| {
        [
            *lanes == last.0,
            *tasks == last.1,
            *archived == last.2,
            *others == last.3,
        ]
    });
    drop(last);
    let shown = json!({
        "board": state.open_board(),
        "lanes": ids_of(lanes),
        "tasks": ids_of(tasks),
        "archived": ids_of(archived),
        "others": sorted,
        "count": state.open_archived_count(),
        "same": same,
        "whole": [
            *lanes == state.swimlanes,
            *tasks == state.tasks,
            *archived == state.archived_tasks,
        ],
    });
    stage.read_last.replace(Some(lists));
    shown
}

#[test]
fn a_board_of_several_shows_as_in_the_original() {
    play_all(&cases("newer/open-board"), act);
}

#[test]
fn every_scenario_plays_as_the_original() {
    play_all(&cases("board-scenarios"), act);
}

fn grown<T: DeserializeOwned>(case: &Case, index: usize) -> Rows<T> {
    let rows = grow(case.argument(index));
    serde_json::from_value(rows.clone()).unwrap_or_else(|error| panic!("{error}: {rows}"))
}

/// Which rows of `now` are the very ones `before` had.
fn kept<T: Serialize>(before: &[Shared<T>], now: &[Shared<T>]) -> Vec<bool>
where
    Shared<T>: PartialEq,
{
    now.iter().map(|row| before.contains(row)).collect()
}

#[test]
fn unchanged_tasks_stay_the_same_rows() {
    for case in cases("shared-tasks") {
        let before: Rows<Task> = grown(&case, 0);
        let next: Rows<Task> = grown(&case, 1);
        case.assert_returns(&kept(&before, &share_tasks(&before, next.to_vec())));
    }
}

#[test]
fn unchanged_columns_stay_the_same_rows() {
    for case in cases("shared-swimlanes") {
        let before: Rows<Swimlane> = grown(&case, 0);
        let next: Rows<Swimlane> = grown(&case, 1);
        let now = share_swimlanes(&before, next.to_vec());
        case.assert_returns(&json!({ "kept": kept(&before, &now), "whole": now == before }));
    }
}

/// Its other fields are the same, so a list compared without this one would leave the column on its old board.
#[test]
fn a_column_that_changed_its_board_is_another_row() {
    let case = cases("shared-swimlanes").remove(0);
    let before: Rows<Swimlane> = grown(&case, 0);
    let mut next: Vec<Shared<Swimlane>> = before.to_vec();
    next[0] = Shared::new(Swimlane {
        board_id: "bugs".to_owned(),
        ..Swimlane::clone(&before[0])
    });
    let now = share_swimlanes(&before, next);
    assert!(now.len() > 1);
    assert_eq!(now[0].board_id, "bugs");
    let mut expected = vec![true; now.len()];
    expected[0] = false;
    assert_eq!(kept(&before, &now), expected);
}

#[test]
fn a_fresh_list_settles_the_pins() {
    for case in cases("settled-pins") {
        let pins: Shared<IndexMap<String, LanePin>> = case.argument(0);
        let now = reconcile_lane_pins(&pins, &grown(&case, 1));
        case.assert_returns(&json!({ "pins": now, "whole": now == pins }));
    }
}

/// `runnableAutomationCounts` over `toDraft`, which belong to the board manager's crate.
fn count(
    rows: &[&ColumnAutomation],
    column: &Swimlane,
    reports_turn_end: Option<bool>,
    reports_user_messages: Option<bool>,
) -> AutomationCounts {
    let facts = AutomationColumnFacts {
        auto_spawn: column.auto_spawn,
        role: column.role.as_ref().and_then(|role| role.known()),
        reports_turn_end,
        reports_user_messages,
    };
    let runs = |row: &&&ColumnAutomation| {
        let source = condition_kinds_as_stored(
            &row.trigger,
            row.condition.as_deref(),
            row.final_line.as_deref(),
            Some(&row.text_match_source),
        )
        .text_match_source;
        let (kind, trigger) = (row.r#type.known().unwrap(), row.trigger.known().unwrap());
        row.enabled && can_column_run(kind, &facts, trigger, Some(source)).is_ok()
    };
    let at = |trigger: AutomationTrigger| {
        rows.iter()
            .filter(runs)
            .filter(|row| row.trigger == trigger)
            .count()
    };
    AutomationCounts {
        enter: at(AutomationTrigger::Enter),
        turn_end: at(AutomationTrigger::TurnEnd),
        exit: at(AutomationTrigger::Exit),
    }
}

#[test]
fn a_column_counts_its_own_automations() {
    // The columns of the recording `automation-counts`, which `fixtures/record/board.ts` starts every board
    // with too.
    let scenario: Value = cases("board-scenarios")[2].argument(0);
    let lanes: Vec<Swimlane> =
        serde_json::from_value(grow(scenario["board"]["swimlanes"].clone())).unwrap();
    for case in cases("automation-counts") {
        let state = BoardState {
            automations: serde_json::from_value(grow(case.argument(0))).unwrap(),
            swimlanes: Shared::new(rows(lanes.clone())),
            ..BoardState::default()
        };
        let swimlane_id: String = case.argument(1);
        case.assert_returns(&select_automation_counts(
            &state,
            &swimlane_id,
            |rows, column| count(rows, column, case.argument(2), case.argument(3)),
        ));
    }
}
