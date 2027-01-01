//! The methods of the original's session manager, by name, on the port's.

use std::rc::Rc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_i18n::Locale;
use kangentic_pty_host::protocol::WriteOrigin;
use kangentic_pty_host::request_errors::HostRequestError;
use kangentic_shared_types::{
    Number, PtyResizeOrigin, ShellPaneOwner, StartBlockedReason, SuspendedBy,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::looks;
use crate::manager::{CommandSettings, EndCommandTerminal, SessionManager, TaskOfReap, TaskStop};
use crate::registry::SuspendedPlaceholderInput;
use crate::testing::outside::Step;
use crate::typing::TypingSessions;

/// What a call gave.
pub enum Reply {
    /// `undefined`, which the recorder does not note.
    Nothing,
    Now(Value),
    /// A promise. A failure has a name and a message.
    Later(LocalBoxFuture<'static, Result<Value, (String, String)>>),
}

fn now(value: impl Serialize) -> Reply {
    Reply::Now(serde_json::to_value(value).unwrap())
}

/// `undefined` when there is none.
fn some(value: Option<impl Serialize>) -> Reply {
    value.map_or(Reply::Nothing, now)
}

pub fn later<T: Serialize>(future: impl Future<Output = T> + 'static) -> Reply {
    Reply::Later(
        future
            .map(|value| Ok(serde_json::to_value(value).unwrap()))
            .boxed_local(),
    )
}

pub fn failure(error: &Caught) -> (String, String) {
    let error = error.error();
    (
        error.name.clone().unwrap_or_default(),
        error.message.clone(),
    )
}

fn asked<T: Serialize>(
    future: impl Future<Output = Result<T, HostRequestError>> + 'static,
) -> Reply {
    Reply::Later(
        future
            .map(|answer| match answer {
                Ok(value) => Ok(serde_json::to_value(value).unwrap()),
                Err(error) => Err((error.name().to_owned(), error.to_string())),
            })
            .boxed_local(),
    )
}

fn milliseconds(count: u64) -> Duration {
    Duration::from_millis(count)
}

/// `{ id, worktreePath }`
pub fn tasks_of(tasks: Vec<Value>) -> Vec<TaskOfReap> {
    let read = |task: Value| TaskOfReap {
        id: task["id"].as_str().unwrap().to_owned(),
        worktree_path: task["worktreePath"].as_str().map(str::to_owned),
    };
    tasks.into_iter().map(read).collect()
}

/// Calls the method that the step names at `at`, with the values after it.
#[expect(clippy::too_many_lines, reason = "one line for each method")]
#[expect(
    clippy::unit_arg,
    reason = "a method that gives nothing still has its line"
)]
pub fn call(
    manager: &Rc<SessionManager>,
    step: &Step,
    at: usize,
    signal: Option<CancellationToken>,
) -> Reply {
    fn get<T: DeserializeOwned>(step: &Step, index: usize) -> T {
        step.get(index)
    }
    let text = |index: usize| step.text(at + index);
    let flag = |index: usize, name: &str| get::<Value>(step, at + index)[name] == json!(true);
    let ids = |index: usize| get::<Vec<String>>(step, at + index);
    let number = |index: usize| get::<u64>(step, at + index);
    let (sessions, telemetry) = (manager.sessions(), manager.telemetry());
    match step.text(at) {
        "getSession" => some(sessions.session(text(1))),
        "listSessions" => now(manager.list_sessions()),
        "getActivityCache" => now(manager.activity_cache()),
        "getUsageCacheForProject" => now(manager.of_project(manager.usage_cache(), text(1))),
        "getActivityCacheForProject" => now(manager.of_project(manager.activity_cache(), text(1))),
        "getActivityReasonsCacheForProject" => {
            now(manager.of_project(manager.activity_reasons_cache(), text(1)))
        }
        "getEventsCacheForProject" => now(manager.of_project(manager.events_cache(), text(1))),
        "getAgentReportedTranscriptPath" => now(manager.agent_reported_transcript_path(text(1))),
        "getActivityReason" => now(manager.activity_reason(text(1))),
        "currentWorkSerial" => some(telemetry.work_serial(text(1))),
        "isLatestTurn" => now(manager.is_latest_turn(text(1), get(step, at + 2))),
        "getActivityStatsSnapshot" => now(telemetry.activity_stats_snapshot(text(1))),
        "listShellPanes" => {
            let owner: ShellPaneOwner = get(step, at + 1);
            let project_id: Option<String> = get(step, at + 2);
            let panes = manager.shell_panes(&owner, project_id.as_deref());
            now(panes
                .iter()
                .map(|pane| pane.to_session())
                .collect::<Vec<_>>())
        }
        "findLiveShellPane" => {
            let owner: ShellPaneOwner = get(step, at + 2);
            some(manager.live_shell_pane(text(1), &owner))
        }
        "getCommandTerminalName" => some(manager.command_terminal_name(text(1), text(2))),
        "findLiveCommandTerminalSession" => some(manager.live_command_terminal(text(1), text(2))),
        "getShell" => later(manager.shell()),

        "awaitAgentReady" => later(manager.await_agent_ready(text(1), milliseconds(number(2)))),
        "awaitAltScreen" => {
            later(manager.await_alt_screen(text(1), milliseconds(number(2)), signal))
        }
        "awaitInputReady" => {
            later(manager.await_input_ready(text(1), milliseconds(number(2)), signal))
        }
        "awaitAgentLaunched" => {
            later(manager.await_agent_launched(text(1), milliseconds(number(2)), signal))
        }
        "awaitStartupDrawn" => later(manager.await_startup_drawn(text(1), &signal.unwrap())),
        "adoptSession" => now(manager.adopt_session(text(1))),

        "mayRetryLaunch" => later(manager.may_retry_launch(text(1))),
        "parkFailedLaunch" => now(manager.park_failed_launch(text(1))),
        "launchOutputClass" => later(manager.launch_output_class(text(1))),
        "abandonedLaunchTags" => now(manager.abandoned_launch_tags(text(2))),
        "hasAgentLeft" => later(manager.has_agent_left(text(1))),
        "isLaunchLinePending" => now(manager.is_launch_line_pending(text(1))),
        "awaitLateLaunchLine" => later(manager.await_late_launch_line(text(1))),
        "noteAgentExitedAtStart" => nothing(manager.note_agent_exited_at_start(text(1))),
        "noteDesignAgentExitedAtStart" => {
            nothing(manager.note_design_agent_exited_at_start(text(1), get(step, at + 2)))
        }
        "noteDesignAgentStalledAtStart" => {
            nothing(manager.note_design_agent_stalled_at_start(text(1), get(step, at + 2)))
        }
        "retireAgentlessSession" => nothing(manager.retire_agentless_session(text(1))),

        "resetTerminal" => nothing(manager.reset_terminal(text(1))),
        "setMaxConcurrent" => nothing(manager.set_max_concurrent(get(step, at + 1))),
        "setIdleTimeout" => nothing(manager.set_idle_timeout(get(step, at + 1))),
        "setShell" => nothing(manager.set_shell(get(step, at + 1))),
        "hydrateDiscoveredContextWindows" => {
            let windows: Vec<Value> = get(step, at + 1);
            let windows = windows.iter().map(|window| {
                let size = window["contextWindowSize"].as_f64().unwrap();
                (window["modelId"].as_str().unwrap(), Number::new(size))
            });
            nothing(manager.hydrate_discovered_context_windows(windows))
        }
        "setFocusedSessions" => nothing(manager.set_focused_sessions(&ids(1), number(2))),
        "setMountedSessions" => nothing(manager.set_mounted_sessions(&ids(1), number(2))),
        "clearFocusedSessionsFor" => nothing(manager.clear_focused_sessions_for(number(1))),
        "parkRestingGridForMobileSubscriber" => {
            nothing(manager.park_resting_grid_for_phone(text(1)))
        }
        "reconsiderRestingGridAfterMobileRelease" => {
            nothing(manager.reconsider_grid_after_phone(text(1)))
        }
        "detachRendererPort" => nothing(manager.detach_renderer(number(1))),
        "resize" => {
            let origin: Option<_> = get(step, at + 4);
            // JSON has no word for a number that is none.
            let side = |index| get::<Option<f64>>(step, index).unwrap_or(f64::NAN);
            let (cols, rows) = (side(at + 2), side(at + 3));
            now(manager.resize(
                text(1),
                cols,
                rows,
                origin.unwrap_or(PtyResizeOrigin::Desktop),
            ))
        }

        "transcriptReadLanded" => nothing(manager.transcript_read_landed(text(1))),
        "transcriptReadDropped" => nothing(manager.transcript_read_dropped(text(1))),
        "reannounceOpenTurn" => nothing(manager.reannounce_open_turn(text(1))),
        "currentTurnAnchor" => Reply::Now(looks::anchor(manager.current_turn_anchor(text(1)))),
        "signalUserInterrupt" => nothing(telemetry.notify_user_interrupt(text(1))),
        "setTaskStopped" => {
            let stop: Option<String> = get(step, at + 2);
            let stop = stop.map(|stop| match stop.as_str() {
                "turn" => TaskStop::Turn,
                _ => TaskStop::Visit,
            });
            nothing(manager.set_task_stopped(text(1), stop))
        }
        "markIdleAuthoritative" => nothing(telemetry.mark_idle_authoritative(text(1))),
        "setSessionUsage" => nothing(telemetry.set_session_usage(text(1), get(step, at + 2))),
        "markBackgroundShellsAsServices" => {
            now(manager.mark_background_shells_as_services(text(1), &ids(2)))
        }
        "getBackgroundShellOutputBytes" => {
            later(manager.background_shell_output_bytes(text(1), text(2)))
        }
        "refreshToolBreakdownAcrossRuns" => now(manager.refresh_tool_breakdown(text(1))),

        "dispose" => nothing(manager.dispose()),
        "drainQueue" => nothing(manager.drain_queue()),
        "rebuildQueuedCommand" => {
            let settings: Value = get(step, at + 2);
            let settings = CommandSettings {
                model: settings["model"].as_str().map(str::to_owned),
                effort: settings["effort"].as_str().map(str::to_owned),
            };
            now(manager.rebuild_queued_command(text(1), &settings))
        }

        "write" => {
            let origin: Option<String> = get(step, at + 3);
            let origin = match origin.as_deref() {
                Some("user") => WriteOrigin::User,
                _ => WriteOrigin::System,
            };
            nothing(manager.write(text(1), text(2), origin))
        }
        "writeRaw" => nothing(manager.write_raw(text(1), text(2))),
        // Through the trait, as the paste engine tells it. A name alone takes the manager's own method.
        "noteSentText" => nothing(TypingSessions::note_sent_text(&**manager, text(1), text(2))),
        "drain" => later(manager.drain(text(1))),
        "markUserInput" if flag(2, "messageSent") => nothing(manager.mark_user_message(text(1))),
        "markUserInput" => nothing(manager.mark_user_input(text(1))),
        "markSystemSubmit" => nothing(manager.mark_system_submit(text(1))),
        "setStartStalled" => nothing(manager.set_start_stalled(text(1), get(step, at + 2))),
        "readPendingDraft" => later(manager.read_pending_draft(text(1))),
        "automatedKeysScreenBlocker" => later(manager.automated_keys_screen_blocker(text(1))),
        "repointAccount" => now(manager.repoint_account(text(1), text(2))),
        "markStartBlocked" => {
            let reason: StartBlockedReason = get(step, at + 2);
            nothing(manager.mark_start_blocked(text(1), reason))
        }
        "retireRefusedStart" => nothing(manager.retire_refused_start(text(1))),

        "remove" => nothing(manager.remove(text(1))),
        "removeByTaskId" => later(manager.remove_by_task_id(text(1), flag(2, "keepShellPanes"))),
        "kill" if flag(2, "immediate") => nothing(manager.kill_now(text(1))),
        "kill" => nothing(manager.kill(text(1))),
        "killByTaskId" => nothing(manager.kill_by_task_id(text(1))),
        "killAll" => {
            let options: Value = get(step, at + 1);
            now(manager.kill_all(options["allowGrace"] == json!(true)))
        }
        "awaitExit" => later(manager.await_exit(text(1))),
        "suspend" => {
            let options: Value = get(step, at + 2);
            let by: Option<SuspendedBy> =
                serde_json::from_value(options["suspendedBy"].clone()).unwrap();
            later(manager.suspend(text(1), by))
        }
        "endShellPane" => later(manager.end_shell_pane(text(1))),
        "announceSessionEnded" => nothing(manager.announce_session_ended(text(1))),
        "endCommandTerminal" => {
            let options = EndCommandTerminal {
                immediate: flag(2, "immediate"),
                respawn: flag(2, "respawn"),
            };
            now(manager.end_command_terminal(text(1), options))
        }
        "registerSuspendedPlaceholder" => {
            let input: Value = get(step, at + 1);
            let field = |name: &str| input[name].as_str().unwrap_or_default().to_owned();
            now(
                manager.register_suspended_placeholder(SuspendedPlaceholderInput {
                    task_id: field("taskId"),
                    project_id: field("projectId"),
                    cwd: field("cwd"),
                    start_blocked_reason: serde_json::from_value(
                        input["startBlockedReason"].clone(),
                    )
                    .unwrap(),
                    suspended_by: serde_json::from_value(input["suspendedBy"].clone()).unwrap(),
                }),
            )
        }

        "listProcesses" => later(manager.list_processes()),
        "stopProcessByCreationTime" => {
            later(manager.stop_process_by_creation_time(get(step, at + 1), get(step, at + 2)))
        }
        "probeTaskProcesses" => {
            let project_path: Option<String> = get(step, at + 1);
            let tasks = tasks_of(get(step, at + 2));
            let connections = flag(3, "connections");
            let probed = manager.probe_task_processes(project_path.as_deref(), tasks, connections);
            later(probed.map(|entries| {
                entries.map(|entries| {
                    entries
                        .into_iter()
                        .map(|entry| json!(entry))
                        .collect::<Vec<_>>()
                })
            }))
        }
        "checkReportedProcesses" => later(manager.check_reported_processes(get(step, at + 1))),
        "closeProjectInPtyHost" => later(manager.close_project_in_host(text(1))),
        "remoteTranscriptSettled" => match manager.remote_transcript_settled(text(1)) {
            Some(settled) => later(settled),
            None => now(Value::Null),
        },
        "liveRemotePtys" => now(manager.host().live_remote_ptys(text(1))),
        "letGoRemoteTerminals" => now(manager.let_go_remote_terminals(text(1))),
        "killLetGoRemoteTerminal" => nothing(manager.kill_let_go_remote_terminal(text(1), text(2))),
        "settleGoneRemoteTerminal" => {
            nothing(manager.settle_gone_remote_terminal(text(1), text(2), get(step, at + 3)))
        }
        "remoteHostRequest" => asked(manager.remote_host_request(get(step, at + 1))),

        "getScrollback" => asked(manager.scrollback(text(1))),
        "getScrollbackForRenderer" => {
            asked(manager.scrollback_for_renderer(text(1), number(2), number(3)))
        }
        "getSerializedFrame" => asked(manager.serialized_frame(text(1))),
        "getSeedFrame" => asked(manager.seed_frame(text(1), get(step, at + 2))),
        "getRawScrollback" => {
            let options: Value = get(step, at + 2);
            asked(manager.raw_scrollback(text(1), options["tailChars"].as_f64().map(Number::new)))
        }
        "getOutputPeek" => asked(manager.output_peek(text(1))),
        "openHistoryView" => asked(manager.open_history_view(text(1))),
        "closeHistoryView" => nothing(manager.close_history_view(text(1))),
        "getPipelineStats" => asked(manager.pipeline_stats()),
        "getTerminalDimensions" => asked(manager.terminal_dimensions()),

        "setCommandTerminalLabel" => now(manager.set_command_terminal_label(text(1), text(2))),
        "renameCommandTerminal" => {
            let name: Option<String> = get(step, at + 2);
            now(manager.rename_command_terminal(text(1), name.as_deref(), Locale::En))
        }
        "setCommandTerminalBranch" => {
            nothing(manager.set_command_terminal_branch(text(1), text(2)))
        }
        other => panic!("{other} is not mapped"),
    }
}

/// A method that returns nothing.
fn nothing((): ()) -> Reply {
    Reply::Nothing
}
