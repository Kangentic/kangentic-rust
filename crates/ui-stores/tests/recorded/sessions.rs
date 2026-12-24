//! The sessions.

use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use kangentic_shared_types::{
    ACTIVITY_TAB, ActivityReason, ActivityState, AssistantMessageTrailEntry, BrowserCrashKind,
    BrowserOffscreenSurface, GitWorktreeHeadResult, QueueSnapshot, Session, SessionEvent,
    SessionInjectSettingsInput, SessionInjectSettingsResult, SessionUsage, ShellPaneOwner,
    SpawnTransientSessionInput, SpawnTransientSessionResult, TaskDetailViewState,
};
use kangentic_ui_stores::Shared;
use kangentic_ui_stores::open::{ArtifactNotesDraft, RateLimitSnapshot};
use kangentic_ui_stores::session_lifecycle_hooks::SessionLifecycleHooks;
use kangentic_ui_stores::sessions::{
    DetailOptions, SessionReplica, SessionReplicaWindow, SessionState, Sessions,
};
use kangentic_ui_stores::window::{Answer, Window};
use kangentic_ui_stores_board::sessions::{SessionWindow, TransientSessionEntry};
use serde_json::{Value, json};

use crate::fake_window::FakeWindow;
use crate::play::{Arguments, Gave, later, nothing, now, or_error, read, rows_since};
use crate::recorded;
use crate::stage::Stage;

recorded! {
    sessions "sessions",
    sessions_sync "sessions-sync",
    sessions_any_order "sessions-any-order",
}

/// The case of `tests/unit/session-lifecycle-hooks.test.ts`: a project that goes away takes its Command
/// Terminals with it.
#[test]
fn the_hooks_end_a_projects_command_terminals() {
    let window = Rc::new(FakeWindow::new(json!({ "sessions.killTransient": null })));
    let stage = Stage::new(&window, &json!({}));
    let sessions = Sessions::new(stage.sessions.store().clone(), window.clone());
    let hooks = SessionLifecycleHooks::default();
    stage.sessions.register_lifecycle_hooks(&sessions, &hooks);
    let entry = |project: &str, slot: &str, session: &str| TransientSessionEntry {
        project_id: project.to_owned(),
        slot: slot.to_owned(),
        session_id: session.to_owned(),
        branch: None,
    };
    let entries = [entry("alpha", "slot-1", "c1"), entry("beta", "slot-1", "c2")];
    stage.sessions.set(|state| {
        let keyed = |entry: TransientSessionEntry| {
            let key = kangentic_ui_stores_board::sessions::transient_key(&entry.project_id, &entry.slot);
            (key, Shared::new(entry))
        };
        state.transient_sessions = Shared::new(entries.into_iter().map(keyed).collect());
    });

    let reports: Rc<dyn Window> = window.clone();
    hooks.kill_transient_session_for_project(&reports, "alpha");
    window.run();

    assert_eq!(
        window.log.take(),
        [json!(["call", "sessions.killTransient", "c1"])]
    );
    let state = stage.sessions.get();
    let left: Vec<_> = state
        .transient_sessions
        .values()
        .map(|entry| entry.session_id.as_str())
        .collect();
    assert_eq!(left, ["c2"]);
}

/// The focus cases of `tests/unit/select-active-session.test.ts`: the tab of the activity log is no terminal.
#[test]
fn a_chosen_tab_claims_the_focus_for_its_terminal() {
    let window = Rc::new(FakeWindow::new(Value::Null));
    let stage = Stage::new(&window, &json!({}));
    for session_id in [Some("s1"), Some(ACTIVITY_TAB), None] {
        stage.sessions.select_active_session(session_id);
    }
    assert_eq!(window.focus_claims.take(), [Some("s1".to_owned()), None, None]);
}

pub fn act(stage: &Stage, name: &str, given: &Arguments) -> Option<Gave> {
    let sessions = &stage.sessions;
    Some(match name.strip_prefix("sessions.")? {
        "syncSessions" => later(sessions.sync_sessions()),
        "cancelSync" => nothing(sessions.cancel_sync()),
        "reasonStart" => now(stage.reasons.peek_reason_start(given.text(0), Some(&given.at(1)))),
        "getRunningCount" => now(sessions.running_count()),
        "getQueuedCount" => now(sessions.queued_count()),
        "syncQueueSnapshot" => or_error(sessions.sync_queue_snapshot()),
        "setQueueSnapshot" => {
            nothing(sessions.set(|state| state.queue_snapshot = Shared::new(given.at::<QueueSnapshot>(0))))
        }
        _ => {
            return act_on_task(sessions, name, given)
                .or_else(|| act_on_push(sessions, name, given))
                .or_else(|| act_on_screen(sessions, name, given));
        }
    })
}

/// What a person does to a task's session.
fn act_on_task(sessions: &SessionReplica, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "sessions.spawnSession" => or_error(sessions.spawn_session(given.at(0))),
        "sessions.killSession" => or_error(sessions.kill_session(given.text(0))),
        "sessions.resetSession" => or_error(sessions.reset_session(given.text(0), given.maybe_text(1))),
        "sessions.suspendSession" => or_error(sessions.suspend_session(given.text(0), given.maybe_text(1))),
        "sessions.resumeSession" => {
            or_error(sessions.resume_session(given.text(0), given.maybe_text(1), given.maybe_text(2)))
        }
        "sessions.resumeOnOpen" => nothing(sessions.resume_on_open(given.text(0), given.maybe_text(1))),
        "sessions.reconcileSession" => {
            or_error(sessions.reconcile_session(given.text(0), given.maybe_text(1)))
        }
        _ => return None,
    })
}

/// The session with some of its fields changed, as `Partial<Session>` has them.
fn patch(session: &mut Session, updates: &Value) {
    let mut whole = json!(session);
    let members = whole.as_object_mut().unwrap();
    members.extend(updates.as_object().unwrap().clone());
    *session = read(whole);
}

/// What the main process tells.
fn act_on_push(sessions: &SessionReplica, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "sessions.upsertSession" => nothing(sessions.upsert_session(&Shared::new(given.at(0)))),
        "sessions.updateSessionStatus" => {
            nothing(sessions.update_session(given.text(0), |session| patch(session, &given.at(1))))
        }
        "sessions.removeSession" => nothing(sessions.remove_session(given.text(0))),
        "sessions.updateUsage" => nothing(sessions.update_usage(given.text(0), given.at(1))),
        "sessions.batchUsage" => {
            let entries: Vec<(String, SessionUsage)> = given.at(0);
            nothing(sessions.batch_update_usage(entries.into_iter().collect()))
        }
        "sessions.markFirstOutput" => nothing(sessions.mark_first_output(given.text(0))),
        "sessions.updateActivity" => {
            nothing(sessions.update_activity(given.text(0), given.at(1), given.at(2)))
        }
        "sessions.updateMessageTrail" => nothing(sessions.update_message_trail(given.text(0), given.at(1))),
        "sessions.addEvent" => nothing(sessions.add_event(given.text(0), given.at(1))),
        "sessions.batchAddEvents" => {
            let pair = |entry: Value| (read(entry["sessionId"].clone()), read(entry["event"].clone()));
            nothing(sessions.batch_add_events(given.at::<Vec<Value>>(0).into_iter().map(pair)))
        }
        "sessions.clearEvents" => nothing(sessions.clear_events(given.text(0))),
        "sessions.setPendingCommandLabel" => {
            nothing(sessions.set_pending_command_label(given.text(0), given.text(1)))
        }
        "sessions.clearPendingCommandLabel" => nothing(sessions.clear_pending_command_label(given.text(0))),
        "sessions.setSpawnProgress" => {
            nothing(sessions.set_spawn_progress(given.text(0), given.maybe_text(1)))
        }
        _ => return None,
    })
}

/// What a window or the bottom panel shows.
fn act_on_screen(sessions: &SessionReplica, name: &str, given: &Arguments) -> Option<Gave> {
    Some(match name {
        "sessions.setActiveSession" => nothing(sessions.set(|state| state.active_session_id = given.at(0))),
        "sessions.selectActiveSession" => nothing(sessions.select_active_session(given.maybe_text(0))),
        "sessions.setDetailTaskId" => {
            let options: Value = given.at(1);
            let options = DetailOptions {
                initial_edit: options["initialEdit"] == true,
                artifacts_view: options["artifactsView"] == true,
            };
            nothing(sessions.set_detail_task_id(given.maybe_text(0), options))
        }
        "sessions.requestTaskEdit" => nothing(sessions.request_task_edit(given.text(0))),
        "sessions.takeArtifactsViewRequest" => nothing(sessions.take_artifacts_view_request(given.text(0))),
        "sessions.claimDialogSession" => nothing(sessions.claim_dialog_session(given.text(0))),
        "sessions.releaseDialogSession" => nothing(sessions.release_dialog_session(given.text(0))),
        "sessions.setConversationSessionId" => {
            let tab = given.at::<Option<_>>(1).map(Shared::new);
            nothing(sessions.set_conversation_session_id(given.maybe_text(0), tab))
        }
        "sessions.setPendingTuiAnchor" => nothing(sessions.set_pending_tui_anchor(given.at(0))),
        _ => return None,
    })
}

pub fn session_rows(now: &SessionState, before: &SessionState, field: &str) -> Option<Value> {
    (field == "sessions").then(|| rows_since(&now.sessions, &before.sessions, |session| &session.id))
}

impl SessionReplicaWindow for FakeWindow {
    fn list_sessions(&self) -> Answer<Vec<Session>> {
        self.call("sessions.list", Vec::new())
    }

    fn session_usage(&self, project_id: Option<&str>) -> Answer<IndexMap<String, SessionUsage>> {
        self.call("sessions.getUsage", vec![json!(project_id)])
    }

    fn session_activity(&self) -> Answer<IndexMap<String, ActivityState>> {
        self.call("sessions.getActivity", Vec::new())
    }

    fn session_activity_reasons(&self) -> Answer<IndexMap<String, ActivityReason>> {
        self.call("sessions.getActivityReasons", Vec::new())
    }

    fn session_events(&self, project_id: Option<&str>) -> Answer<IndexMap<String, Vec<SessionEvent>>> {
        self.call("sessions.getEventsCache", vec![json!(project_id)])
    }

    fn session_first_output(&self) -> Answer<IndexMap<String, bool>> {
        self.call("sessions.getFirstOutput", Vec::new())
    }

    fn spawn_progress(&self) -> Answer<IndexMap<String, String>> {
        self.call("tasks.getSpawnProgress", Vec::new())
    }

    fn session_message_trails(&self) -> Answer<IndexMap<String, Vec<AssistantMessageTrailEntry>>> {
        self.call("sessions.getMessageTrails", Vec::new())
    }

    fn session_queue(&self) -> Answer<QueueSnapshot> {
        self.call("sessions.getQueueSnapshot", Vec::new())
    }

    fn spawn_session(&self, input: &Value, project_id: Option<&str>) -> Answer<Session> {
        self.call_with_null("sessions.spawn", vec![input.clone(), json!(project_id)])
    }

    fn kill_session(&self, session_id: &str) -> Answer<()> {
        self.call("sessions.kill", vec![json!(session_id)])
    }

    fn reset_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.call_with_null("sessions.reset", vec![json!(task_id), json!(project_id)])
    }

    fn suspend_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.call_with_null("sessions.suspend", vec![json!(task_id), json!(project_id)])
    }

    fn resume_session(
        &self,
        task_id: &str,
        resume_prompt: Option<&str>,
        project_id: Option<&str>,
    ) -> Answer<Option<Session>> {
        let arguments = vec![json!(task_id), json!(resume_prompt), json!(project_id)];
        self.call_with_null("sessions.resume", arguments)
    }

    fn resume_session_on_open(&self, task_id: &str, project_id: Option<&str>) -> Answer<()> {
        self.call_with_null("sessions.resumeOnOpen", vec![json!(task_id), json!(project_id)])
    }

    fn live_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<Option<Session>> {
        self.call_with_null("sessions.reconcile", vec![json!(task_id), json!(project_id)])
    }

    /// The original's reporter sends one failure of a kind, whichever call it was, and none that the main
    /// process saw.
    fn report_sync_failure(&self, fetch: &'static str, error: &CaughtError) {
        let mut log = self.log.borrow_mut();
        if !is_ipc_rejection_main_saw(&error.message)
            && !log
                .iter()
                .any(|entry| entry[1] == "session_sync" && entry[2] == "fetch")
        {
            log.push(json!(["report", "session_sync", "fetch", fetch]));
        }
    }

    fn claim_terminal_focus(&self, session_id: Option<&str>) {
        self.focus_claims.borrow_mut().push(session_id.map(str::to_owned));
    }

    /// `mergeRateLimitSnapshot` for windows whose reset nobody knows: the higher figure of each stays. The
    /// real one belongs to another crate.
    fn merge_rate_limits(
        &self,
        current: Option<&Shared<RateLimitSnapshot>>,
        incoming: RateLimitSnapshot,
        _now: i64,
    ) -> Shared<RateLimitSnapshot> {
        let Some(current) = current else {
            return Shared::new(incoming);
        };
        let mut merged = current.rate_limits.clone();
        let mut changed = false;
        for window in incoming.rate_limits {
            match merged.iter_mut().find(|held| held.id == window.id) {
                Some(held) if held.used_percentage >= window.used_percentage => continue,
                Some(held) => held.used_percentage = window.used_percentage,
                None => merged.push(window),
            }
            changed = true;
        }
        if !changed {
            return current.clone();
        }
        Shared::new(RateLimitSnapshot {
            rate_limits: merged,
            captured_at: incoming.captured_at,
            source_session_id: incoming.source_session_id,
        })
    }
}

/// What no test here asks the window for.
pub fn not_asked() -> ! {
    panic!("the board stores' crate tests this")
}

/// Only what ending a Command Terminal asks for. The board stores' crate tests the rest.
impl SessionWindow for FakeWindow {
    fn kill_transient(&self, session_id: &str, respawn: bool) -> Answer<()> {
        assert!(!respawn);
        self.call("sessions.killTransient", vec![json!(session_id)])
    }

    fn spawn_transient(&self, _: SpawnTransientSessionInput) -> Answer<SpawnTransientSessionResult> {
        not_asked()
    }

    fn set_transient_branch(&self, _: &str, _: &str) -> Answer<()> {
        not_asked()
    }

    fn inject_settings(&self, _: SessionInjectSettingsInput) -> Answer<SessionInjectSettingsResult> {
        not_asked()
    }

    fn start_shell(&self, _: &str, _: &ShellPaneOwner) -> Answer<Session> {
        not_asked()
    }

    fn worktree_head(&self, _: &str) -> Answer<GitWorktreeHeadResult> {
        not_asked()
    }

    fn save_detail_view_state(&self, _: &str, _: &TaskDetailViewState, _: Option<&str>) -> Answer<()> {
        not_asked()
    }

    fn crashed_surfaces(&self) -> Answer<IndexMap<String, BrowserCrashKind>> {
        not_asked()
    }

    fn offscreen_surfaces(&self) -> Answer<Vec<BrowserOffscreenSurface>> {
        not_asked()
    }

    fn upsert_session(&self, _: &Shared<Session>) {
        not_asked()
    }

    fn claim_arrival_focus(&self, _: &str) {
        not_asked()
    }

    fn is_task_popped_out(&self, _: &str, _: &str) -> bool {
        not_asked()
    }

    fn read_notes_draft(&self, _: &Value) -> ArtifactNotesDraft {
        not_asked()
    }

    fn set_timer(&self, _: u32, _: Box<dyn FnOnce()>) -> u64 {
        not_asked()
    }

    fn clear_timer(&self, _: u64) {
        not_asked()
    }
}
