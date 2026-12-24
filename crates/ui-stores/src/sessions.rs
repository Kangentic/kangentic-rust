//! The sessions as the main process has them: `session-store.ts`.
//!
//! The list here is a copy of the main process's. It pushes every change, [`SessionReplica::sync_sessions`]
//! reads all of it again, and some actions change it ahead of the answer. The panels of a task's window and
//! the Command Terminal are in the same state, and [`Sessions`] has what can be done with those.

use std::rc::Rc;

use futures_util::future::{join, join4};
use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::sessions::{SessionOwner as _, is_live_session_status};
use kangentic_shared_types::{
    ACTIVITY_TAB, ActivityReason, ActivityState, AssistantMessageTrailEntry, ConversationTabRequest, Number,
    OrUnknown, QueueSnapshot, Session, SessionEvent, SessionStatus, SessionUsage, SuspendedBy,
};
use kangentic_ui_helpers_board::activity_reason_start::ReasonStarts;
use kangentic_ui_helpers_text::rate_limit_window;
use kangentic_ui_stores_board::sessions::{
    PendingTuiAnchor, TaskRequest, has_session_state, plan_transient_recovery, remove_sessions, set_sessions,
    upsert_session,
};
use serde_json::{Value, json};

use crate::config::Configs;
use crate::handle::{Latest, handle};
use crate::open::RateLimitSnapshot;
use crate::session_lifecycle_hooks::SessionLifecycleHooks;
use crate::updater::{Updater, UpdaterState};
use crate::window::{Answer, Window};
use crate::{ById, Rows, Running, Shared, rows};
pub use kangentic_ui_stores_board::{SessionField, SessionState, Sessions};

/// The most events kept for one session. The oldest go first.
const MAX_EVENTS_PER_SESSION: usize = 500;

/// What the sessions ask of the main process and the window.
pub trait SessionReplicaWindow: Window {
    /// `sessions.list`, of every project.
    fn list_sessions(&self) -> Answer<Vec<Session>>;
    /// `sessions.getUsage`
    fn session_usage(&self, project_id: Option<&str>) -> Answer<IndexMap<String, SessionUsage>>;
    /// `sessions.getActivity`
    fn session_activity(&self) -> Answer<IndexMap<String, ActivityState>>;
    /// `sessions.getActivityReasons`
    fn session_activity_reasons(&self) -> Answer<IndexMap<String, ActivityReason>>;
    /// `sessions.getEventsCache`
    fn session_events(&self, project_id: Option<&str>) -> Answer<IndexMap<String, Vec<SessionEvent>>>;
    /// `sessions.getFirstOutput`
    fn session_first_output(&self) -> Answer<IndexMap<String, bool>>;
    /// `tasks.getSpawnProgress`
    fn spawn_progress(&self) -> Answer<IndexMap<String, String>>;
    /// `sessions.getMessageTrails`
    fn session_message_trails(&self) -> Answer<IndexMap<String, Vec<AssistantMessageTrailEntry>>>;
    /// `sessions.getQueueSnapshot`
    fn session_queue(&self) -> Answer<QueueSnapshot>;

    /// `sessions.spawn`. The input is a `SpawnSessionInput` without `startPath`, `openingPrompt` and
    /// `sessionIdCreation`, which the main process adds.
    fn spawn_session(&self, input: &Value, project_id: Option<&str>) -> Answer<Session>;
    /// `sessions.kill`
    fn kill_session(&self, session_id: &str) -> Answer<()>;
    /// `sessions.reset`
    fn reset_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()>;
    /// `sessions.suspend`
    fn suspend_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<()>;
    /// `sessions.resume`. Nothing comes back when the start was canceled.
    fn resume_session(
        &self,
        task_id: &str,
        resume_prompt: Option<&str>,
        project_id: Option<&str>,
    ) -> Answer<Option<Session>>;
    /// `sessions.resumeOnOpen`
    fn resume_session_on_open(&self, task_id: &str, project_id: Option<&str>) -> Answer<()>;
    /// `sessions.reconcile`: the session that runs for the task, if one does.
    fn live_session(&self, task_id: &str, project_id: Option<&str>) -> Answer<Option<Session>>;

    /// `reportRendererFailure('session_sync', 'fetch', ...)`, with the name of the call that failed.
    fn report_sync_failure(&self, fetch: &'static str, error: &CaughtError);
    /// `claimArrivalFocus`: the person chose this terminal, or none.
    fn claim_terminal_focus(&self, session_id: Option<&str>);
}

/// The other stores the sessions work with.
pub struct SessionNeighbors {
    pub configs: Configs,
    pub updater: Updater,
    /// Since when each session does what it does. The Agent Monitor's is the same one.
    pub reasons: Rc<ReasonStarts>,
}

/// How a task's window opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetailOptions {
    /// With the task's fields open for a change.
    pub initial_edit: bool,
    /// On the Artifacts view.
    pub artifacts_view: bool,
}

/// `mergeRateLimitSnapshot`. `None` when the report says nothing new. The state's own type is a copy, from
/// before the crate with the real one was there.
fn merge_rate_limits(
    current: Option<&Shared<RateLimitSnapshot>>,
    incoming: RateLimitSnapshot,
) -> Option<Shared<RateLimitSnapshot>> {
    let theirs = |snapshot: RateLimitSnapshot| rate_limit_window::RateLimitSnapshot {
        rate_limits: snapshot.rate_limits,
        captured_at: snapshot.captured_at,
        source_session_id: snapshot.source_session_id,
    };
    let now = incoming.captured_at.get();
    let current = current.map(|current| theirs(RateLimitSnapshot::clone(current)));
    let merged = rate_limit_window::merge_rate_limit_snapshot(current.as_ref(), &theirs(incoming), now)?;
    Some(Shared::new(RateLimitSnapshot {
        rate_limits: merged.rate_limits,
        captured_at: merged.captured_at,
        source_session_id: merged.source_session_id,
    }))
}

handle! {
    /// The sessions, and what keeps them in step with the main process.
    SessionReplica: SessionState, SessionField, SessionReplicaWindow, Latest, SessionNeighbors
}

/// What the main process keeps, with a newer value the window was told since. A session it does not keep
/// any more is not in the result.
fn reconcile<T: Clone>(cached: IndexMap<String, T>, current: &IndexMap<String, T>) -> IndexMap<String, T> {
    let keep_newer = |(id, cached)| {
        let value = current.get(&id).cloned().unwrap_or(cached);
        (id, value)
    };
    cached.into_iter().map(keep_newer).collect()
}

/// What came and went while the main process was asked.
struct SyncGap {
    live: IndexSet<String>,
    removed: IndexSet<String>,
    arrived: IndexSet<String>,
}

impl SyncGap {
    /// For a map the main process gives whole.
    fn whole<T: Clone>(&self, cached: Option<IndexMap<String, T>>, current: &mut ById<T>) {
        if let Some(cached) = cached {
            *current = Shared::new(self.settle(reconcile(cached, current), current));
        }
    }

    /// For a map the main process gives for one project. A live session of another project keeps its value.
    fn of_project<T: Clone>(&self, cached: Option<IndexMap<String, T>>, current: &mut ById<T>) {
        if let Some(cached) = cached {
            let mut kept = reconcile(cached, current);
            for (id, value) in current.iter() {
                if self.live.contains(id) && !kept.contains_key(id) {
                    kept.insert(id.clone(), value.clone());
                }
            }
            *current = Shared::new(self.settle(kept, current));
        }
    }

    /// The main process answered before the gap: a session that went is still in the answer, and one that
    /// came is not.
    fn settle<T: Clone>(
        &self,
        mut kept: IndexMap<String, T>,
        current: &IndexMap<String, T>,
    ) -> IndexMap<String, T> {
        kept.retain(|id, _| !self.removed.contains(id));
        for id in &self.arrived {
            if let Some(value) = current.get(id)
                && !kept.contains_key(id)
            {
                kept.insert(id.clone(), value.clone());
            }
        }
        kept
    }
}

fn shared_values<T>(values: IndexMap<String, T>) -> IndexMap<String, Shared<T>> {
    let share = |(id, value)| (id, Shared::new(value));
    values.into_iter().map(share).collect()
}

/// The sessions after a sync. A row that changed or went while the main process was asked stays as it is
/// now, and one that came is kept.
fn merge_sessions(
    fresh: Vec<Session>,
    before: &IndexMap<String, Shared<Session>>,
    now: &IndexMap<String, Shared<Session>>,
) -> Vec<Shared<Session>> {
    let listed: IndexSet<String> = fresh.iter().map(|session| session.id.clone()).collect();
    let mut merged = Vec::with_capacity(fresh.len());
    for session in fresh {
        match (before.get(&session.id), now.get(&session.id)) {
            (Some(_), None) => {}
            (Some(before), Some(now)) if before != now => merged.push(now.clone()),
            _ => merged.push(Shared::new(session)),
        }
    }
    let arrived = now
        .iter()
        .filter(|(id, _)| !before.contains_key(*id) && !listed.contains(*id));
    merged.extend(arrived.map(|(_, session)| session.clone()));
    merged
}

fn by_id(state: &SessionState) -> IndexMap<String, Shared<Session>> {
    let pair = |session: &Shared<Session>| (session.id.clone(), session.clone());
    state.sessions.iter().map(pair).collect()
}

/// Changes the sessions `is_meant` answers yes for.
fn change_sessions(
    state: &mut SessionState,
    is_meant: impl Fn(&Session) -> bool,
    change: impl Fn(&mut Session),
) {
    let changed = |session: &Shared<Session>| {
        if is_meant(session) {
            session.with(&change)
        } else {
            session.clone()
        }
    };
    let sessions = state.sessions.iter().map(changed).collect();
    set_sessions(state, sessions);
}

/// Puts a session last, in place of every other `goes` answers yes for, and shows it.
fn put_last(state: &mut SessionState, session: &Shared<Session>, goes: impl Fn(&Session) -> bool) {
    let stays = |other: &&Shared<Session>| !goes(other);
    let mut sessions: Vec<_> = state.sessions.iter().filter(stays).cloned().collect();
    sessions.push(session.clone());
    set_sessions(state, sessions);
    state.active_session_id = Some(session.id.clone());
}

fn add_events(
    events: &mut IndexMap<String, Rows<SessionEvent>>,
    session_id: &str,
    more: impl IntoIterator<Item = SessionEvent>,
) {
    let kept = events.entry(session_id.to_owned()).or_default();
    kept.change(|kept| {
        kept.extend(more.into_iter().map(Shared::new));
        let over = kept.len().saturating_sub(MAX_EVENTS_PER_SESSION);
        kept.drain(..over);
    });
}

impl SessionReplica {
    /// Gives the project store the way to end a project's Command Terminals. The app calls it once, when it
    /// has made both.
    pub fn register_lifecycle_hooks(&self, sessions: &Sessions, hooks: &SessionLifecycleHooks) {
        let (window, sessions) = (Rc::clone(&self.0.window), sessions.clone());
        hooks.register(move |project_id| {
            let killed = sessions.kill_transient_session_for_project(project_id);
            crate::start(|rest| window.spawn(rest), async move {
                killed.await;
                Ok(())
            })
        });
    }

    /// The project a call is for: the one the caller names, or else the open one.
    fn project(&self, project_id: Option<&str>) -> Option<String> {
        project_id
            .map(str::to_owned)
            .or_else(|| self.window().current_project_id())
    }

    /// One call of a sync. A call that fails is reported, and leaves what the state holds.
    async fn fetch<T>(&self, name: &'static str, answer: Answer<T>) -> Option<T> {
        match answer.await {
            Ok(value) => Some(value),
            Err(error) => {
                self.window().report_sync_failure(name, &error);
                None
            }
        }
    }

    /// Lets the sync that runs now end without a change, because another project opens.
    pub fn cancel_sync(&self) {
        self.0.memory.next();
    }

    /// Reads all of it again from the main process. `false` when a newer sync or [`Self::cancel_sync`] came
    /// in between, or when the list could not be read.
    pub fn sync_sessions(&self) -> Running<bool> {
        let this = self.clone();
        self.start(async move {
            let call = this.0.memory.next();
            let project = this.window().current_project_id();
            let before = by_id(&this.get());
            let window = this.window();
            let fetches = join(
                join4(
                    this.fetch("list", window.list_sessions()),
                    this.fetch("getUsage", window.session_usage(project.as_deref())),
                    this.fetch("getActivity", window.session_activity()),
                    this.fetch("getActivityReasons", window.session_activity_reasons()),
                ),
                join4(
                    this.fetch("getEventsCache", window.session_events(project.as_deref())),
                    this.fetch("getFirstOutput", window.session_first_output()),
                    this.fetch("getSpawnProgress", window.spawn_progress()),
                    this.fetch("getMessageTrails", window.session_message_trails()),
                ),
            );
            let ((sessions, usage, activity, reasons), (events, first_output, spawn_progress, trails)) =
                fetches.await;
            let Some(sessions) = sessions.filter(|_| this.0.memory.is(call)) else {
                return false;
            };
            this.apply_sync(
                &before,
                Fetched {
                    sessions,
                    usage,
                    activity,
                    reasons,
                    events,
                    first_output,
                    spawn_progress,
                    trails,
                },
            );
            true
        })
    }

    fn apply_sync(&self, before: &IndexMap<String, Shared<Session>>, fetched: Fetched) {
        let state = self.get();
        let now = by_id(&state);
        let sessions = merge_sessions(fetched.sessions, before, &now);
        let live = || {
            sessions
                .iter()
                .filter(|session| is_live_session_status(session.status))
        };
        let live_tasks: IndexSet<String> = live().map(|session| session.task_id.clone()).collect();
        let gone = |id: &&String| !now.contains_key(*id);
        let came = |id: &&String| !before.contains_key(*id);
        let gap = SyncGap {
            live: live().map(|session| session.id.clone()).collect(),
            removed: before.keys().filter(gone).cloned().collect(),
            arrived: now.keys().filter(came).cloned().collect(),
        };

        // A session that runs has started, so its task shows no progress any more.
        let mut progress = match fetched.spawn_progress {
            Some(cached) => reconcile(cached, &state.spawn_progress),
            None => (*state.spawn_progress).clone(),
        };
        progress.retain(|task_id, _| !live_tasks.contains(task_id));
        let mut labels = (*state.pending_command_label).clone();
        labels.retain(|task_id, _| live_tasks.contains(task_id) || progress.contains_key(task_id));

        let rate_limits = fetched.usage.as_ref().map_or_else(
            || state.latest_rate_limits.clone(),
            |usage| self.fold_rate_limits(&state, usage),
        );
        let received_at = self.window().now();
        for (session_id, reason) in fetched.reasons.iter().flatten() {
            let reasons = &self.others().reasons;
            reasons.note_reason_start(session_id, Some(reason), received_at);
        }

        self.set(|state| {
            let active = state.active_session_id.take();
            state.active_session_id =
                active.filter(|active| sessions.iter().any(|session| &session.id == active));
            set_sessions(state, sessions);
            state.sessions_hydrated = true;
            state.latest_rate_limits = rate_limits;
            gap.of_project(fetched.usage.map(shared_values), &mut state.session_usage);
            gap.whole(fetched.activity, &mut state.session_activity);
            gap.whole(
                fetched.reasons.map(shared_values),
                &mut state.session_activity_reason,
            );
            gap.whole(
                fetched.trails.map(shared_values),
                &mut state.session_message_trails,
            );
            let events = fetched.events.map(|events| {
                let share = |(id, events)| (id, Shared::new(rows(events)));
                events.into_iter().map(share).collect()
            });
            gap.of_project(events, &mut state.session_events);
            gap.whole(fetched.first_output, &mut state.session_first_output);
            state.spawn_progress = Shared::new(progress);
            state.pending_command_label = Shared::new(labels);
        });

        let state = self.get();
        if let Some(recovered) = plan_transient_recovery(&state.sessions, &state.transient_sessions) {
            self.set(|state| state.transient_sessions = Shared::new(recovered));
        }
    }

    /// The account's limits after these reports.
    fn fold_rate_limits<'a>(
        &self,
        state: &SessionState,
        reports: impl IntoIterator<Item = (&'a String, &'a SessionUsage)>,
    ) -> Option<Shared<RateLimitSnapshot>> {
        let now = self.window().now();
        let mut latest = state.latest_rate_limits.clone();
        for (session_id, usage) in reports {
            if let Some(rate_limits) = &usage.rate_limits {
                let incoming = RateLimitSnapshot {
                    rate_limits: rate_limits.clone(),
                    captured_at: now.into(),
                    source_session_id: session_id.clone(),
                };
                latest = merge_rate_limits(latest.as_ref(), incoming).or(latest);
            }
        }
        latest
    }

    pub fn spawn_session(&self, input: Value) -> Running<Result<Shared<Session>, CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let project = this.window().current_project_id();
            let session = this.window().spawn_session(&input, project.as_deref()).await?;
            let session = Shared::new(session);
            this.set(|state| {
                put_last(state, &session, |other| {
                    other.id == session.id || other.task_id == session.task_id
                });
            });
            Ok(session)
        })
    }

    pub fn kill_session(&self, session_id: &str) -> Running<Result<(), CaughtError>> {
        let (this, session_id) = (self.clone(), session_id.to_owned());
        self.start(async move {
            this.window().kill_session(&session_id).await?;
            this.update_session(&session_id, |session| {
                session.status = SessionStatus::Exited;
                session.exit_code = Some(Number::from(-1));
            });
            Ok(())
        })
    }

    pub fn reset_session(&self, task_id: &str, project_id: Option<&str>) -> Running<Result<(), CaughtError>> {
        let (this, task_id, project) = (self.clone(), task_id.to_owned(), self.project(project_id));
        self.start(async move {
            this.window().reset_session(&task_id, project.as_deref()).await?;
            this.set(|state| {
                let stays = |session: &&Shared<Session>| session.task_id != task_id;
                let sessions = state.sessions.iter().filter(stays).cloned().collect();
                set_sessions(state, sessions);
            });
            Ok(())
        })
    }

    /// Pauses a task's session. The row says so before the main process answers. When it refuses, the row is
    /// read again.
    pub fn suspend_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Running<Result<(), CaughtError>> {
        let (this, task_id, project) = (self.clone(), task_id.to_owned(), self.project(project_id));
        self.start(async move {
            this.set(|state| {
                change_sessions(
                    state,
                    |session| session.task_id == task_id,
                    |session| {
                        if session.status != SessionStatus::Suspended {
                            session.suspended_by = Some(Some(OrUnknown::Known(SuspendedBy::User)));
                        }
                        session.status = SessionStatus::Suspended;
                    },
                );
            });
            let suspended = this.window().suspend_session(&task_id, project.as_deref()).await;
            if suspended.is_err()
                && let Err(error) = this.reconcile_session(&task_id, project.as_deref()).await
            {
                let operation = "reconcile_after_refused_suspend";
                this.window().report_failure("session_sync", operation, &error);
            }
            suspended
        })
    }

    /// Goes on with a paused session. `None` when the start was canceled.
    pub fn resume_session(
        &self,
        task_id: &str,
        resume_prompt: Option<&str>,
        project_id: Option<&str>,
    ) -> Running<Result<Option<Shared<Session>>, CaughtError>> {
        let (this, task_id, project) = (self.clone(), task_id.to_owned(), self.project(project_id));
        let resume_prompt = resume_prompt.map(str::to_owned);
        self.start(async move {
            let resumed =
                this.window()
                    .resume_session(&task_id, resume_prompt.as_deref(), project.as_deref());
            let Some(session) = resumed.await?.map(Shared::new) else {
                return Ok(None);
            };
            this.set(|state| put_last(state, &session, |other| other.task_id == task_id));
            Ok(Some(session))
        })
    }

    /// Tells the main process that a task was opened, so that it goes on with a session the last run of the
    /// app left. Nobody hears of a failure, as in the original.
    pub fn resume_on_open(&self, task_id: &str, project_id: Option<&str>) {
        let project = self.project(project_id);
        let resumed = self.window().resume_session_on_open(task_id, project.as_deref());
        drop(self.start(resumed));
    }

    /// Asks for the session that runs for a task, and puts it in the list. A `None` leaves the list alone.
    pub fn reconcile_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> Running<Result<Option<Shared<Session>>, CaughtError>> {
        let (this, project) = (self.clone(), self.project(project_id));
        let live = self.window().live_session(task_id, project.as_deref());
        self.start(async move {
            let session = live.await?.map(Shared::new);
            if let Some(session) = &session {
                this.set(|state| {
                    upsert_session(state, session);
                    forget_progress(state, &session.task_id);
                });
            }
            Ok(session)
        })
    }

    /// Shows a session the person chose in the bottom panel, and remembers its task for the project.
    pub fn select_active_session(&self, session_id: Option<&str>) {
        let session_id = session_id.map(str::to_owned);
        let chosen = session_id.as_deref().filter(|id| *id != ACTIVITY_TAB);
        self.window().claim_terminal_focus(chosen);
        self.set(|state| state.active_session_id.clone_from(&session_id));

        let state = self.get();
        let session = chosen.and_then(|id| state.sessions.iter().find(|session| session.id == id));
        let (Some(session), Some(project)) = (session, self.window().current_project_id()) else {
            return;
        };
        if session.is_transient() || session.project_id != project {
            return;
        }
        let configs = &self.others().configs;
        let mut last_tasks = configs.get().config.last_active_task_by_project.clone();
        if last_tasks.get(&project) == Some(&session.task_id) {
            return;
        }
        last_tasks.insert(project, session.task_id.clone());
        configs.save_both("lastActiveTaskByProject", json!(last_tasks), |config| {
            config.last_active_task_by_project.clone_from(&last_tasks);
        });
    }

    /// Opens a task's window, or closes the one that is open.
    pub fn set_detail_task_id(&self, task_id: Option<&str>, options: DetailOptions) {
        self.set(|state| {
            let request = |wanted: bool| {
                let task_id = task_id.filter(|_| wanted)?.to_owned();
                Some(Shared::new(TaskRequest { task_id }))
            };
            let edit = request(options.initial_edit);
            state.detail_task_id = task_id.map(str::to_owned);
            state.detail_task_initial_edit = edit.is_some();
            if edit.is_some() {
                state.task_edit_request = edit;
            }
            state.artifacts_view_request = request(options.artifacts_view);
        });
        if let Some(task_id) = task_id {
            self.others().updater.set(UpdaterState::close_page);
            if !options.initial_edit {
                self.resume_on_open(task_id, None);
            }
        }
    }

    pub fn request_task_edit(&self, task_id: &str) {
        let task_id = task_id.to_owned();
        self.set(|state| state.task_edit_request = Some(Shared::new(TaskRequest { task_id })));
    }

    /// The task's window has gone to its Artifacts view.
    pub fn take_artifacts_view_request(&self, task_id: &str) {
        self.set(|state| {
            let request = &mut state.artifacts_view_request;
            if request.as_ref().is_some_and(|request| request.task_id == task_id) {
                *request = None;
            }
        });
    }

    /// A window shows this session's terminal.
    pub fn claim_dialog_session(&self, session_id: &str) {
        self.set(|state| {
            if !state.dialog_session_ids.iter().any(|id| id == session_id) {
                let ids = &mut state.dialog_session_ids;
                ids.change(|ids| ids.push(session_id.to_owned()));
            }
        });
    }

    pub fn release_dialog_session(&self, session_id: &str) {
        self.set(|state| {
            let ids = &mut state.dialog_session_ids;
            ids.change(|ids| ids.retain(|id| id != session_id));
        });
    }

    /// Opens the conversation of a session, on a tab, or closes it. Each open counts up, so that the same
    /// session again is a request of its own.
    pub fn set_conversation_session_id(
        &self,
        session_id: Option<&str>,
        tab: Option<Shared<ConversationTabRequest>>,
    ) {
        self.set(|state| {
            state.conversation_session_id = session_id.map(str::to_owned);
            state.conversation_tab = tab.filter(|_| session_id.is_some());
            state.conversation_request_id += u64::from(session_id.is_some());
        });
    }

    pub fn set_pending_tui_anchor(&self, anchor: Option<PendingTuiAnchor>) {
        self.set(|state| state.pending_tui_anchor = anchor.map(Shared::new));
    }

    /// The main process said how a session is now. A task whose session is paused may be starting its next
    /// one, so its progress stays.
    pub fn upsert_session(&self, session: &Shared<Session>) {
        self.set(|state| {
            upsert_session(state, session);
            if session.status != SessionStatus::Suspended {
                forget_progress(state, &session.task_id);
            }
        });
    }

    /// `updateSessionStatus`
    pub fn update_session(&self, session_id: &str, change: impl Fn(&mut Session)) {
        self.set(|state| change_sessions(state, |session| session.id == session_id, change));
    }

    /// The main process does not have this session any more. Everything the state holds for it goes.
    pub fn remove_session(&self, session_id: &str) {
        self.others().reasons.forget_reason_starts([session_id]);
        self.set(|state| {
            if has_session_state(state, session_id) {
                remove_sessions(state, &[session_id.to_owned()]);
            }
        });
    }

    pub fn update_usage(&self, session_id: &str, usage: SessionUsage) {
        self.batch_update_usage(IndexMap::from([(session_id.to_owned(), usage)]));
    }

    pub fn batch_update_usage(&self, reports: IndexMap<String, SessionUsage>) {
        let rate_limits = self.fold_rate_limits(&self.get(), &reports);
        self.set(|state| {
            state.latest_rate_limits = rate_limits;
            let usage = &mut state.session_usage;
            usage.change(|usage| usage.extend(shared_values(reports)));
        });
    }

    pub fn mark_first_output(&self, session_id: &str) {
        self.set(|state| put(&mut state.session_first_output, session_id, true));
    }

    /// `reason` is `None` where the main process gave none, and then the one before stays.
    pub fn update_activity(&self, session_id: &str, activity: ActivityState, reason: Option<ActivityReason>) {
        if reason.is_some() {
            let (reasons, now) = (&self.others().reasons, self.window().now());
            reasons.note_reason_start(session_id, reason.as_ref(), now);
        }
        self.set(|state| {
            put(&mut state.session_activity, session_id, activity);
            if let Some(reason) = reason {
                put(
                    &mut state.session_activity_reason,
                    session_id,
                    Shared::new(reason),
                );
            }
        });
    }

    pub fn update_message_trail(&self, session_id: &str, entries: Vec<AssistantMessageTrailEntry>) {
        self.set(|state| {
            put(
                &mut state.session_message_trails,
                session_id,
                Shared::new(entries),
            );
        });
    }

    pub fn add_event(&self, session_id: &str, event: SessionEvent) {
        self.batch_add_events([(session_id.to_owned(), event)]);
    }

    pub fn batch_add_events(&self, entries: impl IntoIterator<Item = (String, SessionEvent)>) {
        self.set(|state| {
            state.session_events.change(|events| {
                for (session_id, event) in entries {
                    add_events(events, &session_id, [event]);
                }
            });
        });
    }

    pub fn clear_events(&self, session_id: &str) {
        self.set(|state| forget(&mut state.session_events, session_id));
    }

    pub fn set_pending_command_label(&self, task_id: &str, label: &str) {
        self.set(|state| put(&mut state.pending_command_label, task_id, label.to_owned()));
    }

    pub fn clear_pending_command_label(&self, task_id: &str) {
        self.set(|state| forget(&mut state.pending_command_label, task_id));
    }

    /// What a task's agent does while it starts. `None` when it has started, or has not.
    pub fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        self.set(|state| match label {
            Some(label) => put(&mut state.spawn_progress, task_id, label.to_owned()),
            None => forget_progress(state, task_id),
        });
    }

    /// `getRunningCount`
    #[must_use]
    pub fn running_count(&self) -> usize {
        self.count(SessionStatus::Running)
    }

    /// `getQueuedCount`
    #[must_use]
    pub fn queued_count(&self) -> usize {
        self.count(SessionStatus::Queued)
    }

    fn count(&self, status: SessionStatus) -> usize {
        let state = self.get();
        let sessions = state.sessions.iter();
        sessions.filter(|session| session.status == status).count()
    }

    pub fn sync_queue_snapshot(&self) -> Running<Result<(), CaughtError>> {
        let this = self.clone();
        self.start(async move {
            let queue = this.window().session_queue().await?;
            this.set(|state| state.queue_snapshot = Shared::new(queue));
            Ok(())
        })
    }
}

/// What the main process answered. A call that failed is `None`.
struct Fetched {
    sessions: Vec<Session>,
    usage: Option<IndexMap<String, SessionUsage>>,
    activity: Option<IndexMap<String, ActivityState>>,
    reasons: Option<IndexMap<String, ActivityReason>>,
    events: Option<IndexMap<String, Vec<SessionEvent>>>,
    first_output: Option<IndexMap<String, bool>>,
    spawn_progress: Option<IndexMap<String, String>>,
    trails: Option<IndexMap<String, Vec<AssistantMessageTrailEntry>>>,
}

fn put<T: Clone>(map: &mut ById<T>, id: &str, value: T) {
    map.change(|map| {
        map.insert(id.to_owned(), value);
    });
}

fn forget<T: Clone>(map: &mut ById<T>, id: &str) {
    map.change(|map| {
        map.shift_remove(id);
    });
}

fn forget_progress(state: &mut SessionState, task_id: &str) {
    forget(&mut state.spawn_progress, task_id);
}
