//! The tasks of a board.

use kangentic_database::DatabaseKind::Project;
use kangentic_database::global_in_memory;
use kangentic_db_repositories::{
    DevPortListeners, DevPortRepository, ExclusiveFields, NewWorktree, RequestedExclusiveFields,
    TaskOverrides, TaskRepository, WorkflowHomeLinks, apply_profile_exclusivity,
};
use kangentic_port_fixtures::load;
use kangentic_shared_types::{LocalArtifactSummary, Number, TaskWorkflowMembership};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::global::listeners;
use crate::harness::{Answer, CRATE, World, answer, replay};

#[derive(Deserialize)]
struct Route {
    route_start_swimlane_id: Option<String>,
    route_last_swimlane_id: Option<String>,
    skipped_swimlane_ids: Vec<String>,
}

#[derive(Deserialize)]
struct Outcome {
    state: kangentic_shared_types::AutoCommandState,
    command: String,
    error: Option<String>,
}

/// The folder right under `root`, for paths with forward slashes. `git-core` owns the real one.
fn folder_under_root(root: &str, path: &str) -> Option<String> {
    let folder = path.strip_prefix(root)?.strip_prefix('/')?;
    (!folder.is_empty() && !folder.contains('/')).then(|| folder.to_owned())
}

/// Deletes a task that holds a dev server port, in a global database of its own.
fn delete(world: &World, id: &str, without_remover: bool) -> Answer {
    let global = global_in_memory(&world.stamps).unwrap();
    let silent = DevPortListeners::default();
    DevPortRepository::new(&global, &world.stamps, &silent, &world.asked).claim(
        5173_i64.into(),
        "p-1",
        id,
    );
    let listeners = listeners(&world.asked);
    let ports = DevPortRepository::new(&global, &world.stamps, &listeners, &world.asked);
    let home_links = WorkflowHomeLinks::default();
    let asked = world.asked.clone();
    home_links.set_remover(move |task| {
        asked.push(json!(["home links", task.id]));
        if task.id == "fails" {
            return Err("The home is gone".into());
        }
        Ok(())
    });
    if without_remover {
        home_links.clear_remover();
    }
    answer(TaskRepository::new(&world.connection, &world.stamps).delete(id, ports, &home_links))
}

#[test]
#[expect(clippy::too_many_lines, reason = "one arm per method")]
fn tasks() {
    replay("tasks", Project, |world, method, values| {
        let tasks = TaskRepository::new(&world.connection, &world.stamps);
        let id = || values.text(0);
        let text = |index| values.text(index);
        let optional = |index| values.optional_text(index);
        let ids = |index| values.get::<Vec<String>>(index);
        match method {
            "list" => answer(tasks.list(optional(0).as_deref())),
            "getById" => answer(tasks.get_by_id(&id())),
            "getByDisplayId" => answer(tasks.get_by_display_id(values.get(0))),
            "getBySessionId" => answer(tasks.get_by_session_id(&id())),
            "getByBranchName" => answer(tasks.get_by_branch_name(&id())),
            "listByPRNumber" => answer(tasks.list_by_pr_number(values.get(0))),
            "listByBranchOrPushedBranch" => answer(tasks.list_by_branch_or_pushed_branch(&id())),
            "setWorktreeFolder" => answer(tasks.set_worktree_folder(&id(), &text(1))),
            "clearWorktreeFolder" => answer(tasks.clear_worktree_folder(&id())),
            "recordWorktree" => answer(tasks.record_worktree(
                &id(),
                NewWorktree {
                    path: &text(1),
                    branch_name: &text(2),
                    folder: &text(3),
                    resolved_base_branch: optional(4).as_deref(),
                    fork_point_sha: optional(5).as_deref(),
                },
            )),
            "setWorktreeSkipReason" => answer(tasks.set_worktree_skip_reason(&id(), values.get(1))),
            "getForkPointSha" => answer(tasks.get_fork_point_sha(&id())),
            "setForkPointSha" => answer(tasks.set_fork_point_sha(&id(), optional(1).as_deref())),
            "recoverLegacyWorktreeFolder" => {
                answer(tasks.recover_legacy_worktree_folder(&id(), &text(1), &folder_under_root))
            }
            "nextPositionInSwimlane" => answer(tasks.next_position_in_swimlane(&id())),
            "create" => answer(tasks.create(values.get(0))),
            "applyArtifactChanges" => answer(tasks.apply_artifact_changes(&id(), &values.get(1))),
            "setLocalArtifacts" => {
                let summaries: Vec<LocalArtifactSummary> = values.get(1);
                answer(tasks.set_local_artifacts(&id(), &summaries))
            }
            "getDesignAgentConversation" => answer(tasks.get_design_agent_conversation(&id())),
            "setDesignAgentConversation" => {
                answer(tasks.set_design_agent_conversation(&id(), optional(1).as_deref()))
            }
            "listDesignAgentConversations" => answer(tasks.list_design_agent_conversations()),
            "getDismissedArtifacts" => answer(tasks.get_dismissed_artifacts(&id())),
            "setWorkflowMembership" => {
                let membership: Option<TaskWorkflowMembership> = values.get(1);
                answer(tasks.set_workflow_membership(&id(), membership.as_ref()))
            }
            "setRoute" => {
                let route: Route = values.get(1);
                answer(tasks.set_route(
                    &id(),
                    route.route_start_swimlane_id.as_deref(),
                    route.route_last_swimlane_id.as_deref(),
                    &route.skipped_swimlane_ids,
                ))
            }
            "setWaits" => answer(tasks.set_waits(&id(), &ids(1))),
            "setCanvasPosition" => {
                answer(tasks.set_canvas_position(&id(), values.get(1), values.get(2)))
            }
            "setPlanApproval" => answer(tasks.set_plan_approval(&id(), values.get(1))),
            "workflowIdsOnBoard" => answer(tasks.workflow_ids_on_board()),
            "listByWorkflow" => answer(tasks.list_by_workflow(&id())),
            "listWorkflowMemberships" => answer(tasks.list_workflow_memberships()),
            "releaseAllWorkflowMembers" => answer(tasks.release_all_workflow_members()),
            "releaseMembersOfHome" => answer(tasks.release_members_of_home(&id())),
            "update" => answer(tasks.update(values.get(0))),
            "updateOverrides" => {
                let members: Map<String, Value> = values.get(1);
                let member = |name| members.get(name).map(Value::as_str);
                let overrides = TaskOverrides {
                    model_override: member("model_override"),
                    effort_override: member("effort_override"),
                };
                answer(tasks.update_overrides(&id(), overrides))
            }
            "setDetailViewState" => {
                answer(tasks.set_detail_view_state(&id(), optional(1).as_deref()))
            }
            "move" => answer(tasks.move_to(&values.get(0), &values.get(1))),
            "listCappedColumnTasks" => answer(tasks.list_capped_column_tasks()),
            "reorderWithinSwimlane" => answer(tasks.reorder_within_swimlane(&id(), &ids(1))),
            "archive" => answer(tasks.archive(&id())),
            "clearArchived" => answer(tasks.clear_archived(&id())),
            "recordAutoCommandOutcome" => {
                let Outcome {
                    state,
                    command,
                    error,
                } = values.get(1);
                answer(tasks.record_auto_command_outcome(&id(), state, &command, error.as_deref()))
            }
            "unarchive" => answer(tasks.unarchive(&id(), &text(1), values.get(2))),
            "listArchived" => answer(tasks.list_archived()),
            "countAll" => answer(tasks.count_all()),
            "countArchived" => answer(tasks.count_archived()),
            "listArchivedPreview" => answer(tasks.list_archived_preview(values.get(0))),
            "listArchivedPage" => {
                answer(tasks.list_archived_page(values.get::<Number>(0), values.get::<Number>(1)))
            }
            "archivePageSizes" => answer(
                tasks
                    .list_archived_page(values.get(0), Number::ZERO)
                    .and_then(|page| {
                        let preview = tasks.list_archived_preview(values.get(0))?;
                        Ok([page.tasks.len(), preview.tasks.len()])
                    }),
            ),
            "listAllInSwimlane" => answer(tasks.list_all_in_swimlane(&id())),
            "renameLabel" => answer(tasks.rename_label(&id(), &text(1))),
            "deleteLabel" => answer(tasks.delete_label(&id())),
            "remapPriorities" => answer(tasks.remap_priorities(values.new_levels(0))),
            "delete" => delete(world, &id(), optional(1).is_some()),
            other => panic!("{other}"),
        }
    });
}

#[test]
fn profile_exclusivity() {
    for case in load(CRATE, "profile-exclusivity") {
        let requested: Map<String, Value> = case.argument(1);
        let sets = |name| {
            requested
                .get(name)
                .is_some_and(|value: &Value| !value.is_null())
        };
        let own = [
            "agent_override",
            "model_override",
            "effort_override",
            "permission_mode",
        ];
        let run_mode = requested.get("run_mode").cloned().unwrap_or_default();
        let requested = RequestedExclusiveFields {
            sets_profile: sets("profile_id"),
            sets_own_setting: own.into_iter().any(sets),
            run_mode: serde_json::from_value(run_mode).unwrap(),
        };
        case.assert_returns(&apply_profile_exclusivity(
            case.argument::<ExclusiveFields>(0),
            requested,
        ));
    }
}
