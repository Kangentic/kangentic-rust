//! The rules the commands share.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_common::shared::priority_scale::priority_scale_from;
use kangentic_database::{Stamps, project_in_memory};
use kangentic_db_repositories::{BoardRepository, SwimlaneRepository, TaskRepository};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{AppConfigBacklogPriority, Number, SwimlaneRole, Task};
use rusqlite::Connection;
use serde_json::{Value, json};

use super::world::{agent_state, knowledge_read, on_one_thread, running_work};
use crate::app::{Knowledge, TaskKnowledgeRead};
use crate::app::{SessionFiles, ThisDisk};
use crate::automations::read_condition_param;
use crate::columns::column_enums::{enum_words, parse_enum_param};
use crate::columns::column_resolver::{ColumnChoice, resolve_column};
use crate::error::CommandError;
use crate::sessions::bounded_tail_read::{BoundedTail, read_bounded_tail};
use crate::tasks::label_and_priority::{
    checked_priority, describe_priority_scale, label_list, priority_name, split_label_entries,
};
use crate::tasks::running_work_guard::{
    RunningWorkTeardown, running_work_refusal, teardown_of_column,
};
use crate::tasks::task_edit_note::{
    DescriptionChange, DesignSaveNoteInput, TaskEditNoteInput, agent_can_run,
    build_design_save_note, build_task_edit_note, column_with_agent_state, edit_note_failed_reply,
    edit_note_reply,
};
use crate::tasks::task_knowledge_lines::task_knowledge_for;
use crate::tasks::task_ordering::{
    clamp_slot, compute_ids_with_task_at_slot, compute_reordered_ids, resolve_raw_position,
};
use crate::tasks::task_resolver::resolve_task;

fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}

struct NoStamps;

impl Stamps for NoStamps {
    fn now(&self) -> String {
        "t".to_owned()
    }

    fn new_id(&self) -> String {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        format!("id-{}", NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

fn board(rows: &[String]) -> Connection {
    let connection = project_in_memory(&NoStamps).unwrap();
    for statement in rows {
        connection.execute_batch(statement).unwrap();
    }
    connection
}

/// A number, where the recording has the infinities and `NaN` as text.
fn number(value: &Value) -> f64 {
    match value {
        Value::String(text) => text.parse().unwrap(),
        value => value.as_f64().unwrap(),
    }
}

#[test]
fn a_task_is_named_by_its_number_or_its_id() {
    let task = |id: &str, number: u32| {
        format!(
            "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
             SELECT '{id}', 'Task', {number}, id, {number}, 't', 't' FROM swimlanes WHERE role = 'todo'"
        )
    };
    let board = board(&[task("one", 1), task("12", 2), task("#x", 3)]);
    let tasks = TaskRepository::new(&board, &NoStamps);
    for case in cases("resolve-task") {
        let found = resolve_task(&tasks, &case.argument::<String>(0)).unwrap();
        case.assert_returns(&found.map(|task| task.id));
    }
}

#[test]
fn a_column_is_named_whatever_the_case_of_its_letters() {
    for case in cases("resolve-column") {
        let board = board(&case.argument::<Vec<String>>(0));
        let options: Value = case.argument(3);
        let role: Option<String> = case.argument(2);
        let choice = ColumnChoice {
            default_role: match role.as_deref() {
                Some("done") => SwimlaneRole::Done,
                _ => SwimlaneRole::Todo,
            },
            include_archived_done: options["includeArchivedDone"] == json!(true),
            refuse_done: options["refuseDone"].as_str(),
        };
        let name: Option<String> = case.argument(1);
        let home = BoardRepository::new(&board, &NoStamps).home().unwrap().id;
        let name = name.as_deref();
        case.assert_returns(
            &match resolve_column(&board, &NoStamps, &home, name, choice) {
                Ok(found) => {
                    let names = found
                        .all_swimlanes
                        .iter()
                        .map(|column| column.name.as_str());
                    json!([found.swimlane.name, names.collect::<Vec<_>>()])
                }
                Err(CommandError::Declined(error)) => json!({ "error": error }),
                Err(other) => panic!("{other}"),
            },
        );
    }
}

#[test]
fn a_setting_takes_only_its_own_words() {
    for case in cases("enum-param") {
        let raw = case
            .raw_argument(0)
            .filter(|value| value.get("$js").is_none());
        let field: String = case.argument(2);
        let words = enum_words(&field).unwrap();
        assert_eq!(case.argument::<Vec<String>>(1), words);
        case.assert_returns(&match parse_enum_param(raw, words, &field) {
            Ok(word) => json!({ "value": word }),
            Err(error) => json!({ "error": error.to_string() }),
        });
    }
}

#[test]
fn a_rows_condition_has_two_kinds() {
    for case in cases("condition-param") {
        let given = |index| {
            case.raw_argument(index)
                .filter(|value| value.get("$js").is_none())
        };
        let read = read_condition_param(given(0), given(1), case.argument(2));
        case.assert_returns(&match read {
            Ok(read) => json!({
                "condition": read.condition,
                "finalLine": read.final_line,
                "textMatchSource": read.text_match_source,
            }),
            Err(error) => json!({ "error": error }),
        });
    }
}

#[test]
fn labels_come_with_or_without_a_color() {
    for case in cases("label-entries") {
        let entries: Value = case.argument(0);
        let split = split_label_entries(label_list(Some(&entries)).unwrap().unwrap_or_default());
        case.assert_returns(&json!({ "names": split.names, "colors": split.colors }));
    }
    let refused = label_list(Some(&json!("ui"))).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "labels must be a list of names or { name, color } entries."
    );
}

#[test]
fn a_priority_is_a_place_on_the_scale() {
    for case in cases("priority-errors") {
        let priority: Value = case.argument(0);
        let scale: Vec<AppConfigBacklogPriority> = case.argument(1);
        let refused = checked_priority(Some(&priority), &scale).err();
        case.assert_returns(&refused.map(|error| error.to_string()));
    }
    for case in cases("priority-scale") {
        let own: Vec<AppConfigBacklogPriority> = case.argument(0);
        let scale = priority_scale_from(Some(&own));
        let names = [0.0, 1.0, 3.0, 9.0].map(|index| priority_name(Number::new(index), &scale));
        let all = [vec![describe_priority_scale(&scale)], names.to_vec()].concat();
        case.assert_returns(&all);
    }
}

#[test]
fn a_task_goes_to_a_place_in_its_column() {
    for case in cases("clamp-slot") {
        case.assert_returns(&clamp_slot(number(&case.argument(0)), case.argument(1)));
    }
    for case in cases("reordered-ids") {
        let (current, requested): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        case.assert_returns(&compute_reordered_ids(&current, &requested));
    }
    for case in cases("ids-at-slot") {
        let (current, id): (Vec<String>, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&compute_ids_with_task_at_slot(
            &current,
            &id,
            case.argument(2),
        ));
    }
    for case in cases("raw-position") {
        let ordered: Vec<Number> = case.argument(0);
        case.assert_returns(&resolve_raw_position(
            &ordered,
            case.argument(1),
            case.argument(2),
        ));
    }
}

#[test]
fn a_note_quotes_what_an_edit_wrote() {
    for case in cases("edit-note") {
        let input: Value = case.argument(0);
        let texts =
            |value: &Value| -> Vec<String> { serde_json::from_value(value.clone()).unwrap() };
        let description = input["description"]
            .as_object()
            .map(|change| DescriptionChange {
                replaced: change["replaced"].as_bool().unwrap(),
                edited_spans: texts(&change["editedSpans"]),
                appended: change["appended"].as_str().map(str::to_owned),
            });
        case.assert_returns(&build_task_edit_note(&TaskEditNoteInput {
            display_id: Number::new(number(&input["displayId"])),
            description,
            attachments_added: serde_json::from_value(input["attachmentsAdded"].clone()).unwrap(),
            editor_task_display_id: input["editorTaskDisplayId"].as_f64().map(Number::new),
        }));
    }
    for case in cases("design-save-note") {
        let input: Value = case.argument(0);
        let owner_notes: Vec<String> = serde_json::from_value(input["ownerNotes"].clone()).unwrap();
        case.assert_returns(&build_design_save_note(&DesignSaveNoteInput {
            version: Number::new(number(&input["version"])),
            artifact_name: input["artifactName"].as_str().unwrap(),
            column: input["column"].as_str().unwrap(),
            owner_notes: &owner_notes,
        }));
    }
}

#[test]
fn the_editor_hears_what_the_tasks_agent_does() {
    for case in cases("edit-note-replies") {
        let state = case
            .argument::<Option<String>>(0)
            .map(|state| agent_state(&state));
        case.assert_returns(&json!([
            state.and_then(|state| edit_note_reply(state, "Testing")),
            column_with_agent_state("Testing", state),
            edit_note_failed_reply(Number::new(4.0)),
        ]));
    }
    let board = board(&[]);
    let mut task = some_task(&board);
    for case in cases("agent-can-run") {
        task.archived_at = case.argument(0);
        let role: Option<SwimlaneRole> = case.argument(1);
        case.assert_returns(&agent_can_run(&task, role));
    }
}

fn some_task(board: &Connection) -> Task {
    let sql =
        "INSERT INTO tasks (id, title, display_id, swimlane_id, position, created_at, updated_at)
        SELECT 't', 'A \"task\"', 5, id, 0, 't', 't' FROM swimlanes WHERE role = 'todo'";
    board.execute_batch(sql).unwrap();
    let task = TaskRepository::new(board, &NoStamps)
        .get_by_id("t")
        .unwrap();
    task.unwrap()
}

#[test]
fn running_work_is_not_ended() {
    let task = some_task(&board(&[]));
    for case in cases("running-work") {
        let teardown: Value = case.argument(1);
        let column_name = teardown["columnName"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let teardown = match teardown["kind"].as_str().unwrap() {
            "delete" => RunningWorkTeardown::Delete,
            "todo" => RunningWorkTeardown::Todo { column_name },
            _ => RunningWorkTeardown::Done { column_name },
        };
        let work = running_work(&case.argument(0));
        case.assert_returns(&running_work_refusal(&task, &work, &teardown));
    }
}

/// A task in To Do has no work that going to another board's To Do could end, so nobody has to approve that.
#[test]
fn only_a_move_out_of_work_ends_it() {
    let board = board(&[]);
    let columns = SwimlaneRepository::new(&board, &NoStamps)
        .list_home()
        .unwrap();
    let column = |role: Option<SwimlaneRole>| {
        let mut columns = columns.iter();
        columns
            .find(|column| column.role == role.map(Into::into))
            .unwrap()
    };
    let (to_do, done) = (SwimlaneRole::Todo, SwimlaneRole::Done);
    let (to_do, work, done) = (column(Some(to_do)), column(None), column(Some(done)));
    let column_name = to_do.name.clone();
    let starts_over = Some(RunningWorkTeardown::Todo { column_name });
    assert_eq!(teardown_of_column(to_do, Some(to_do)), None);
    assert_eq!(teardown_of_column(to_do, Some(work)), starts_over);
    assert_eq!(teardown_of_column(to_do, Some(done)), starts_over);
    assert_eq!(teardown_of_column(to_do, None), starts_over);
    assert_eq!(teardown_of_column(work, Some(to_do)), None);
    let column_name = done.name.clone();
    let finishes = Some(RunningWorkTeardown::Done { column_name });
    assert_eq!(teardown_of_column(done, Some(to_do)), finishes);
}

struct Index {
    known: Value,
    asked: RefCell<Vec<Vec<String>>>,
}

impl Knowledge for Index {
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead> {
        self.asked.borrow_mut().push(task_ids.to_vec());
        Box::pin(async { knowledge_read(&self.known) })
    }
}

#[test]
fn what_the_index_knows_of_the_first_tasks_is_told() {
    let commit = |sha: &str| json!({ "sha": sha.repeat(40), "subject": format!("Subject {sha}"), "committedAt": "2026-08-04T12:00:00.000Z" });
    let by_task = json!({
        "a": { "summary": { "text": "It works.", "writtenAt": "2026-08-05T12:00:00.000Z" }, "commits": [commit("a"), commit("b")], "commitCount": 4, "changedFiles": ["a.ts", "b.ts"], "changedFileCount": 2 },
        "b": { "summary": null, "commits": [], "commitCount": 0, "changedFiles": ["c.ts"], "changedFileCount": 9 },
        "c": { "summary": null, "commits": [], "commitCount": 0, "changedFiles": [], "changedFileCount": 0 },
    });
    for case in cases("task-knowledge") {
        let mut known: Value = case.argument(0);
        known["byTask"] = by_task.clone();
        let index = Index {
            known,
            asked: RefCell::default(),
        };
        let tasks: Vec<(String, bool)> = case
            .argument::<Vec<Value>>(1)
            .iter()
            .map(|task| {
                let id = task["id"].as_str().unwrap().to_owned();
                (id, task["finished"].as_bool().unwrap())
            })
            .collect();
        let known = on_one_thread(task_knowledge_for(&index, &tasks));
        let lines: IndexMap<String, Vec<String>> = known.lines_by_task;
        case.assert_returns(&json!({
            "asked": index.asked.take(),
            "lines": lines.into_iter().collect::<Vec<_>>(),
            "said": known.notes,
            "known": known.knowledge_by_task.keys().collect::<Vec<_>>(),
        }));
    }
}

/// The original reads the real disk here, so these are the cases of its own callers' tests.
#[test]
fn the_end_of_a_large_file_starts_at_a_whole_line() {
    let folder = tempfile::tempdir().unwrap();
    let path_of = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
    let path = path_of("log.jsonl");
    std::fs::write(&path, "first\nsecond\nthird\n").unwrap();
    let read = |max_bytes| on_one_thread(read_bounded_tail(&ThisDisk, &path, max_bytes)).unwrap();
    let tail = |content: &str, truncated| BoundedTail {
        content: content.to_owned(),
        truncated,
        total_bytes: 19,
    };
    assert_eq!(read(19), tail("first\nsecond\nthird\n", false));
    assert_eq!(read(18), tail("second\nthird\n", true));
    // A cut right after a line end still drops the first line, as the original does.
    assert_eq!(read(13), tail("third\n", true));
    assert_eq!(read(1), tail("", true));
    // With no line end in it, all that was read stays.
    std::fs::write(&path, "one line, no end...").unwrap();
    assert_eq!(read(6), tail("end...", true));
    // A letter of two bytes on the cut. With no line end what is left of it reads as Node reads half a letter.
    std::fs::write(&path, "né\nsecond\nthird\n..").unwrap();
    assert_eq!(read(17), tail("second\nthird\n..", true));
    std::fs::write(&path, "one line, not é end").unwrap();
    let half = read(5);
    assert_eq!(
        (half.content.as_str(), half.truncated),
        ("\u{FFFD} end", true)
    );
    let none = path_of("none");
    let missing = on_one_thread(read_bounded_tail(&ThisDisk, &none, 5)).unwrap_err();
    let expected = format!("ENOENT: no such file or directory, stat '{none}'");
    assert_eq!(missing.message, expected);
    assert!(ThisDisk.exists(&path) && !ThisDisk.exists(&none));
}
