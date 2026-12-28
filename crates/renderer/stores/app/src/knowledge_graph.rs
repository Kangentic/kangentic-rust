//! The map of a project's conversations, and the chat about it: `knowledge-graph-store.ts`.
//!
//! The original subscribes to four pushes while the graph is open. Here the window passes every push on,
//! and they do nothing while the graph is closed.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared as SharedWork};
use indexmap::IndexSet;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    KnowledgeGraphAnswerContext, KnowledgeGraphAnswerHistoryTurn, KnowledgeGraphAnswerPrewarm,
    KnowledgeGraphAnswerResult, KnowledgeGraphAnswerStreamPush, KnowledgeGraphBuildProgress,
    KnowledgeGraphBuildProgressStage, KnowledgeGraphCoverageSummary, KnowledgeGraphIndexSummary,
    KnowledgeGraphProjectSummary, KnowledgeGraphProjection, KnowledgeGraphRelatedTask,
    KnowledgeGraphSnapshotWire, Number,
};
use serde::Serialize;

use crate::handle::{Latest, handle, state};
use crate::ids::IdWindow;
use crate::window::{Answer, parse_error};
use crate::{ById, Rows, Running, Shared};

/// What the graph needs besides [`IdWindow`]. Each is `knowledgeGraph.<name>` of the main process.
pub trait KnowledgeGraphWindow: IdWindow {
    /// `graphSnapshot`. With the key of the map that is held, an unchanged map is not sent again.
    fn graph_snapshot(
        &self,
        project_id: Option<&str>,
        known_key: Option<&str>,
    ) -> Answer<Option<KnowledgeGraphSnapshotWire>>;
    /// `refreshGraph`: builds the map again. The answer is how far its first build is, when one runs.
    fn refresh_graph(&self, project_id: &str) -> Answer<Option<KnowledgeGraphBuildProgress>>;
    /// `graphProjects`
    fn graph_projects(&self) -> Answer<Vec<KnowledgeGraphProjectSummary>>;
    /// `answerFromGraph`
    fn answer_from_graph(
        &self,
        question: &str,
        project_id: Option<&str>,
        granularity: Option<&str>,
        request_id: &str,
        context: &KnowledgeGraphAnswerContext,
    ) -> Answer<KnowledgeGraphAnswerResult>;
    /// `prewarm`: starts the agent a question will go to.
    fn prewarm_answer(&self, chat: &KnowledgeGraphAnswerPrewarm);
    /// `endChat`
    fn end_answer_chat(&self, chat_id: &str);
}

/// What the graph shows of a project. The original's `KnowledgeGraphSnapshot`, with a map that stays the same
/// map while it did not change.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphSnapshot {
    pub project_id: String,
    /// `None` until the first build is over.
    pub projection: Option<Shared<KnowledgeGraphProjection>>,
    pub coverage: KnowledgeGraphCoverageSummary,
    pub index: KnowledgeGraphIndexSummary,
    pub building: bool,
    /// How far the first build is.
    pub build_progress: Option<KnowledgeGraphBuildProgress>,
    /// Whether the index went on since the map was built.
    pub stale: bool,
    pub semantic_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection_key: Option<Option<String>>,
}

type Held = Option<Shared<GraphSnapshot>>;

/// How far a question is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatTurnStatus {
    Finding,
    Answering,
    Done,
    Failed,
}

/// What the agent looked for, and what it found.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSearch {
    pub query: String,
    pub doc_keys: Vec<String>,
}

/// A question and its answer.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatTurn {
    pub id: String,
    pub question: String,
    pub status: ChatTurnStatus,
    pub related: Option<Vec<KnowledgeGraphRelatedTask>>,
    pub handed_count: Number,
    pub searches: Vec<ChatSearch>,
    pub text: String,
    pub rows: Vec<KnowledgeGraphRelatedTask>,
    /// Why it failed.
    pub reason: Option<String>,
}

impl ChatTurn {
    fn is_in_flight(&self) -> bool {
        matches!(
            self.status,
            ChatTurnStatus::Finding | ChatTurnStatus::Answering
        )
    }
}

/// How the map is filtered while a question is asked.
#[derive(Debug, Clone, Default)]
pub struct AskOptions {
    pub granularity: Option<String>,
    /// The conversations inside the filters. `None` when nothing is filtered.
    pub scope_doc_keys: Option<Vec<String>>,
}

state! {
    /// The Knowledge Graph.
    KnowledgeGraphState,
    /// The parts of [`KnowledgeGraphState`].
    KnowledgeGraphField {
        graph_open: bool = GraphOpen "graphOpen",
        snapshot: Held = Snapshot "snapshot",
        project_id: Option<String> = ProjectId "projectId",
        /// The projects the graph can show.
        projects: Shared<Vec<KnowledgeGraphProjectSummary>> = Projects "projects",
        /// The projects shown together. `None` when only the open one is.
        scope_project_ids: Option<Shared<Vec<String>>> = ScopeProjectIds "scopeProjectIds",
        /// What each of those shows. A project whose first read failed holds `None`.
        scope_snapshots: ById<Held> = ScopeSnapshots "scopeSnapshots",
        /// Whether the graph shows the project whose board shows, and not one it was opened on.
        follows_current_project: bool = FollowsCurrentProject "followsCurrentProject" or true,
        loading: bool = Loading "loading",
        loaded: bool = Loaded "loaded",
        thread: Rows<ChatTurn> = Thread "thread",
        focused_turn_id: Option<String> = FocusedTurnId "focusedTurnId",
        draft_question: String = DraftQuestion "draftQuestion",
        follow_up_draft: String = FollowUpDraft "followUpDraft",
        /// A question from outside the graph, for the graph to ask once it shows.
        queued_question: Option<String> = QueuedQuestion "queuedQuestion",
    }
}

impl KnowledgeGraphState {
    fn has_turn(&self, turn_id: &str) -> bool {
        self.thread.iter().any(|turn| turn.id == turn_id)
    }

    fn has_turn_in_flight(&self) -> bool {
        self.thread.iter().any(|turn| turn.is_in_flight())
    }

    fn scope_has(&self, project_id: &str) -> bool {
        self.scope_project_ids
            .as_ref()
            .is_some_and(|ids| ids.iter().any(|id| id == project_id))
    }

    fn scoped(&self, project_id: &str) -> Held {
        self.scope_snapshots.get(project_id).cloned().flatten()
    }

    fn put_scoped(&mut self, project_id: &str, snapshot: Held) {
        self.scope_snapshots.change(|snapshots| {
            snapshots.insert(project_id.to_owned(), snapshot);
        });
    }

    /// A read never steps back over the progress a push brought while it was under way.
    fn with_live_progress(&self, next: Held) -> Held {
        let next = next?;
        let next = with_held_progress(next, self.snapshot.as_ref());
        let scoped = self.scoped(&next.project_id);
        Some(with_held_progress(next, scoped.as_ref()))
    }
}

/// What an answer says about the map.
enum FromWire {
    Snapshot(Held),
    /// The map did not change, and the one it means is not here.
    NotHeld,
}

fn snapshot_from_wire(
    wire: Option<KnowledgeGraphSnapshotWire>,
    held: Option<&Shared<GraphSnapshot>>,
) -> Result<FromWire, serde_json::Error> {
    let Some(wire) = wire else {
        return Ok(FromWire::Snapshot(None));
    };
    let unchanged = wire.projection_unchanged == Some(true);
    let projection = match (wire.projection, wire.projection_json) {
        (Some(projection), None) if !unchanged => projection.map(Shared::new),
        _ if unchanged => match held {
            Some(held) if held.projection_key == wire.projection_key => held.projection.clone(),
            _ => return Ok(FromWire::NotHeld),
        },
        (_, Some(text)) => serde_json::from_str(&text)?,
        (_, None) => None,
    };
    Ok(FromWire::Snapshot(Some(Shared::new(GraphSnapshot {
        project_id: wire.project_id,
        projection,
        coverage: wire.coverage,
        index: wire.index,
        building: wire.building,
        build_progress: wire.build_progress,
        stale: wire.stale,
        semantic_available: wire.semantic_available,
        projection_key: wire.projection_key,
    }))))
}

/// The further of two figures of a first build. A newer pass wins even when it is not as far.
fn newer_progress(
    held: Option<KnowledgeGraphBuildProgress>,
    incoming: Option<KnowledgeGraphBuildProgress>,
) -> Option<KnowledgeGraphBuildProgress> {
    let (Some(held), Some(incoming)) = (held, incoming) else {
        return incoming;
    };
    let place = |progress: KnowledgeGraphBuildProgress| {
        let stage = match progress.stage {
            KnowledgeGraphBuildProgressStage::Reading => 0,
            KnowledgeGraphBuildProgressStage::Placing => 1,
            KnowledgeGraphBuildProgressStage::Naming => 2,
        };
        (progress.pass, progress.percent, stage)
    };
    Some(if place(incoming) >= place(held) {
        incoming
    } else {
        held
    })
}

/// Whether this is the project, and its first map is not there yet.
fn holds_first_build(snapshot: &GraphSnapshot, project_id: &str) -> bool {
    snapshot.project_id == project_id && snapshot.projection.is_none()
}

fn with_held_progress(
    next: Shared<GraphSnapshot>,
    held: Option<&Shared<GraphSnapshot>>,
) -> Shared<GraphSnapshot> {
    let Some(held) = held.filter(|held| holds_first_build(held, &next.project_id)) else {
        return next;
    };
    if next.projection.is_some() {
        return next;
    }
    let progress = newer_progress(held.build_progress, next.build_progress);
    if progress == next.build_progress {
        next
    } else {
        next.with(|next| next.build_progress = progress)
    }
}

fn with_pushed_progress(
    held: &Shared<GraphSnapshot>,
    project_id: &str,
    progress: KnowledgeGraphBuildProgress,
) -> Shared<GraphSnapshot> {
    if !holds_first_build(held, project_id) {
        return held.clone();
    }
    let progress = newer_progress(held.build_progress, Some(progress));
    if held.building && progress == held.build_progress {
        return held.clone();
    }
    held.with(|held| {
        held.building = true;
        held.build_progress = progress;
    })
}

fn needs_first_build(snapshot: &GraphSnapshot) -> bool {
    !snapshot.building && snapshot.projection.is_none() && snapshot.semantic_available
}

/// The turns that were answered, as a follow-up question carries them.
fn history_of(thread: &[Shared<ChatTurn>]) -> Vec<KnowledgeGraphAnswerHistoryTurn> {
    thread
        .iter()
        .filter(|turn| turn.status == ChatTurnStatus::Done)
        .map(|turn| KnowledgeGraphAnswerHistoryTurn {
            question: turn.question.clone(),
            answer: turn.text.clone(),
            task_keys: turn.rows.iter().map(|row| row.key.clone()).collect(),
        })
        .collect()
}

type Fetch = SharedWork<LocalBoxFuture<'static, ()>>;

/// A read asked for while another was under way.
struct PendingRead {
    project_id: Option<String>,
    from_push: bool,
}

/// What the graph remembers besides its state.
#[derive(Default)]
struct Memory {
    in_flight: RefCell<Option<Fetch>>,
    fetches: Latest,
    pending_read: RefCell<Option<PendingRead>>,
    /// Whether pushes count.
    attached: Cell<bool>,
    /// The turn whose answer is being written.
    active_request: RefCell<Option<String>>,
    chat: RefCell<Option<String>>,
    scope_reads: RefCell<HashSet<String>>,
    scope_reads_pending: RefCell<HashSet<String>>,
    /// The projects whose map this window asked to build. Only those go on building from a push.
    rebuilds_asked: RefCell<HashSet<String>>,
    closes: Cell<u64>,
}

handle! {
    /// The Knowledge Graph.
    KnowledgeGraph: KnowledgeGraphState, KnowledgeGraphField, KnowledgeGraphWindow, Memory
}

impl KnowledgeGraph {
    /// Opens the graph on a project. With `None` it follows the project whose board shows.
    pub fn open(&self, project_id: Option<&str>) {
        let state = self.get();
        if state.graph_open {
            return;
        }
        let switches = project_id.is_some()
            && state.project_id.is_some()
            && project_id != state.project_id.as_deref();
        if switches {
            if !state.thread.is_empty() {
                self.end_chat();
            }
            // A read for the project before does not count any more.
            self.0.memory.fetches.next();
            self.set(|state| {
                state.project_id = project_id.map(str::to_owned);
                state.snapshot = None;
                state.loaded = false;
            });
        }
        self.set(|state| {
            state.graph_open = true;
            state.follows_current_project = project_id.is_none();
        });
        self.attach();
        drop(self.load_snapshot(project_id));
        drop(self.load_projects());
        let chat_id = self.chat_id();
        let state = self.get();
        if !state.has_turn_in_flight() {
            self.window().prewarm_answer(&KnowledgeGraphAnswerPrewarm {
                chat_id,
                project_id: project_id
                    .map(str::to_owned)
                    .or_else(|| state.project_id.clone()),
            });
        }
    }

    /// Closes the graph. An answer that is being written goes on, and its chat ends with it.
    pub fn close(&self) {
        self.set(|state| {
            state.graph_open = false;
            state.scope_project_ids = None;
            state.scope_snapshots = ById::default();
        });
        let memory = &self.0.memory;
        memory.closes.set(memory.closes.get() + 1);
        memory.rebuilds_asked.borrow_mut().clear();
        self.detach();
        if !self.get().has_turn_in_flight() {
            self.end_known_chat();
        }
    }

    pub fn toggle(&self, project_id: Option<&str>) {
        if self.get().graph_open {
            self.close();
        } else {
            self.open(project_id);
        }
    }

    /// Lets the pushes count.
    pub fn attach(&self) {
        self.0.memory.attached.set(true);
    }

    pub fn detach(&self) {
        self.0.memory.attached.set(false);
    }

    /// The chat's id, a new one when there is none.
    fn chat_id(&self) -> String {
        let mut chat = self.0.memory.chat.borrow_mut();
        chat.get_or_insert_with(|| self.window().new_id()).clone()
    }

    fn end_known_chat(&self) {
        let chat = self.0.memory.chat.borrow().clone();
        if let Some(chat_id) = chat {
            self.window().end_answer_chat(&chat_id);
        }
    }

    /// Opens the graph with a question for it to ask.
    pub fn ask_in_graph(&self, question: &str, project_id: Option<&str>) {
        let question = js::trim(question);
        if question.is_empty() {
            return;
        }
        self.set(|state| {
            state.queued_question = Some(question.to_owned());
            question.clone_into(&mut state.draft_question);
        });
        self.open(project_id);
    }

    pub fn take_queued_question(&self) -> Option<String> {
        let question = self.get().queued_question.clone();
        self.set(|state| state.queued_question = None);
        question
    }

    /// Asks a question. Nothing happens while another is being answered.
    pub fn ask_question(&self, question: &str, options: AskOptions) -> Running<()> {
        let question = js::trim(question);
        let state = self.get();
        if question.is_empty() || state.has_turn_in_flight() {
            return self.start(async {});
        }
        let turn = self.new_turn(question);
        self.set(|state| {
            state.thread.change(|thread| thread.push(turn.clone()));
            state.focused_turn_id = None;
            state.draft_question.clear();
        });
        self.run_turn(turn, history_of(&state.thread), options)
    }

    /// Asks a question of the chat again, in its place.
    pub fn retry_turn(&self, turn_id: &str, options: AskOptions) -> Running<()> {
        let state = self.get();
        let place = state.thread.iter().position(|turn| turn.id == turn_id);
        let Some(place) = place.filter(|_| !state.has_turn_in_flight()) else {
            return self.start(async {});
        };
        let turn = self.new_turn(&state.thread[place].question);
        self.set(|state| {
            state.thread.change(|thread| thread[place] = turn.clone());
            state.focused_turn_id = None;
        });
        self.run_turn(turn, history_of(&state.thread[..place]), options)
    }

    fn new_turn(&self, question: &str) -> Shared<ChatTurn> {
        Shared::new(ChatTurn {
            id: self.window().new_id(),
            question: question.to_owned(),
            status: ChatTurnStatus::Finding,
            related: None,
            handed_count: 0.into(),
            searches: Vec::new(),
            text: String::new(),
            rows: Vec::new(),
            reason: None,
        })
    }

    fn run_turn(
        &self,
        turn: Shared<ChatTurn>,
        history: Vec<KnowledgeGraphAnswerHistoryTurn>,
        options: AskOptions,
    ) -> Running<()> {
        self.0.memory.active_request.replace(Some(turn.id.clone()));
        let state = self.get();
        let context = KnowledgeGraphAnswerContext {
            chat_id: Some(self.chat_id()),
            history: Some(history),
            scope_doc_keys: Some(options.scope_doc_keys),
            project_ids: state.scope_project_ids.as_ref().map(|ids| ids.to_vec()),
        };
        let answer = self.window().answer_from_graph(
            &turn.question,
            state.project_id.as_deref(),
            options.granularity.as_deref(),
            &turn.id,
            &context,
        );
        let this = self.clone();
        self.start(async move {
            let answer = answer.await;
            if this.get().has_turn(&turn.id) {
                this.update_turn(&turn.id, |turn| match answer {
                    Ok(KnowledgeGraphAnswerResult::Ok {
                        answer,
                        rows,
                        related,
                        handed_count,
                        ..
                    }) => {
                        turn.status = ChatTurnStatus::Done;
                        turn.text = answer;
                        turn.rows = rows;
                        turn.related = Some(related);
                        turn.handed_count = handed_count;
                    }
                    Ok(KnowledgeGraphAnswerResult::Failed { reason, .. }) => {
                        turn.status = ChatTurnStatus::Failed;
                        turn.reason = Some(reason);
                    }
                    Err(error) => {
                        turn.status = ChatTurnStatus::Failed;
                        turn.reason = Some(rejection_message(&error).to_owned());
                    }
                });
            }
            let active = &this.0.memory.active_request;
            active.borrow_mut().take_if(|request| *request == turn.id);
            if !this.get().graph_open {
                this.end_known_chat();
            }
        })
    }

    fn update_turn(&self, turn_id: &str, change: impl FnOnce(&mut ChatTurn)) {
        self.set(|state| {
            state.thread.change(|thread| {
                if let Some(turn) = thread.iter_mut().find(|turn| turn.id == turn_id) {
                    turn.change(change);
                }
            });
        });
    }

    /// Starts an empty chat.
    pub fn end_chat(&self) {
        self.0.memory.active_request.replace(None);
        self.end_known_chat();
        self.0.memory.chat.replace(None);
        let chat_id = self.chat_id();
        self.set(|state| {
            state.thread = Rows::default();
            state.focused_turn_id = None;
            state.follow_up_draft.clear();
        });
        let state = self.get();
        if state.graph_open {
            self.window().prewarm_answer(&KnowledgeGraphAnswerPrewarm {
                chat_id,
                project_id: state.project_id.clone(),
            });
        }
    }

    /// Reads which projects the graph can show. The list before stays when that fails.
    pub fn load_projects(&self) -> Running<()> {
        let projects = self.window().graph_projects();
        let this = self.clone();
        self.start(async move {
            if let Ok(projects) = projects.await {
                this.set(|state| state.projects = projects.into());
            }
        })
    }

    /// Shows these projects together. The open project alone, or `None`, is no scope.
    pub fn set_scope(&self, project_ids: Option<&[String]>) {
        let before = self.get();
        let open = before.project_id.as_deref();
        let unique: Option<IndexSet<&String>> = project_ids.map(|ids| ids.iter().collect());
        let scope: Option<Vec<String>> = unique
            .map(|ids| ids.into_iter().cloned().collect())
            .filter(|ids: &Vec<String>| !(ids.len() == 1 && Some(ids[0].as_str()) == open));
        let Some(scope) = scope else {
            self.set(|state| state.scope_project_ids = None);
            return;
        };
        self.set(|state| {
            if let Some(open) = open
                && before.snapshot.is_some()
                && scope.iter().any(|id| id == open)
                // While it was out of the scope, its reads changed only the open snapshot.
                && !(before.scope_snapshots.contains_key(open) && before.scope_has(open))
            {
                state.put_scoped(open, before.snapshot.clone());
            }
            state.scope_project_ids = Some(scope.clone().into());
        });
        let held = self.get().scope_snapshots.clone();
        for id in &scope {
            let came_back = !before.scope_has(id) && Some(id.as_str()) != open;
            if came_back || !held.contains_key(id) {
                drop(self.load_scope_snapshot(id));
            }
        }
    }

    /// Reads what a project of the scope shows.
    pub fn load_scope_snapshot(&self, project_id: &str) -> Running<()> {
        self.fetch_scope_snapshot(project_id, false)
    }

    fn fetch_scope_snapshot(&self, project_id: &str, from_push: bool) -> Running<()> {
        let project_id = project_id.to_owned();
        let memory = &self.0.memory;
        if !memory.scope_reads.borrow_mut().insert(project_id.clone()) {
            memory.scope_reads_pending.borrow_mut().insert(project_id);
            return self.start(async {});
        }
        let this = self.clone();
        self.start(async move {
            if let Err(error) = this.take_scope_snapshot(&project_id, from_push).await {
                this.window()
                    .report_failure("knowledge_graph", "scope_snapshot", &error);
                this.set(|state| {
                    if state.scope_has(&project_id)
                        && !state.scope_snapshots.contains_key(&project_id)
                    {
                        state.put_scoped(&project_id, None);
                    }
                });
            }
            let memory = &this.0.memory;
            memory.scope_reads.borrow_mut().remove(&project_id);
            let again = memory.scope_reads_pending.borrow_mut().remove(&project_id);
            if again {
                drop(this.fetch_scope_snapshot(&project_id, true));
            }
        })
    }

    async fn take_scope_snapshot(
        &self,
        project_id: &str,
        from_push: bool,
    ) -> Result<(), CaughtError> {
        let state = self.get();
        let own = state
            .snapshot
            .clone()
            .filter(|own| own.project_id == project_id);
        let held = state.scoped(project_id).or(own);
        let mut snapshot = self.read_snapshot(Some(project_id), held).await?;
        if !self.get().scope_has(project_id) {
            return Ok(());
        }
        let build = snapshot.clone().filter(|read| {
            needs_first_build(read) && (!from_push || self.asked_rebuild(project_id))
        });
        let first_build = build.is_some();
        if let Some(read) = build {
            snapshot = Some(self.start_first_build(project_id, read).await);
            if !self.get().scope_has(project_id) {
                return Ok(());
            }
        }
        self.set(|state| {
            let shown = state.with_live_progress(snapshot.clone());
            state.put_scoped(project_id, shown);
        });
        if !first_build {
            self.rebuild_if_stale(project_id, snapshot.as_deref(), from_push);
        }
        Ok(())
    }

    /// Reads what a project shows, or the project whose board shows. Asked for while a read is under way, one
    /// more follows that, and this ends with it.
    pub fn load_snapshot(&self, project_id: Option<&str>) -> Running<()> {
        self.fetch_snapshot(project_id.map(str::to_owned), false)
    }

    fn fetch_snapshot(&self, project_id: Option<String>, from_push: bool) -> Running<()> {
        let memory = &self.0.memory;
        let under_way = memory.in_flight.borrow().clone();
        if let Some(fetch) = under_way {
            {
                let mut pending = memory.pending_read.borrow_mut();
                // What a person asked for is not lost to a push.
                if !from_push || pending.as_ref().is_none_or(|pending| pending.from_push) {
                    *pending = Some(PendingRead {
                        project_id,
                        from_push,
                    });
                }
            }
            // The read under way can end inside `start`, when its answer is here already. It takes what is
            // pending then, so nothing is borrowed any more.
            let this = self.clone();
            return self.start(async move {
                fetch.await;
                let next = this.0.memory.in_flight.borrow().clone();
                if let Some(next) = next {
                    next.await;
                }
            });
        }
        let this = self.clone();
        let fetch = async move {
            let memory = &this.0.memory;
            let project_id = project_id.or_else(|| this.get().project_id.clone());
            let call = memory.fetches.next();
            this.set(|state| state.loading = true);
            if let Err(error) = this.take_snapshot(call, project_id, from_push).await {
                this.window()
                    .report_failure("knowledge_graph", "snapshot", &error);
                if memory.fetches.is(call) {
                    this.set(|state| {
                        state.loading = false;
                        state.loaded = true;
                    });
                }
            }
            memory.in_flight.replace(None);
            let next = memory.pending_read.take();
            if let Some(next) = next {
                drop(this.fetch_snapshot(next.project_id, next.from_push));
            }
        };
        let fetch = fetch.boxed_local().shared();
        memory.in_flight.replace(Some(fetch.clone()));
        self.start(fetch)
    }

    async fn take_snapshot(
        &self,
        call: u64,
        project_id: Option<String>,
        from_push: bool,
    ) -> Result<(), CaughtError> {
        let memory = &self.0.memory;
        let closes = memory.closes.get();
        let state = self.get();
        let own = state.snapshot.clone();
        let held = match &project_id {
            Some(id) if own.as_ref().is_none_or(|own| own.project_id != *id) => state.scoped(id),
            _ => own,
        };
        let mut snapshot = self.read_snapshot(project_id.as_deref(), held).await?;
        if !memory.fetches.is(call) {
            return Ok(());
        }
        let next = snapshot
            .as_ref()
            .map(|read| read.project_id.clone())
            .or(project_id);
        let from_push_only = from_push && next == self.get().project_id;
        let build = next.as_deref().zip(snapshot.clone()).filter(|(id, read)| {
            memory.closes.get() == closes
                && needs_first_build(read)
                && (!from_push_only || self.asked_rebuild(id))
        });
        let first_build = build.is_some();
        if let Some((id, read)) = build {
            snapshot = Some(self.start_first_build(id, read).await);
            if !memory.fetches.is(call) {
                return Ok(());
            }
        }
        let before = self.get();
        let switched = next != before.project_id;
        self.set(|state| {
            let shown = state.with_live_progress(snapshot.clone());
            if let Some(id) = &next
                && shown.is_some()
                && state.scope_has(id)
            {
                state.put_scoped(id, shown.clone());
            }
            state.snapshot = shown;
            state.project_id.clone_from(&next);
            state.loading = false;
            state.loaded = true;
        });
        if switched && before.project_id.is_some() && !before.thread.is_empty() {
            self.end_chat();
        }
        if let Some(id) = &next
            && !first_build
            && memory.closes.get() == closes
        {
            self.rebuild_if_stale(id, snapshot.as_deref(), from_push && !switched);
        }
        Ok(())
    }

    async fn read_snapshot(
        &self,
        project_id: Option<&str>,
        held: Held,
    ) -> Result<Held, CaughtError> {
        let key = held
            .as_ref()
            .and_then(|held| held.projection_key.clone().flatten());
        let wire = self
            .window()
            .graph_snapshot(project_id, key.as_deref())
            .await?;
        if let FromWire::Snapshot(snapshot) =
            snapshot_from_wire(wire, held.as_ref()).map_err(|error| parse_error(&error))?
        {
            return Ok(snapshot);
        }
        let wire = self.window().graph_snapshot(project_id, None).await?;
        Ok(
            match snapshot_from_wire(wire, None).map_err(|error| parse_error(&error))? {
                FromWire::Snapshot(snapshot) => snapshot,
                FromWire::NotHeld => None,
            },
        )
    }

    fn asked_rebuild(&self, project_id: &str) -> bool {
        self.0.memory.rebuilds_asked.borrow().contains(project_id)
    }

    fn ask_rebuild(&self, project_id: &str) -> Answer<Option<KnowledgeGraphBuildProgress>> {
        let asked = &self.0.memory.rebuilds_asked;
        asked.borrow_mut().insert(project_id.to_owned());
        self.window().refresh_graph(project_id)
    }

    /// Asks for the first map. What was read stays as it is when none is being built.
    async fn start_first_build(
        &self,
        project_id: &str,
        snapshot: Shared<GraphSnapshot>,
    ) -> Shared<GraphSnapshot> {
        match self.ask_rebuild(project_id).await {
            Ok(Some(progress)) => snapshot.with(|snapshot| {
                snapshot.building = true;
                snapshot.build_progress = Some(progress);
            }),
            _ => snapshot,
        }
    }

    fn rebuild_if_stale(
        &self,
        project_id: &str,
        snapshot: Option<&GraphSnapshot>,
        from_push: bool,
    ) {
        let Some(snapshot) = snapshot.filter(|snapshot| !snapshot.building) else {
            return;
        };
        if !snapshot.stale && snapshot.projection.is_some() {
            self.0.memory.rebuilds_asked.borrow_mut().remove(project_id);
            return;
        }
        if !from_push || self.asked_rebuild(project_id) {
            drop(self.ask_rebuild(project_id));
        }
    }

    /// `config.onChanged`: the settings that shape the map may have changed.
    pub fn apply_config_changed(&self) {
        let state = self.get();
        if !self.0.memory.attached.get() || !state.graph_open {
            return;
        }
        let project_id = state.project_id.as_deref();
        drop(self.load_snapshot(project_id.filter(|_| !state.follows_current_project)));
        for id in state.scope_project_ids.iter().flat_map(|ids| ids.iter()) {
            if Some(id.as_str()) != project_id {
                drop(self.load_scope_snapshot(id));
            }
        }
    }

    /// `knowledgeGraph.onAnswerStream`: a part of the answer that is being written.
    pub fn apply_answer_stream(&self, event: KnowledgeGraphAnswerStreamPush) {
        let active = self.0.memory.active_request.borrow().clone();
        let Some(active) = active.filter(|_| self.0.memory.attached.get()) else {
            return;
        };
        match event {
            KnowledgeGraphAnswerStreamPush::Set {
                related,
                handed_count,
                request_id,
            } if request_id == active => self.update_turn(&active, |turn| {
                turn.status = ChatTurnStatus::Answering;
                turn.related = Some(related);
                turn.handed_count = handed_count;
            }),
            KnowledgeGraphAnswerStreamPush::Search {
                query,
                doc_keys,
                request_id,
            } if request_id == active => {
                self.update_turn(&active, |turn| {
                    turn.searches.push(ChatSearch { query, doc_keys })
                });
            }
            KnowledgeGraphAnswerStreamPush::Text { text, request_id } if request_id == active => {
                self.update_turn(&active, |turn| {
                    turn.status = ChatTurnStatus::Answering;
                    turn.text.push_str(&text);
                });
            }
            _ => {}
        }
    }

    /// `knowledgeGraph.onGraphBuildProgress`: how far the first map of a project is.
    pub fn apply_build_progress(&self, project_id: &str, progress: KnowledgeGraphBuildProgress) {
        if !self.0.memory.attached.get() {
            return;
        }
        self.set(|state| {
            if let Some(held) = &state.snapshot {
                state.snapshot = Some(with_pushed_progress(held, project_id, progress));
            }
            if let Some(held) = state.scoped(project_id) {
                let next = with_pushed_progress(&held, project_id, progress);
                if next != held {
                    state.put_scoped(project_id, Some(next));
                }
            }
        });
    }

    /// `knowledgeGraph.onGraphChanged`: a project has a new map.
    pub fn apply_graph_changed(&self, project_id: &str) {
        if !self.0.memory.attached.get() {
            return;
        }
        let state = self.get();
        let is_open = state.project_id.as_deref() == Some(project_id);
        if state.scope_has(project_id) && !is_open {
            drop(self.fetch_scope_snapshot(project_id, true));
        }
        if state.follows_current_project {
            drop(self.fetch_snapshot(None, true));
        } else if is_open {
            drop(self.fetch_snapshot(Some(project_id.to_owned()), true));
        }
    }
}
