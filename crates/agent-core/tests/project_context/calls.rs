//! The calls of the recordings, on the port.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_agent_core::project_context::{MoveOptions, MovedSettings, ProjectContext, TaskKnowledgeRead};
use kangentic_agent_launch::running_work::OwnerApproval;
use kangentic_artifact_store::notes_relay::{RelayOutcome, RelayedNotes};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_diagnostics::artifacts::design_guide_source::DesignGuideSource;
use kangentic_shared_types::SwimlaneRole;
use serde_json::{Map, Value, json};

use super::bench::{Answer, Log, Values};
use super::rows::{column, task};
use super::world::rule;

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
        "hostAccess" => context
            .host_access()
            .map_or(Value::Null, |access| json!({ "accessTo": access.host_id() })),
        "getBacklogDisplayConfig" => json!(context.backlog_display()),
        "getDevServerPortRange" => {
            let range = context.dev_port_range();
            present(json!({ "rangeStart": range.start, "rangeEnd": range.end }))
        }
        "getDefaultBaseBranch" => json!(context.default_base_branch()),
        "getPrResolveOptions" => {
            let options = context.pr_resolve_options();
            assert!(options.lookup_caller.is_none());
            present(json!({ "bypassCountsAsReady": options.bypass_counts_as_ready }))
        }
        "getPrRepollInFlight" => json!(context.pr_repoll_in_flight()),
        "getSessionTurnStartedAt" => json!(context.session_turn_started_at(&values.get::<String>(0))),
        "readAgentSlots" => {
            let slots = context.agent_slots();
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
            Err(error) => Answer::Now(Err(error)),
        },
        "getBoardPromptFiles" => Answer::Now(Ok(json!(context.board_prompts()))),
        "applyBoardPromptChange" => {
            let result = context.change_board_prompts(&values.get(0));
            Answer::Now(result.map(|result| json!(result)))
        }
        "onSwimlaneUpdated" => {
            let previous = Some(values.raw(1)).filter(|previous| !previous.is_null());
            let previous = previous.as_ref().map(column);
            let not_saved = context.column_updated(&column(&values.raw(0)), previous.as_ref());
            Answer::Now(Ok(json!(not_saved)))
        }
        "onSwimlaneDeleted" => Answer::Now(Ok(json!(context.column_deleted(&column(&values.raw(0)))))),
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

fn task_call(context: &ProjectContext, log: &Log, method: &str, values: &Values<'_>) -> Option<Answer> {
    Some(match method {
        "onTaskUpdated" => {
            context.task_updated(&task(&values.raw(0)));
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
            let state =
                context.task_agent_state(&task(&values.raw(0)), values.get::<Option<SwimlaneRole>>(1));
            Answer::Now(state.map(|state| json!(state_name(state))))
        }
        "notifyTaskAgentOfEdit" => {
            let state = context.note_task_edit(&task(&values.raw(0)), &values.get::<String>(1));
            Answer::Now(state.map(|state| json!(state_name(state))))
        }
        "onTaskMove" => {
            let options = values.raw(1);
            let text = |name: &str| options[name].as_str().map(str::to_owned);
            let moving = context.move_task(
                values.get(0),
                MoveOptions {
                    message: text("message"),
                    mover_is_task_agent: options["moverIsTaskAgent"] == json!(true),
                    mover_session_id: text("moverSessionId"),
                    caller_session_id: text("callerSessionId"),
                },
            );
            Answer::later(async { moving.await.map(|()| Value::Null) })
        }
        _ => return None,
    })
}

fn design_call(context: &Rc<ProjectContext>, method: &str, values: &Values<'_>) -> Option<Answer> {
    let context = context.clone();
    Some(match method {
        "relayArtifactNotes" => {
            let (task, relay) = (task(&values.raw(0)), values.raw(1));
            let notes = RelayedNotes {
                artifact_id: relay["artifactId"].as_str().unwrap().to_owned(),
                version: serde_json::from_value(relay["version"].clone()).unwrap(),
                notes: relay["notes"].as_str().unwrap().to_owned(),
            };
            Answer::later(async move {
                let outcome = context.relay_artifact_notes(&task, notes).await?;
                Ok(json!(match outcome {
                    RelayOutcome::Sent => "sent",
                    RelayOutcome::Starting => "starting",
                }))
            })
        }
        "guideChanges" => Answer::Now(Ok(json!(context.design_guide_changes()))),
        "saveGuide" => {
            let adds = Box::new(|mut current: Vec<_>| {
                current.push(rule("added"));
                current
            });
            Answer::Now(Ok(json!(
                context.save_design_guide(&values.get::<String>(0), adds)
            )))
        }
        "guideSource" => {
            let session: String = values.get(0);
            Answer::later(async move {
                Ok(json!(match context.design_guide_source(&session).await {
                    DesignGuideSource::NotTerminal => "not-terminal",
                    DesignGuideSource::Owner => "owner",
                    DesignGuideSource::NotOwner => "not-owner",
                    DesignGuideSource::Unreadable => "unreadable",
                }))
            })
        }
        "resolveOwnerApproval" => {
            let (session, tasks): (String, Vec<_>) = (values.get(0), values.get(1));
            Answer::later(async move {
                Ok(match context.owner_approval(&session, &tasks).await {
                    OwnerApproval::Approved => json!({ "kind": "approved" }),
                    OwnerApproval::Refused => json!({ "kind": "refused" }),
                    OwnerApproval::Unapproved { reply } => json!({ "kind": "unapproved", "reply": reply }),
                })
            })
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
                Ok(match context.task_knowledge(&tasks).await {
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
        "listSessionSummaries" => Answer::later(async move { Ok(json!(context.session_summaries().await?)) }),
        "readTaskChanges" => {
            let task: String = values.get(0);
            Answer::later(async move { Ok(json!(context.task_changes(&task).await?)) })
        }
        _ => return None,
    })
}

pub fn call(context: &Rc<ProjectContext>, log: &Log, method: &str, values: &Values<'_>) -> Answer {
    settings_call(context, method, values)
        .map(|value| Answer::Now(Ok(value)))
        .or_else(|| board_call(context, method, values))
        .or_else(|| task_call(context, log, method, values))
        .or_else(|| design_call(context, method, values))
        .or_else(|| read_call(context, method, values))
        .unwrap_or_else(|| panic!("no call {method}"))
}
