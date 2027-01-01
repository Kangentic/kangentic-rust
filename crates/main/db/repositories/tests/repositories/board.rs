//! What a board keeps besides its tasks: imported issues, issue links, the backlog, columns and their automations.

use std::collections::HashSet;

use kangentic_database::DatabaseKind::Project;
use kangentic_db_repositories::{
    AutomationRepository, BacklogRepository, BoardRepository, ExternalOrigin, IssueLinkOwner,
    IssueLinkRepository, RemoteItemCacheRepository, SessionTypedMessageRepository,
    SwimlaneRepository, TYPED_MESSAGES_KEPT_PER_SESSION, column_name_key,
    delete_swimlane_row_with_references, is_whole_max_runs, normalize_condition,
    normalize_final_line, normalize_max_runs, parse_issue_links_column, parse_string_list,
    rename_automation_column_references, typed_message_key,
};
use kangentic_port_fixtures::load;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::AutomationWriteInput;
use serde::Deserialize;
use serde_json::json;

use crate::harness::{CRATE, World, answer, replay};

#[test]
fn remote_item_cache() {
    replay("remote-item-cache", Project, |world, method, values| {
        let cache = RemoteItemCacheRepository::new(&world.connection);
        let (source, repository) = (values.get(0), values.text(1));
        match method {
            "getForSource" => answer(cache.get_for_source(source, &repository)),
            "getOldestFetchedAt" => answer(cache.get_oldest_fetched_at(source, &repository)),
            "getWatermark" => answer(cache.get_watermark(source, &repository)),
            "count" => answer(cache.count(source, &repository)),
            "upsertMany" => answer(cache.upsert_many(
                source,
                &repository,
                &values.get::<Vec<_>>(2),
                &values.text(3),
            )),
            "pruneMissing" => {
                answer(cache.prune_missing(source, &repository, &values.get::<Vec<_>>(2)))
            }
            "clear" => answer(cache.clear(source, &repository)),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn session_typed_messages() {
    replay(
        "session-typed-messages",
        Project,
        |world, method, values| {
            let messages = SessionTypedMessageRepository::new(&world.connection, &world.stamps);
            match method {
                "record" => answer(messages.record(&values.text(0), &values.text(1))),
                "keysForSession" => answer(messages.keys_for_session(&values.text(0))),
                "keysForSessions" => answer(messages.keys_for_sessions(&values.get::<Vec<_>>(0))),
                other => panic!("{other}"),
            }
        },
    );
    for case in load(CRATE, "typed-message-key") {
        case.assert_returns(&typed_message_key(&case.argument::<String>(0)));
    }
    for case in load(CRATE, "typed-messages-kept") {
        case.assert_returns(&TYPED_MESSAGES_KEPT_PER_SESSION);
    }
}

#[derive(Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum Owner {
    Task { task_id: String },
    BacklogTask { backlog_task_id: String },
}

impl Owner {
    fn as_owner(&self) -> IssueLinkOwner<'_> {
        match self {
            Self::Task { task_id } => IssueLinkOwner::Task(task_id),
            Self::BacklogTask { backlog_task_id } => IssueLinkOwner::BacklogTask(backlog_task_id),
        }
    }
}

#[test]
fn issue_links() {
    replay("issue-links", Project, |world, method, values| {
        let links = IssueLinkRepository::new(&world.connection, &world.stamps);
        let owner = |index| values.get::<Owner>(index);
        match method {
            "list" => answer(links.list(owner(0).as_owner())),
            "add" => answer(links.add(owner(0).as_owner(), &values.get::<Vec<_>>(1))),
            "remove" => answer(links.remove(owner(0).as_owner(), &values.get::<Vec<_>>(1))),
            "apply" => answer(links.apply(owner(0).as_owner(), &values.get(1))),
            "listUntitled" => {
                let skip = values.get::<Option<HashSet<String>>>(1).unwrap_or_default();
                answer(links.list_untitled(values.get(0), &skip))
            }
            "setTitle" => answer(links.set_title(&values.text(0), &values.text(1))),
            "move" => answer(links.move_all(owner(0).as_owner(), owner(1).as_owner())),
            "deleteAll" => answer(links.delete_all(owner(0).as_owner())),
            other => panic!("{other}"),
        }
    });
    for case in load(CRATE, "parse-issue-links-column") {
        case.assert_returns(&parse_issue_links_column(
            case.argument::<Option<String>>(0).as_deref(),
        ));
    }
}

#[test]
fn backlog() {
    replay("backlog", Project, |world, method, values| {
        let backlog = BacklogRepository::new(&world.connection, &world.stamps);
        match method {
            "list" => answer(backlog.list()),
            "getById" => answer(backlog.get_by_id(&values.text(0))),
            "create" => {
                let gitlab = values.get::<Option<Vec<String>>>(1).unwrap_or_default();
                answer(backlog.create(values.get(0), &IssueLinkServers { gitlab }))
            }
            "listIssueLinks" => answer(backlog.list_issue_links(&values.text(0))),
            "update" => answer(backlog.update(values.get(0))),
            "delete" => answer(backlog.delete(&values.text(0))),
            "reorder" => answer(
                backlog.reorder(&values.get::<Vec<_>>(0), values.optional_text(1).as_deref()),
            ),
            "bulkDelete" => answer(backlog.bulk_delete(&values.get::<Vec<_>>(0))),
            "renameLabel" => answer(backlog.rename_label(&values.text(0), &values.text(1))),
            "deleteLabel" => answer(backlog.delete_label(&values.text(0))),
            "remapPriorities" => answer(backlog.remap_priorities(values.new_levels(0))),
            "findByExternalIds" => answer(backlog.find_by_external_ids(
                &values.text(0),
                &values.get::<Vec<_>>(1),
                values.optional_text(2).as_deref(),
            )),
            "createFromTask" => answer(backlog.create_from_task(
                values.text(0),
                values.text(1),
                values.get(2),
                values.get(3),
                values.get::<Option<ExternalOrigin>>(4).unwrap_or_default(),
                values.get(5),
            )),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn automations() {
    replay("automations", Project, |world, method, values| {
        let automations = AutomationRepository::new(&world.connection, &world.stamps, &world.asked);
        match method {
            "listAll" => answer(automations.list_all()),
            "listForColumn" => answer(automations.list_for_column(&values.text(0))),
            "getById" => answer(automations.get_by_id(&values.text(0))),
            "getForTrigger" => answer(automations.get_for_trigger(&values.text(0), values.get(1))),
            "replaceForColumn" => {
                let rows: Vec<AutomationWriteInput> = values.get(1);
                answer(automations.replace_for_column(&values.text(0), &rows))
            }
            "deleteForColumn" => answer(automations.delete_for_column(&values.text(0))),
            "remapFilterPriorities" => {
                answer(automations.remap_filter_priorities(values.new_levels(0)))
            }
            // Without boards every column is on the one of the renamed column.
            "renameColumn" => {
                let columns = SwimlaneRepository::new(&world.connection, &world.stamps).list_all();
                let columns = columns.unwrap();
                let on_board: Vec<&str> = columns.iter().map(|column| column.id.as_str()).collect();
                answer(rename_automation_column_references(
                    &world.connection,
                    &values.text(0),
                    &values.text(1),
                    &on_board,
                ))
            }
            other => panic!("{other}"),
        }
    });
}

/// A change marks a board other than the home board, and a new name stays on the board of its column.
#[test]
fn automations_of_two_boards() {
    replay(
        "newer/automations-of-boards",
        Project,
        |world, method, values| {
            let automations =
                AutomationRepository::new(&world.connection, &world.stamps, &world.asked);
            match method {
                "replaceForColumn" => {
                    let rows: Vec<AutomationWriteInput> = values.get(1);
                    answer(automations.replace_for_column(&values.text(0), &rows))
                }
                "renameColumn" => {
                    let on_board: Vec<String> = values.get(2);
                    let on_board: Vec<&str> = on_board.iter().map(String::as_str).collect();
                    answer(rename_automation_column_references(
                        &world.connection,
                        &values.text(0),
                        &values.text(1),
                        &on_board,
                    ))
                }
                other => panic!("{other}"),
            }
        },
    );
}

#[test]
fn boards() {
    replay("newer/boards", Project, |world, method, values| {
        let boards = BoardRepository::new(&world.connection, &world.stamps);
        match method {
            "list" => answer(boards.list()),
            "home" => answer(boards.home()),
            "getById" => answer(boards.get_by_id(&values.text(0))),
            "create" => answer(boards.create(values.text(0), values.optional_text(1))),
            "rename" => answer(boards.rename(&values.text(0), &values.text(1))),
            "reorder" => answer(boards.reorder(&values.get::<Vec<_>>(0))),
            "setHome" => answer(boards.set_home(&values.text(0))),
            "takeFileIdentity" => {
                answer(boards.take_file_identity(&values.text(0), &values.text(1), &values.text(2)))
            }
            "idsNeedingWrite" => answer(boards.ids_needing_write()),
            "setNeedingWrite" => answer(boards.set_needing_write(&values.get::<Vec<_>>(0))),
            "idsNotWritten" => answer(boards.ids_not_written()),
            "noteWritten" => answer(boards.note_written(&values.get::<Vec<_>>(0))),
            "setUnwrittenTeamColumns" => {
                answer(boards.set_unwritten_team_columns(&values.text(0), &values.get::<Vec<_>>(1)))
            }
            "unwrittenTeamSections" => answer(boards.unwritten_team_sections()),
            "deleteIfEmpty" => answer(boards.delete_if_empty(&values.text(0))),
            other => panic!("{other}"),
        }
    });
}

/// A trigger of a later version has no position in the original, which its database driver stores as NULL. The
/// recorder's own driver refuses such a value, so this is not recorded.
#[test]
fn a_trigger_that_is_not_known_changes_nothing() {
    let world = World::new(Project);
    let automations = AutomationRepository::new(&world.connection, &world.stamps, &world.asked);
    let columns = SwimlaneRepository::new(&world.connection, &world.stamps);
    let column = columns.list_home().unwrap().remove(0).id;
    let automation = |name: &str, trigger: &str| -> AutomationWriteInput {
        serde_json::from_value(json!({
            "name": name, "type": "send_message", "trigger": trigger, "enabled": true, "config": {},
            "final_line": null, "text_match_source": "agent", "filter": null,
        }))
        .unwrap()
    };
    let before = automations
        .replace_for_column(&column, &[automation("Old", "enter")])
        .unwrap();
    let written = automations.replace_for_column(
        &column,
        &[automation("New", "enter"), automation("Later", "later")],
    );
    assert_eq!(
        written.unwrap_err().to_string(),
        "NOT NULL constraint failed: column_automations.position"
    );
    assert_eq!(automations.list_for_column(&column).unwrap(), before);
}

#[test]
fn what_an_automation_is_stored_as() {
    for case in load(CRATE, "column-name-key") {
        case.assert_returns(&column_name_key(&case.argument::<String>(0)));
    }
    for case in load(CRATE, "normalize-condition") {
        case.assert_returns(&normalize_condition(
            case.argument::<Option<String>>(0).as_deref(),
        ));
    }
    for case in load(CRATE, "normalize-final-line") {
        let line: Option<String> = case.argument(0);
        case.assert_returns(&normalize_final_line(line.as_deref(), case.argument(1)));
    }
    for case in load(CRATE, "is-whole-max-runs") {
        case.assert_returns(&is_whole_max_runs(case.argument(0)));
    }
    for case in load(CRATE, "normalize-max-runs") {
        case.assert_returns(&normalize_max_runs(case.argument(0)));
    }
    for case in load(CRATE, "parse-string-list") {
        case.assert_returns(&parse_string_list(
            case.argument::<Option<String>>(0).as_deref(),
        ));
    }
}

#[test]
fn swimlanes() {
    replay("newer/swimlanes", Project, |world, method, values| {
        let swimlanes = SwimlaneRepository::new(&world.connection, &world.stamps);
        match method {
            "listAll" => answer(swimlanes.list_all()),
            "listHome" => answer(swimlanes.list_home()),
            "listForBoard" => answer(swimlanes.list_for_board(&values.text(0))),
            "listForBoardOf" => answer(swimlanes.list_for_board_of(&values.text(0))),
            "openSlot" => answer(swimlanes.open_slot(&values.text(0), values.get(1))),
            "setBoard" => answer(swimlanes.set_board(&values.text(0), &values.text(1))),
            "getById" => answer(swimlanes.get_by_id(&values.text(0))),
            "create" => answer(swimlanes.create(values.get(0), values.get(0))),
            "update" => answer(swimlanes.update(values.get(0))),
            "reorder" => answer(swimlanes.reorder(&values.get::<Vec<_>>(0))),
            "delete" => answer(swimlanes.delete(&values.text(0))),
            "deleteRow" => answer(delete_swimlane_row_with_references(
                &world.connection,
                &values.text(0),
            )),
            "remapFirstMessageFilterPriorities" => {
                answer(swimlanes.remap_first_message_filter_priorities(values.new_levels(0)))
            }
            "setGhost" => answer(swimlanes.set_ghost(&values.text(0), values.get(1))),
            "deleteEmptyGhosts" => answer(swimlanes.delete_empty_ghosts()),
            other => panic!("{other}"),
        }
    });
}
