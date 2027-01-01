//! The calls of the recordings, on the port.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_commands::app::{
    AgentSlots, Columns, Knowledge, MovedSettings, ProjectSettings, Prompts, RemoteProject,
    TaskKnowledgeRead, TaskMoveOptions, TaskReportOptions, TaskWorktreeRead,
};
use kangentic_agent_core::project_context::ProjectContext;
use kangentic_agent_launch::running_work::OwnerApproval;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{AutomationRunAgainResult, SwimlaneRole};
use serde_json::{Map, Value, json};

use super::bench::{Answer, Log, Values};
use super::rows::{column, task};

/// An object without its members that are not there.
fn present(members: Value) -> Value {
    let Value::Object(members) = members else {
        return members;
    };
    let there = members.into_iter().filter(|(_, member)| !member.is_null());
    Value::Object(there.collect::<Map<_, _>>())
}

const fn state_name(state: TaskAgentState) -> &'static str {
    match state {
        TaskAgentState::Running => "running",
        TaskAgentState::Starting => "starting",
        TaskAgentState::Queued => "queued",
        TaskAgentState::Suspended => "suspended",
        TaskAgentState::None => "none",
    }
}

fn settings_call(context: &ProjectContext, method: &str, values: &Values<'_>) -> Option<Value> {
    Some(match method {
        "getProjectPath" => json!(context.project_path()),
        "agentFolder" => json!(context.agent_paths().to_agent("/work/p1/src")),
        "hostAccess" => context.host_access().map_or(
            Value::Null,
            |access| json!({ "accessTo": access.host_id() }),
        ),
        "getBacklogDisplayConfig" => {
            let display = context.backlog_display();
            json!({ "priorities": display.priorities, "labelColors": display.label_colors })
        }
        "getDevServerPortRange" => {
            let range = context.dev_port_range().unwrap();
            present(json!({ "rangeStart": range.start, "rangeEnd": range.end }))
        }
        "getDefaultBaseBranch" => json!(context.default_base_branch().unwrap()),
        "getPrResolveOptions" => {
            let options = context.pr_resolve_options();
            assert!(options.lookup_caller.is_none());
            present(json!({ "bypassCountsAsReady": options.bypass_counts_as_ready }))
        }
        "getPrRepollInFlight" => json!(context.pr_repoll_in_flight()),
        "getSessionTurnStartedAt" => {
            json!(context.session_turn_started_at(&values.get::<String>(0)))
        }
        "readAgentSlots" => {
            let slots = AgentSlots::read(context);
            json!({ "running": slots.running, "queued": slots.queued, "cap": slots.cap })
        }
        _ => return None,
    })
}

fn board_call(context: &ProjectContext, method: &str, values: &Values<'_>) -> Option<Answer> {
    Some(match method {
        "getBoardProfiles" => Answer::Now(Ok(json!(context.board_profiles()))),
        "setBoardProfiles" => match context.set_board_profiles(values.get(0)) {
            Ok(()) => Answer::Nothing,
            Err(error) => Answer::Now(Err(error.into())),
        },
        "pruneDeletedColumn" => {
            let (id, name): (String, String) = (values.get(0), values.get(1));
            let column = DeletedColumn::new(&id, &name, []);
            Answer::Now(Ok(json!(context.prune_deleted_column(&column))))
        }
        "getBoardPromptFiles" => Answer::Now(Ok(json!(context.files().unwrap()))),
        "applyBoardPromptChange" => {
            let result = context.apply(values.get(0));
            Answer::Now(result.map(|result| json!(result)).map_err(Into::into))
        }
        "onSwimlaneUpdated" => {
            let previous = Some(values.raw(1)).filter(|previous| !previous.is_null());
            let previous = previous.as_ref().map(column);
            let not_saved = context.updated(&column(&values.raw(0)), previous.as_ref());
            Answer::Now(Ok(json!(not_saved)))
        }
        "onSwimlaneDeleted" => Answer::Now(Ok(json!(context.deleted(&column(&values.raw(0)))))),
        "onTasksReordered" => {
            context.tasks_reordered(&column(&values.raw(0)), &values.get::<Vec<String>>(1));
            Answer::Nothing
        }
        "onBacklogChanged" => {
            context.backlog_changed();
            Answer::Nothing
        }
        "onLabelColorsChanged" => {
            context.label_colors_changed(&values.get::<IndexMap<String, String>>(0));
            Answer::Nothing
        }
        _ => return None,
    })
}

fn task_call(
    context: &ProjectContext,
    log: &Log,
    method: &str,
    values: &Values<'_>,
) -> Option<Answer> {
    Some(match method {
        "onTaskUpdated" => {
            context.task_updated(&task(&values.raw(0)));
            Answer::Nothing
        }
        "onTaskCreated" => {
            let (column_name, column_id): (String, String) = (values.get(1), values.get(2));
            context.task_created(&task(&values.raw(0)), &column_name, &column_id);
            log.add(json!(["returns"]));
            Answer::Nothing
        }
        "onTaskDeleted" => {
            context.task_deleted(&task(&values.raw(0)), &values.get::<Vec<String>>(1));
            log.add(json!(["returns"]));
            Answer::Nothing
        }
        "onTaskPrLinkChanged" => {
            context.task_pr_link_changed(&task(&values.raw(0)));
            Answer::Nothing
        }
        "onTaskSettingsChanged" => {
            let moved = values.raw(1);
            let moved = MovedSettings {
                model: moved["model"].as_bool().unwrap(),
                effort: moved["effort"].as_bool().unwrap(),
            };
            context.task_settings_changed(&task(&values.raw(0)), moved);
            log.add(json!(["returns"]));
            Answer::Nothing
        }
        "readTaskAgentState" => {
            let state = context
                .task_agent_state(&task(&values.raw(0)), values.get::<Option<SwimlaneRole>>(1));
            Answer::Now(
                state
                    .map(|state| json!(state_name(state)))
                    .map_err(Into::into),
            )
        }
        "notifyTaskAgentOfEdit" => {
            let state = context.note_task_edit(&task(&values.raw(0)), &values.get::<String>(1));
            Answer::Now(
                state
                    .map(|state| json!(state_name(state)))
                    .map_err(Into::into),
            )
        }
        "onTaskMove" => {
            let options = values.raw(1);
            let text = |name: &str| options[name].as_str().map(str::to_owned);
            let moving = context.move_task(
                values.get(0),
                TaskMoveOptions {
                    message: text("message"),
                    mover_is_task_agent: options["moverIsTaskAgent"] == json!(true),
                    mover_session_id: text("moverSessionId"),
                    caller_session_id: text("callerSessionId"),
                },
            );
            Answer::later(async { Ok(moving.await.map(|()| Value::Null)?) })
        }
        _ => return None,
    })
}

fn read_call(context: &Rc<ProjectContext>, method: &str, values: &Values<'_>) -> Option<Answer> {
    let context = context.clone();
    Some(match method {
        "readTaskKnowledge" => {
            let tasks: Vec<String> = values.get(0);
            Answer::later(async move {
                Ok(match context.of_tasks(&tasks).await {
                    TaskKnowledgeRead::IndexOff => json!({ "indexOn": false }),
                    TaskKnowledgeRead::IndexOn {
                        summaries_on,
                        by_task,
                    } => {
                        json!({ "indexOn": true, "summariesOn": summaries_on, "byTask": by_task })
                    }
                })
            })
        }
        "resolveOwnerApproval" => {
            let (session, tasks): (String, Vec<_>) = (values.get(0), values.get(1));
            Answer::later(async move {
                Ok(match context.owner_approval(&session, &tasks).await {
                    OwnerApproval::Approved => json!({ "kind": "approved" }),
                    OwnerApproval::Refused => json!({ "kind": "refused" }),
                    OwnerApproval::Unapproved { reply } => {
                        json!({ "kind": "unapproved", "reply": reply })
                    }
                })
            })
        }
        "readTaskChanges" => {
            let task: String = values.get(0);
            Answer::later(async move { Ok(json!(context.task_changes(&task).await?)) })
        }
        _ => return None,
    })
}

/// What the stand-ins made up of an answer is left out again.
fn service_call(context: &Rc<ProjectContext>, method: &str, values: &Values<'_>) -> Option<Answer> {
    let context = context.clone();
    Some(match method {
        "readRunGroups" => {
            assert_eq!(context.task_run_groups()("t1"), RunGroup::Holding);
            Answer::Now(Ok(json!("groups")))
        }
        "readTaskReport" => {
            let (task, options): (String, _) = (values.get(0), values.raw(1));
            let commit_limit = options["commitLimit"].as_u64().unwrap();
            let options = TaskReportOptions {
                commit_limit: Some(usize::try_from(commit_limit).unwrap()),
                ..TaskReportOptions::default()
            };
            Answer::later(async move {
                Ok(json!(context.task_report(&task, options).await?.started_at))
            })
        }
        "onRunAutomation" => {
            let (automation, task): (String, String) = (values.get(0), values.get(1));
            Answer::later(async move {
                let ran = context.run_automation(&automation, &task).await?;
                Ok(json!({ "ok": matches!(ran, AutomationRunAgainResult::Ok { .. }) }))
            })
        }
        "readTaskRunningWork" => {
            // The commands always name the project, and the original leaves out the context's own.
            let owner = values
                .get::<Option<String>>(1)
                .unwrap_or_else(|| "p1".to_owned());
            let task = task(&values.raw(0));
            Answer::later(async move {
                let work = context.task_running_work(&task, &owner).await?;
                let base = match work.worktree {
                    Some(TaskWorktreeRead::Read { base_branch, .. }) => Some(base_branch),
                    None => None,
                    Some(_) => panic!("the stand-in can read it"),
                };
                Ok(json!({ "live": work.live_agent, "base": base }))
            })
        }
        _ => return None,
    })
}

pub fn context_call(
    context: &Rc<ProjectContext>,
    log: &Log,
    method: &str,
    values: &Values<'_>,
) -> Answer {
    settings_call(context, method, values)
        .map(|value| Answer::Now(Ok(value)))
        .or_else(|| board_call(context, method, values))
        .or_else(|| task_call(context, log, method, values))
        .or_else(|| read_call(context, method, values))
        .or_else(|| service_call(context, method, values))
        .unwrap_or_else(|| panic!("no call {method}"))
}
