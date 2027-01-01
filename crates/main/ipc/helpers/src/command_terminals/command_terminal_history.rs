//! `command-terminal-history.ts`: the conversations that Command Terminals held, for Earlier conversations and for the
//! terminals a restart brings back. It is written from what the sessions tell.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use futures_util::{StreamExt, stream};
use indexmap::IndexMap;
use kangentic_activity_tracking::Timers;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    CommandTerminalHistoryRepository, CommandTerminalHistoryRow, RecordConversationInput,
    RepositoryError, TerminalGrid,
};
use kangentic_i18n::Locale;
use kangentic_shared_domain::agent::parse_model_id;
use kangentic_shared_domain::command_terminal::normalize_command_terminal_name;
use kangentic_shared_domain::js;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_types::{
    CommandTerminalHistoryEntry, CommandTerminalHistorySearchResult, EventType, OrUnknown,
    PromptReason, Session, SessionEvent, SessionStatus, SessionUsage,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::agent::agent_app::Background;
use kangentic_workflows::app::{Database, Databases};

use crate::app::{
    AgentSessionReport, Failure, HANDLER_STEP, Listening, Reports, SessionEvents, Sessions,
};

const FIRST_PROMPT_MAX_LENGTH: usize = 200;
const AVAILABILITY_CHECKS_AT_ONCE: usize = 8;
/// How long a transcript that was found counts as there.
const AVAILABILITY_RECHECK_MS: f64 = 5.0 * 60.0 * 1000.0;

/// `firstPromptLine`: the start of a message on one line. `None` for one of only spaces. Half an emoji at the cut
/// is U+FFFD, as it is in the original's database.
#[must_use]
pub fn first_prompt_line(prompt_text: &str) -> Option<String> {
    let line = js::join_spaces(prompt_text);
    let line = js::trim(&line);
    if line.is_empty() {
        return None;
    }
    let start = js::first_units(line, FIRST_PROMPT_MAX_LENGTH);
    let has_half = start.len() < line.len() && js::length(start) < FIRST_PROMPT_MAX_LENGTH;
    Some(format!("{start}{}", if has_half { "\u{FFFD}" } else { "" }))
}

/// What the history asks of the rest of the app (`CommandTerminalHistoryDeps`).
pub trait TerminalHistoryApp {
    /// `conversationAvailable`: whether the agent still has the conversation.
    fn conversation_available(
        &self,
        row: &CommandTerminalHistoryRow,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>>;

    /// Broadcasts `IPC.COMMAND_TERMINAL_HISTORY_CHANGED`.
    fn notify_changed(&self, project_id: &str);

    /// `retrievalService.scheduleCommandTerminalIndex`
    fn conversation_ended(&self, project_id: &str, agent_session_id: &str);

    /// `retrievalService.searchCommandTerminalText`
    fn search_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>>;

    /// `claimCommandTerminalRestore`
    fn claim_restore(&self, project_id: &str);

    /// The conversations that terminals on the project's host hold.
    ///
    /// # Errors
    /// When nobody can say which those are. A conversation may then not be resumed, and no row be taken for unused.
    fn remote_conversation_ids(&self, project_id: &str) -> Result<Vec<String>, Failure>;
}

/// `statusShowsModel`
fn status_shows_model(reported_model: &str, picked_model: &str) -> bool {
    let base = |model: &str| parse_model_id(model).base_id.to_lowercase();
    base(reported_model).contains(&base(picked_model))
}

/// What a restart needs to bring a terminal back as it was.
#[derive(Default, Clone)]
struct TerminalRestoreFacts {
    grid: Option<TerminalGrid>,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Clone)]
struct HeldConversation {
    project_id: String,
    agent_session_id: String,
    touched: bool,
    label: Option<String>,
    named_by_user: bool,
    prompted: bool,
}

struct PickedModel {
    model: String,
    from_model: String,
}

/// All but `resumes_in_flight` and `transcript_found_at` by session.
#[derive(Default)]
struct State {
    held: IndexMap<String, HeldConversation>,
    /// What the user said, and the name they gave, before the conversation had a row.
    prompt_before_row: HashMap<String, String>,
    label_before_row: HashMap<String, Option<String>>,
    restore_facts: HashMap<String, TerminalRestoreFacts>,
    reported_model: HashMap<String, String>,
    picked_model: HashMap<String, PickedModel>,
    /// By conversation: the session that resumes it, once there is one.
    resumes_in_flight: IndexMap<String, Option<String>>,
    /// By conversation, in milliseconds.
    transcript_found_at: HashMap<String, f64>,
}

#[derive(Clone)]
pub struct CommandTerminalHistoryParts {
    pub sessions: Rc<dyn Sessions>,
    pub events: Rc<dyn SessionEvents>,
    pub databases: Rc<dyn Databases>,
    pub stamps: Rc<dyn Stamps>,
    pub app: Rc<dyn TerminalHistoryApp>,
    pub reports: Rc<dyn Reports>,
    pub background: Rc<dyn Background>,
    pub timers: Rc<Timers>,
    /// The language the user reads.
    pub locale: Rc<dyn Fn() -> Locale>,
}

pub struct CommandTerminalHistory {
    parts: CommandTerminalHistoryParts,
    state: RefCell<State>,
    listening: RefCell<Vec<Listening>>,
    is_disposed: Cell<bool>,
}

type Written = Result<(), RepositoryError>;

impl CommandTerminalHistory {
    #[must_use]
    pub fn new(parts: CommandTerminalHistoryParts) -> Rc<Self> {
        Rc::new(Self {
            parts,
            state: RefCell::default(),
            listening: RefCell::default(),
            is_disposed: Cell::new(false),
        })
    }

    pub fn start(self: &Rc<Self>) {
        if !self.listening.borrow().is_empty() || self.is_disposed.get() {
            return;
        }
        let events = &self.parts.events;
        let history = || Rc::downgrade(self);
        let (reported, changed, removed, told, used) =
            (history(), history(), history(), history(), history());
        let listening = vec![
            events.on_agent_session_id(Rc::new(move |report| {
                if let Some(history) = reported.upgrade() {
                    history.on_agent_session_id(report);
                }
            })),
            events.on_changed(Rc::new(move |session_id, session| {
                if let (Some(history), Some(session)) = (changed.upgrade(), session) {
                    history.on_session_changed(session_id, session);
                }
            })),
            events.on_removed(Rc::new(move |session_id, _| {
                if let Some(history) = removed.upgrade() {
                    history.on_session_removed(session_id);
                }
            })),
            events.on_event(Rc::new(move |session_id, event| {
                if let Some(history) = told.upgrade() {
                    history.on_session_event(session_id, event);
                }
            })),
            events.on_usage(Rc::new(move |session_id, usage| {
                if let Some(history) = used.upgrade() {
                    history.on_session_usage(session_id, usage);
                }
            })),
        ];
        *self.listening.borrow_mut() = listening;
    }

    pub fn dispose(&self) {
        if self.is_disposed.replace(true) {
            return;
        }
        drop(self.listening.take());
        self.state.take();
    }

    /// `getRepository`. `None` when the project's database does not open, which is reported where it fails.
    fn table(&self, project_id: &str) -> Option<Database> {
        self.parts.databases.get(project_id).ok()
    }

    fn repository<'a>(&'a self, database: &'a Database) -> CommandTerminalHistoryRepository<'a> {
        CommandTerminalHistoryRepository::new(database, &*self.parts.stamps)
    }

    /// Writes to a project's table, when it has one.
    fn write(
        &self,
        project_id: &str,
        step: &str,
        action: impl FnOnce(&CommandTerminalHistoryRepository<'_>) -> Written,
    ) {
        if let Some(database) = self.table(project_id) {
            self.write_to(&database, step, action);
        }
    }

    /// Writes to the table that `list` has kept. A project that was removed meanwhile gets no new one.
    fn write_kept(
        &self,
        project_id: &str,
        step: &str,
        action: impl FnOnce(&CommandTerminalHistoryRepository<'_>) -> Written,
    ) {
        match self.parts.databases.open(project_id) {
            Some(database) => self.write_to(&database, step, action),
            None => self.report("history_write", step, &WorkflowError::DatabaseClosed.into()),
        }
    }

    fn write_to(
        &self,
        database: &Database,
        step: &str,
        action: impl FnOnce(&CommandTerminalHistoryRepository<'_>) -> Written,
    ) {
        if let Err(error) = action(&self.repository(database)) {
            self.report("history_write", step, &error.into());
        }
    }

    fn read<T>(
        &self,
        project_id: &str,
        step: &str,
        action: impl FnOnce(&CommandTerminalHistoryRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Option<T> {
        let database = self.table(project_id)?;
        let result = action(&self.repository(&database));
        result
            .map_err(|error| self.report("history_read", step, &error.into()))
            .ok()
    }

    fn report(&self, reported_step: &'static str, step: &str, error: &Failure) {
        let tags = [("area", "command_terminal"), ("step", reported_step)];
        self.parts
            .reports
            .report(HANDLER_STEP, &**error, &tags, &[]);
        tracing::warn!("[COMMAND_TERMINAL] history {step} failed (non-fatal): {error}");
    }

    /// The conversation a session holds.
    fn held(&self, session_id: &str) -> Option<HeldConversation> {
        self.state.borrow().held.get(session_id).cloned()
    }

    /// `getSession`, for a Command Terminal.
    fn terminal(&self, session_id: &str) -> Option<Session> {
        let session = self.parts.sessions.get(session_id);
        session.filter(is_command_terminal_session)
    }

    /// `recordGrid`
    pub fn record_grid(&self, session_id: &str, grid: TerminalGrid) {
        if self.is_disposed.get() {
            return;
        }
        let mut state = self.state.borrow_mut();
        state
            .restore_facts
            .entry(session_id.to_owned())
            .or_default()
            .grid = Some(grid);
        drop(state);
        if let Some(held) = self.held(session_id) {
            self.write(&held.project_id, "grid", |table| {
                table.set_grid(&held.agent_session_id, grid)
            });
        }
    }

    /// `recordRuntimeSettings`. A model the agent does not show yet waits until it does.
    pub fn record_runtime_settings(
        &self,
        session_id: &str,
        model: Option<&str>,
        effort: Option<&str>,
    ) {
        if self.is_disposed.get() {
            return;
        }
        let from_model = self.state.borrow().reported_model.get(session_id).cloned();
        if let (Some(model), Some(from_model)) = (model, from_model)
            && !status_shows_model(&from_model, model)
        {
            let picked = PickedModel {
                model: model.to_owned(),
                from_model,
            };
            let mut state = self.state.borrow_mut();
            state.picked_model.insert(session_id.to_owned(), picked);
            drop(state);
            self.apply_runtime_settings(session_id, None, effort);
            return;
        }
        self.apply_runtime_settings(session_id, model, effort);
    }

    fn apply_runtime_settings(&self, session_id: &str, model: Option<&str>, effort: Option<&str>) {
        if model.is_none() && effort.is_none() {
            return;
        }
        let mut state = self.state.borrow_mut();
        let facts = state
            .restore_facts
            .entry(session_id.to_owned())
            .or_default();
        if let Some(model) = model {
            facts.model = Some(model.to_owned());
        }
        if let Some(effort) = effort {
            facts.effort = Some(effort.to_owned());
        }
        drop(state);
        if let Some(held) = self.held(session_id) {
            self.write(&held.project_id, "settings", |table| {
                table.set_runtime_settings(&held.agent_session_id, model, effort)
            });
        }
    }

    fn on_session_usage(&self, session_id: &str, usage: &SessionUsage) {
        let reported_model = usage.model.id.as_str();
        let is_reported = usage.model.reported_by_agent == Some(true) && !reported_model.is_empty();
        if self.is_disposed.get() || !is_reported || self.terminal(session_id).is_none() {
            return;
        }
        let mut state = self.state.borrow_mut();
        state
            .reported_model
            .insert(session_id.to_owned(), reported_model.to_owned());
        let is_same = |picked: &PickedModel| picked.from_model == reported_model;
        if state.picked_model.get(session_id).is_none_or(is_same) {
            return;
        }
        let picked = state.picked_model.remove(session_id);
        drop(state);
        if let Some(PickedModel { model, .. }) = picked
            && status_shows_model(reported_model, &model)
        {
            self.apply_runtime_settings(session_id, Some(&model), None);
        }
    }

    /// `listOpen`: the used conversations whose terminal is open, or was when the app went away.
    #[must_use]
    pub fn list_open(&self, project_id: &str) -> Vec<CommandTerminalHistoryRow> {
        self.read(project_id, "list-open", |table| table.list_open_used())
            .unwrap_or_default()
    }

    /// `claimResume`: whether the caller may resume the conversation. Nobody else may until it is settled.
    ///
    /// # Errors
    /// When nobody can say which conversations the project's host holds.
    pub fn claim_resume(&self, project_id: &str, agent_session_id: &str) -> Result<bool, Failure> {
        let app = &self.parts.app;
        let of_host = app.remote_conversation_ids(project_id)?;
        if of_host.iter().any(|id| id == agent_session_id) {
            return Ok(false);
        }
        let state = self.state.borrow();
        let mut held = state.held.values();
        if state.resumes_in_flight.contains_key(agent_session_id)
            || held.any(|held| held.agent_session_id == agent_session_id)
        {
            return Ok(false);
        }
        drop(state);
        let is_live = |session: &Session| {
            session.agent_session_id.as_deref() == Some(agent_session_id)
                && session.status != SessionStatus::Exited
        };
        if self.parts.sessions.list().iter().any(is_live) {
            return Ok(false);
        }
        let mut state = self.state.borrow_mut();
        state
            .resumes_in_flight
            .insert(agent_session_id.to_owned(), None);
        drop(state);
        app.notify_changed(project_id);
        Ok(true)
    }

    /// `settleResume`: the resume started `session_id`, or nothing.
    pub fn settle_resume(
        &self,
        project_id: &str,
        agent_session_id: &str,
        session_id: Option<&str>,
    ) {
        let resuming = self
            .state
            .borrow()
            .resumes_in_flight
            .get(agent_session_id)
            .cloned();
        match resuming {
            None => return,
            Some(Some(_)) if session_id.is_none() => return,
            Some(_) => {}
        }
        let is_reported = |session_id: &str| {
            let is_held = self.state.borrow().held.contains_key(session_id);
            let reported = || self.parts.sessions.get(session_id)?.agent_session_id;
            is_held || reported().as_deref() == Some(agent_session_id)
        };
        let starting = session_id.filter(|id| !is_reported(id) && !self.is_disposed.get());
        let mut state = self.state.borrow_mut();
        match starting {
            Some(session_id) => {
                let session_id = Some(session_id.to_owned());
                state
                    .resumes_in_flight
                    .insert(agent_session_id.to_owned(), session_id);
            }
            None => {
                state.resumes_in_flight.shift_remove(agent_session_id);
            }
        }
        drop(state);
        if session_id.is_none() && !self.is_disposed.get() {
            self.parts.app.notify_changed(project_id);
        }
    }

    fn release_resumes_of(&self, session_id: &str) {
        let mut state = self.state.borrow_mut();
        state
            .resumes_in_flight
            .retain(|_, holder| holder.as_deref() != Some(session_id));
    }

    /// `list`: the project's earlier conversations that can still be resumed. One that is gone loses its row.
    ///
    /// # Errors
    /// When nobody can say whether the agent still has a conversation, or which ones the project's host holds.
    pub async fn list(
        self: &Rc<Self>,
        project_id: &str,
    ) -> Result<Vec<CommandTerminalHistoryEntry>, Failure> {
        let app = &self.parts.app;
        let Some(database) = self.table(project_id) else {
            return Ok(Vec::new());
        };
        app.claim_restore(project_id);
        let live = self.live_conversation_ids(project_id)?;
        let table = self.repository(&database);
        let rows = table
            .delete_unused_except(&live)
            .and_then(|()| table.list_used());
        drop(database);
        let rows = match rows {
            Ok(rows) => rows,
            Err(error) => {
                self.report("history_list", "list", &error.into());
                return Ok(Vec::new());
            }
        };
        let checks: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let (this, row) = (self.clone(), row.clone());
                let is_live = live.contains(&row.agent_session_id);
                async move {
                    let is_available = !is_live && this.available_for_list(&row).await?;
                    Ok::<_, Failure>((index, is_available))
                }
            })
            .collect();
        let mut checks = stream::iter(checks).buffer_unordered(AVAILABILITY_CHECKS_AT_ONCE);
        let mut availability = BTreeMap::new();
        while let Some(checked) = checks.next().await {
            match checked {
                Ok((index, is_available)) => availability.insert(index, is_available),
                Err(error) => {
                    // The others go on, and what they find is remembered.
                    let rest = async move { while checks.next().await.is_some() {} };
                    crate::detach(&*self.parts.background, rest);
                    return Err(error);
                }
            };
        }
        let mut entries = Vec::new();
        for (row, is_available) in rows.into_iter().zip(availability.into_values()) {
            if live.contains(&row.agent_session_id) {
                continue;
            }
            if !is_available {
                self.write_kept(project_id, "drop", |table| {
                    table.delete(&row.agent_session_id)
                });
                app.conversation_ended(project_id, &row.agent_session_id);
                continue;
            }
            let ended_at = match row.ended_at.filter(|ended_at| !ended_at.is_empty()) {
                Some(ended_at) => ended_at,
                None => {
                    let ended_at = row.updated_at;
                    self.write_kept(project_id, "backfill", |table| {
                        table.mark_ended(&row.agent_session_id, Some(&ended_at))
                    });
                    ended_at
                }
            };
            entries.push(CommandTerminalHistoryEntry {
                agent_session_id: row.agent_session_id,
                label: row.label,
                first_prompt: row.first_prompt,
                agent_name: row.agent_name,
                ended_at,
            });
        }
        Ok(entries)
    }

    /// `rename`: whether there was such a conversation, with no terminal on it.
    ///
    /// # Errors
    /// When the table cannot be read or written.
    pub fn rename(
        &self,
        project_id: &str,
        agent_session_id: &str,
        name: Option<&str>,
    ) -> Result<bool, Failure> {
        let Some(database) = self.table_of_idle_row(project_id, agent_session_id)? else {
            return Ok(false);
        };
        let label = normalize_command_terminal_name(name, None, (self.parts.locale)());
        self.repository(&database)
            .set_label(agent_session_id, label.as_deref(), true)?;
        drop(database);
        self.parts.app.notify_changed(project_id);
        Ok(true)
    }

    /// `remove`: whether there was such a conversation, with no terminal on it.
    ///
    /// # Errors
    /// When the table cannot be read or written.
    pub fn remove(&self, project_id: &str, agent_session_id: &str) -> Result<bool, Failure> {
        let Some(database) = self.table_of_idle_row(project_id, agent_session_id)? else {
            return Ok(false);
        };
        self.repository(&database).delete(agent_session_id)?;
        drop(database);
        let mut state = self.state.borrow_mut();
        state.transcript_found_at.remove(agent_session_id);
        drop(state);
        self.parts
            .app
            .conversation_ended(project_id, agent_session_id);
        self.parts.app.notify_changed(project_id);
        Ok(true)
    }

    /// `searchText`
    #[must_use]
    pub fn search_text(
        &self,
        project_id: &str,
        query: &str,
    ) -> LocalBoxFuture<'static, Result<CommandTerminalHistorySearchResult, Failure>> {
        self.parts.app.search_text(project_id, query)
    }

    fn table_of_idle_row(
        &self,
        project_id: &str,
        agent_session_id: &str,
    ) -> Result<Option<Database>, Failure> {
        let Some(database) = self.table(project_id) else {
            return Ok(None);
        };
        if self.repository(&database).get(agent_session_id)?.is_none() {
            return Ok(None);
        }
        let is_live = self
            .live_conversation_ids(project_id)?
            .contains(agent_session_id);
        Ok((!is_live).then_some(database))
    }

    async fn available_for_list(&self, row: &CommandTerminalHistoryRow) -> Result<bool, Failure> {
        let id = &row.agent_session_id;
        let found_at = self.state.borrow().transcript_found_at.get(id).copied();
        let now = || self.parts.timers.now_ms();
        if found_at.is_some_and(|found_at| now() - found_at < AVAILABILITY_RECHECK_MS) {
            return Ok(true);
        }
        let is_available = self.conversation_available(row).await?;
        let mut state = self.state.borrow_mut();
        if is_available {
            state.transcript_found_at.insert(id.clone(), now());
        } else {
            state.transcript_found_at.remove(id);
        }
        Ok(is_available)
    }

    fn live_conversation_ids(&self, project_id: &str) -> Result<HashSet<String>, Failure> {
        let mut live = HashSet::from_iter(self.parts.app.remote_conversation_ids(project_id)?);
        let sessions = self.parts.sessions.list().into_iter();
        let of_project = sessions.filter(|session| {
            session.project_id == project_id && session.status != SessionStatus::Exited
        });
        live.extend(
            of_project
                .filter_map(|session| session.agent_session_id)
                .filter(|id| !id.is_empty()),
        );
        let state = self.state.borrow();
        live.extend(state.resumes_in_flight.keys().cloned());
        let held = state
            .held
            .values()
            .filter(|held| held.project_id == project_id);
        live.extend(held.map(|held| held.agent_session_id.clone()));
        Ok(live)
    }

    /// `conversationAvailable`. A resume asks this, and it always looks.
    #[must_use]
    pub fn conversation_available(
        &self,
        row: &CommandTerminalHistoryRow,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        self.parts.app.conversation_available(row)
    }

    #[must_use]
    pub fn find(
        &self,
        project_id: &str,
        agent_session_id: &str,
    ) -> Option<CommandTerminalHistoryRow> {
        let database = self.table(project_id)?;
        let row = self.repository(&database).get(agent_session_id);
        row.unwrap_or_else(|error| {
            self.report("history_find", "find", &error.into());
            None
        })
    }

    fn on_agent_session_id(&self, report: AgentSessionReport<'_>) {
        let AgentSessionReport {
            session_id,
            project_id,
            agent_session_id,
            ..
        } = report;
        if self.is_disposed.get() {
            return;
        }
        let Some(session) = self.terminal(session_id) else {
            return;
        };
        self.release_resumes_of(session_id);
        let held = self.held(session_id);
        if held.as_ref().map(|held| held.agent_session_id.as_str()) == Some(agent_session_id) {
            return;
        }
        if self.table(project_id).is_none() {
            return;
        }
        let app = &self.parts.app;
        if let Some(held) = held {
            // The original ends it in the table of the project that tells, too.
            self.write(project_id, "end", |table| {
                table.mark_ended(&held.agent_session_id, None)
            });
            app.conversation_ended(project_id, &held.agent_session_id);
        }
        let is_elsewhere = self.read(project_id, "owner", |table| {
            table.is_owned_elsewhere(agent_session_id)
        });
        if is_elsewhere == Some(true) {
            let mut state = self.state.borrow_mut();
            state.held.shift_remove(session_id);
            state.prompt_before_row.remove(session_id);
            state.label_before_row.remove(session_id);
            drop(state);
            app.notify_changed(project_id);
            return;
        }
        self.hold(&session, project_id, agent_session_id);
        app.notify_changed(project_id);
    }

    /// Gives the conversation its row, with what the terminal did before it had one.
    fn hold(&self, session: &Session, project_id: &str, agent_session_id: &str) {
        let session_id = session.id.as_str();
        let label = session.command_terminal_label.clone().flatten();
        let touched = session.has_user_input == Some(true);
        let mut state = self.state.borrow_mut();
        let facts = state
            .restore_facts
            .get(session_id)
            .cloned()
            .unwrap_or_default();
        let renamed = state.label_before_row.remove(session_id);
        let early_prompt = state.prompt_before_row.remove(session_id);
        let conversation = HeldConversation {
            project_id: project_id.to_owned(),
            agent_session_id: agent_session_id.to_owned(),
            touched,
            label: label.clone(),
            named_by_user: session.command_terminal_named_by_user == Some(true),
            prompted: false,
        };
        state.held.insert(session_id.to_owned(), conversation);
        drop(state);
        let sessions = &self.parts.sessions;
        let cli_target = sessions.cli_target(session_id);
        let agent_name = sessions.agent_name(session_id);
        let record = RecordConversationInput {
            agent_session_id: agent_session_id.to_owned(),
            agent_name: agent_name.unwrap_or_else(|| "agent".to_owned()),
            cwd: session.cwd.clone(),
            label,
            touched,
            // `serializeCliTarget`: a session holds its target as it is stored.
            cli_target: cli_target.and_then(|target| serde_json::to_string(&target).ok()),
            slot: session.command_terminal_slot.clone().flatten(),
            task_tag: Some(session.task_id.clone()),
            grid: facts.grid,
            model: facts.model,
            effort: facts.effort,
        };
        self.write(project_id, "record", |table| {
            table.record_conversation(&record)
        });
        if let Some(renamed) = renamed {
            self.write(project_id, "label", |table| {
                table.set_label(agent_session_id, renamed.as_deref(), true)
            });
        }
        if let Some(early_prompt) = early_prompt {
            self.write_first_prompt(session_id, &early_prompt);
        }
    }

    fn on_session_event(&self, session_id: &str, event: &SessionEvent) {
        if self.is_disposed.get() || event.r#type != OrUnknown::Known(EventType::Prompt) {
            return;
        }
        let prompt_text = event.detail.as_deref().unwrap_or_default();
        if js::trim(prompt_text) == PromptReason::PtyActivity.as_str() {
            return;
        }
        let Some(line) = first_prompt_line(prompt_text) else {
            return;
        };
        if let Some(held) = self.held(session_id) {
            if !held.prompted {
                self.write_first_prompt(session_id, &line);
            }
            return;
        }
        if self.terminal(session_id).is_some() {
            let mut state = self.state.borrow_mut();
            state
                .prompt_before_row
                .entry(session_id.to_owned())
                .or_insert(line);
        }
    }

    fn write_first_prompt(&self, session_id: &str, line: &str) {
        let mut state = self.state.borrow_mut();
        let Some(held) = state.held.get_mut(session_id) else {
            return;
        };
        held.prompted = true;
        let held = held.clone();
        drop(state);
        self.write(&held.project_id, "first-prompt", |table| {
            table.set_first_prompt(&held.agent_session_id, line)
        });
    }

    fn on_session_changed(&self, session_id: &str, session: &Session) {
        if self.is_disposed.get() {
            return;
        }
        let live_label = session.command_terminal_label.clone().flatten();
        let is_named_by_user = session.command_terminal_named_by_user == Some(true);
        let Some(held) = self.held(session_id) else {
            if is_named_by_user && is_command_terminal_session(session) {
                let mut state = self.state.borrow_mut();
                state
                    .label_before_row
                    .insert(session_id.to_owned(), live_label);
            }
            return;
        };
        let is_first_touch = session.has_user_input == Some(true) && !held.touched;
        let is_renamed = live_label != held.label || is_named_by_user != held.named_by_user;
        if !(is_first_touch || is_renamed) || self.table(&held.project_id).is_none() {
            return;
        }
        let mut state = self.state.borrow_mut();
        if let Some(now_held) = state.held.get_mut(session_id) {
            now_held.touched |= is_first_touch;
            now_held.label.clone_from(&live_label);
            now_held.named_by_user = is_named_by_user;
        }
        drop(state);
        if is_first_touch {
            self.write(&held.project_id, "touch", |table| {
                table.mark_touched(&held.agent_session_id)
            });
        }
        if is_renamed {
            self.write(&held.project_id, "label", |table| {
                table.set_label(
                    &held.agent_session_id,
                    live_label.as_deref(),
                    is_named_by_user,
                )
            });
        }
    }

    fn on_session_removed(&self, session_id: &str) {
        self.release_resumes_of(session_id);
        let mut state = self.state.borrow_mut();
        state.prompt_before_row.remove(session_id);
        state.label_before_row.remove(session_id);
        state.restore_facts.remove(session_id);
        state.reported_model.remove(session_id);
        state.picked_model.remove(session_id);
        let held = state.held.shift_remove(session_id);
        drop(state);
        let Some(held) = held.filter(|_| !self.is_disposed.get()) else {
            return;
        };
        if self.table(&held.project_id).is_none() {
            return;
        }
        self.write(&held.project_id, "end", |table| {
            table.mark_ended(&held.agent_session_id, None)
        });
        let app = &self.parts.app;
        app.conversation_ended(&held.project_id, &held.agent_session_id);
        app.notify_changed(&held.project_id);
    }
}

impl fmt::Debug for CommandTerminalHistoryParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalHistoryParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for CommandTerminalHistory {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CommandTerminalHistory")
            .finish_non_exhaustive()
    }
}
