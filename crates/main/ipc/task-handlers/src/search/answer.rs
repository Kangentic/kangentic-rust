//! A question to the Knowledge Graph: the work it is about is found and shown, and then an agent answers.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use kangentic_agent_common::agent::cli::cli_print::run_cli_for_chat;
use kangentic_agent_common::agent::prompt::answer_session::stdin_json_session::AnswerSessionFailure;
use kangentic_agent_common::agent::prompt::answer_session::{AnswerStreamEvent, OnAnswerEvent};
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_i18n::t;
use kangentic_retrieval_index::answer::answer_prompt::{
    AnswerHistoryTurn, AnswerPromptContext, CodePromptPassage, PromptProjects, RelatedPromptTask,
    build_answer_prompt, build_follow_up_prompt, parse_answer_refs,
};
use kangentic_retrieval_index::answer::answer_run::AnswerRun;
use kangentic_retrieval_index::answer::answer_session_pool::{
    PooledAnswerSession, PrimedAnswerChat,
};
use kangentic_retrieval_index::answer::answer_tasks::{
    AnswerTaskRow, AnswerTaskTable, ref_prefix_for, task_ref,
};
use kangentic_retrieval_index::search::query_text::{
    PASSAGES_SHOWN, UNTITLED_CONVERSATION, estimate_tokens, passage_key, related_query_texts,
};
use kangentic_retrieval_index::search::query_vectors::embed_query_texts;
use kangentic_retrieval_index::search::related_work::{ProjectRelatedWork, ProjectRelatedWorkTask};
use kangentic_retrieval_index::search::retrieval_queries::INDEX_RESTARTING;
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, call};
use kangentic_shared_content::retrieval::answer_agent::{code_index_on, task_summaries_on};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AnswerSetupGap, Is, KnowledgeGraphAnswerContext, KnowledgeGraphAnswerHistoryTurn,
    KnowledgeGraphAnswerResult, KnowledgeGraphAnswerStreamPush, KnowledgeGraphGranularity,
    KnowledgeGraphRelatedTask, KnowledgeGraphRelatedTaskPassage, Number, Project,
};

use super::requests::{AskedProject, NodeInScope, PrepareAnswer, PreparedAnswer, PreparedStatus};
use super::{AnswerSessions, Answerers, AskError, GraphWindows, SearchMessages, is_caller_segment};
use crate::app::filled;
use kangentic_agent_mcp_http::request::caller_url::ANSWER_CALLER_PREFIX;
use kangentic_agent_mcp_http::tools::answer_searches::{ANSWER_SEARCH_BUDGET, search_doc_keys};

/// How many earlier questions go along.
const HISTORY_TURNS: usize = 3;
/// How long a question waits for its vectors before the search goes on with its words alone.
const RELATED_EMBED_WAIT_MS: u64 = 5_000;
/// How long the worker has. A question across projects takes longer than a person would wait for a list.
const ANSWER_PREPARE_TIMEOUT: Duration = Duration::from_secs(30);

/// The arguments of `IPC.KNOWLEDGE_GRAPH_ANSWER`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnswerQuestion {
    pub question: String,
    /// The open project when there is none.
    pub project_id: Option<String>,
    /// How finely the map is cut that the user looks at.
    pub granularity: Option<KnowledgeGraphGranularity>,
    /// Goes with each piece of the answer, so that a window can tell the questions apart.
    pub request_id: String,
    pub context: KnowledgeGraphAnswerContext,
}

type Session = PooledAnswerSession<PrimedAnswerChat>;

/// A chat, as it was before something waited.
#[derive(Clone)]
pub(super) struct Chat {
    sessions: Arc<AnswerSessions>,
    pub(super) id: String,
    /// How many times it had ended by then.
    ends: u64,
}

impl Chat {
    pub(super) fn new(sessions: &Arc<AnswerSessions>, id: String) -> Self {
        Self {
            sessions: sessions.clone(),
            ends: sessions.end_generation(&id),
            id,
        }
    }

    /// `chatEnded`
    fn has_ended(&self) -> bool {
        self.sessions.end_generation(&self.id) != self.ends
    }

    /// `takeAnswerSession`: the chat's session. None when the agent has no such thing, when none starts, and when
    /// the chat ended meanwhile. An agent without sessions leaves an older one of the chat where it is.
    pub(super) fn take_session(
        &self,
        answerers: &dyn Answerers,
        run: &AnswerRun,
    ) -> Option<Arc<Session>> {
        if !answerers.has_sessions(run) {
            return None;
        }
        let open = |directory: &str| {
            run.agent
                .open_answer_session(run.session_input(directory.to_owned()))
        };
        let taken = self
            .sessions
            .take(&self.id, &run.session_key, Some(self.ends), open);
        taken.unwrap_or_else(|error| {
            tracing::warn!(
                "[knowledge-graph] answer session did not start, answering with a fresh run: {}",
                error.message
            );
            None
        })
    }
}

fn failed(reason: impl Into<String>, setup: Option<AnswerSetupGap>) -> KnowledgeGraphAnswerResult {
    KnowledgeGraphAnswerResult::Failed {
        ok: Is,
        reason: reason.into(),
        setup,
    }
}

/// `shownTitle`: the index writes the title of a conversation without a task in English.
fn shown_title(display_id: Option<Number>, title: &str) -> String {
    if display_id.is_none() && title == UNTITLED_CONVERSATION {
        t!("Untitled conversation")
    } else {
        title.to_owned()
    }
}

/// The projects a question is asked across.
struct Scope {
    projects: Vec<Project>,
    /// The project the question names, or else the open one. It need not be in the scope.
    open_project_id: Option<String>,
    /// Whose index a search covers when it names none: the open project's, when it is in the scope.
    home: Project,
}

impl Scope {
    /// None when no project is left.
    fn new(
        open_project_id: Option<String>,
        wanted: Option<&[String]>,
        known: &[Project],
    ) -> Option<Self> {
        let open = open_project_id.as_ref().filter(|id| !id.is_empty());
        let wanted = wanted
            .filter(|ids| !ids.is_empty())
            .unwrap_or_else(|| open.map_or(&[], std::slice::from_ref));
        let find = |id: &String| known.iter().find(|project| project.id == *id).cloned();
        let projects: Vec<Project> = wanted.iter().filter_map(find).collect();
        let is_open = |project: &&Project| Some(&project.id) == open_project_id.as_ref();
        let home = projects.iter().find(is_open).or(projects.first())?.clone();
        Some(Self {
            projects,
            open_project_id,
            home,
        })
    }

    const fn is_across(&self) -> bool {
        self.projects.len() > 1
    }

    fn ids(&self) -> Vec<String> {
        self.projects
            .iter()
            .map(|project| project.id.clone())
            .collect()
    }

    /// The projects for the worker. Across several, every ticket names its project, the open one's too, so that an
    /// agent has nothing to guess.
    fn asked(&self) -> Vec<AskedProject> {
        let mut taken = HashSet::new();
        let asked = self.projects.iter().map(|project| {
            let ref_prefix = self
                .is_across()
                .then(|| ref_prefix_for(&project.name, &taken));
            taken.extend(ref_prefix.clone());
            AskedProject {
                id: project.id.clone(),
                name: project.name.clone(),
                ref_prefix,
            }
        });
        asked.collect()
    }

    /// The name of a project, which only a question across several shows.
    fn name_of(&self, project_id: &str) -> Option<String> {
        let mut projects = self.projects.iter().filter(|_| self.is_across());
        let project = projects.find(|project| project.id == project_id)?;
        Some(project.name.clone()).filter(|name| !name.is_empty())
    }

    /// `answerScopeSignature`: what the table of a question depends on beside the data. The original has a hash of
    /// the filter's keys in it. Nothing but this process reads it, so the keys themselves do.
    fn signature(
        &self,
        granularity: KnowledgeGraphGranularity,
        scope_doc_keys: Option<&[String]>,
        is_code_indexed: bool,
    ) -> String {
        let filter = scope_doc_keys.map(|keys| {
            let mut keys: Vec<&String> = keys.iter().collect();
            keys.sort();
            keys
        });
        serde_json::json!([
            self.ids(),
            self.home.id,
            granularity,
            filter,
            is_code_indexed
        ])
        .to_string()
    }

    /// `indexRefs`
    fn refs_of(&self, table: &AnswerTaskTable) -> Refs {
        let mut refs = Refs::default();
        for (index, row) in table.rows.iter().enumerate() {
            let reference = task_ref(row.facts.display_id, row.ref_prefix.as_deref(), index);
            refs.by_key.insert(row.key.clone(), reference.clone());
            refs.key_of.insert(reference, row.key.clone());
        }
        // A bare ticket still means a task of the open project, as everywhere else in the app.
        for row in table.rows.iter().filter(|_| self.is_across()) {
            if let Some(display_id) = row.facts.display_id
                && row.project_id.is_some()
                && row.project_id == self.open_project_id
            {
                let bare = format!("#{display_id}");
                refs.key_of.entry(bare).or_insert_with(|| row.key.clone());
            }
        }
        refs
    }
}

/// The tickets of a table as the prompt writes them, and the tasks they stand for.
#[derive(Default)]
struct Refs {
    by_key: HashMap<String, String>,
    key_of: HashMap<String, String>,
}

/// What an answer is made from.
struct Sources<'a> {
    scope: &'a Scope,
    refs: &'a Refs,
    related: &'a ProjectRelatedWork,
    /// The tasks with their facts as they are now.
    row_of: &'a HashMap<&'a str, &'a AnswerTaskRow>,
}

impl Sources<'_> {
    fn on_the_wire(
        &self,
        task: KnowledgeGraphRelatedTask,
        project_id: Option<&String>,
    ) -> KnowledgeGraphRelatedTask {
        let project_id = project_id.unwrap_or(&self.scope.home.id);
        KnowledgeGraphRelatedTask {
            project_name: self.scope.name_of(project_id),
            project_id: Some(project_id.clone()),
            r#ref: self.refs.by_key.get(&task.key).cloned(),
            ..task
        }
    }

    /// `toWire`
    fn related_task(
        &self,
        ProjectRelatedWorkTask { task, project_id }: &ProjectRelatedWorkTask,
    ) -> KnowledgeGraphRelatedTask {
        let passage =
            filled(task.session_id.as_deref()).map(|session_id| KnowledgeGraphRelatedTaskPassage {
                session_id: session_id.to_owned(),
                turn_uuid: task.turn_uuid.clone(),
            });
        let shown = KnowledgeGraphRelatedTask {
            key: task.key.clone(),
            task_id: task.task_id.clone(),
            display_id: task.display_id,
            title: shown_title(task.display_id, &task.title),
            strength: Number::new(task.strength),
            doc_keys: task.doc_keys.clone(),
            passage,
            project_id: None,
            project_name: None,
            r#ref: None,
        };
        self.on_the_wire(shown, Some(project_id))
    }

    /// A task only the table has: a question about the board is answered from that alone.
    fn table_row(&self, row: &AnswerTaskRow) -> KnowledgeGraphRelatedTask {
        let shown = KnowledgeGraphRelatedTask {
            key: row.key.clone(),
            task_id: row.task_id.clone(),
            display_id: row.facts.display_id,
            title: shown_title(row.facts.display_id, &row.title),
            strength: 1.into(),
            doc_keys: row.doc_keys.clone(),
            passage: None,
            project_id: None,
            project_name: None,
            r#ref: None,
        };
        self.on_the_wire(shown, row.project_id.as_ref())
    }

    /// The related tasks as the prompt shows them. One the table has no ticket for is left out.
    fn for_prompt(&self, summaries: &HashMap<String, String>) -> Vec<RelatedPromptTask> {
        let handed = self.related.handed.iter().enumerate();
        let shown = handed.filter_map(|(index, ProjectRelatedWorkTask { task, project_id })| {
            let chunk_id = task.best_chunk_id.filter(|_| index < PASSAGES_SHOWN);
            let passage =
                chunk_id.and_then(|id| self.related.passages.get(&passage_key(project_id, id)));
            let task_id = filled(task.task_id.as_deref());
            Some(RelatedPromptTask {
                reference: self.refs.by_key.get(&task.key)?.clone(),
                title: task.title.clone(),
                strength: task.strength,
                matches: task.matches,
                first_ms: task.first_ms,
                last_ms: task.last_ms,
                passage: passage.cloned(),
                facts: self
                    .row_of
                    .get(task.key.as_str())
                    .map(|row| row.facts.clone()),
                summary: task_id
                    .and_then(|id| summaries.get(&format!("{project_id}:{id}")).cloned()),
            })
        });
        shown.collect()
    }

    fn code_for_prompt(&self) -> Vec<CodePromptPassage> {
        let code = self.related.code.iter().map(|code| CodePromptPassage {
            path: code.passage.path.clone(),
            text: code.passage.text.clone(),
            project: self.scope.name_of(&code.project_id),
        });
        code.collect()
    }

    /// The answer without its last line, and the tasks it is about: those it names, in the order it names them, and
    /// then the others it selected, the strongest first.
    fn rows_of(&self, raw: &str) -> (String, Vec<KnowledgeGraphRelatedTask>) {
        let handed = self.related.handed.iter();
        let related: HashMap<&str, &ProjectRelatedWorkTask> =
            handed.map(|task| (task.task.key.as_str(), task)).collect();
        let trusted = related.keys().map(|key| (*key).to_owned()).collect();
        let refs = parse_answer_refs(raw, &self.refs.key_of, &trusted);
        let strength = |key: &String| {
            related
                .get(key.as_str())
                .map_or(0.0, |task| task.task.strength)
        };
        let mut others = refs.selected;
        others.retain(|key| !refs.mentioned.contains(key));
        others.sort_by(|left, right| strength(right).total_cmp(&strength(left)));
        let keys = refs.mentioned.iter().chain(&others);
        let rows = keys.filter_map(|key| {
            let found = related
                .get(key.as_str())
                .map(|task| self.related_task(task));
            found.or_else(|| self.row_of.get(key.as_str()).map(|row| self.table_row(row)))
        });
        (refs.text, rows.collect())
    }
}

/// The windows, told of one question.
#[derive(Clone)]
struct Stream {
    windows: Arc<dyn GraphWindows>,
    request_id: String,
}

impl Stream {
    /// `emit`
    fn push(&self, make: impl FnOnce(String) -> KnowledgeGraphAnswerStreamPush) {
        if !self.windows.is_main_destroyed() {
            self.windows.answer_stream(&make(self.request_id.clone()));
        }
    }

    /// `onEvent`
    fn listener(&self) -> OnAnswerEvent {
        let stream = self.clone();
        Box::new(move |event| {
            stream.push(|request_id| match event {
                AnswerStreamEvent::Text { text } => {
                    KnowledgeGraphAnswerStreamPush::Text { text, request_id }
                }
                AnswerStreamEvent::Tool { name } => {
                    KnowledgeGraphAnswerStreamPush::Tool { name, request_id }
                }
            });
        })
    }
}

type DocKeys = HashMap<String, Vec<String>>;

/// The documents of each session and of each task.
fn doc_keys_of(nodes: Vec<NodeInScope>) -> (DocKeys, DocKeys) {
    let (mut by_session, mut by_task) = (DocKeys::new(), DocKeys::new());
    for NodeInScope {
        doc_key,
        session_id,
        task_id,
    } in nodes
    {
        for (id, keys) in [(session_id, &mut by_session), (task_id, &mut by_task)] {
            if let Some(id) = id.filter(|id| !id.is_empty()) {
                keys.entry(id).or_default().push(doc_key.clone());
            }
        }
    }
    (by_session, by_task)
}

/// Has the agent answer.
struct Asking<'a> {
    messages: &'a SearchMessages,
    run: &'a AnswerRun,
    chat: Option<&'a Chat>,
    stream: &'a Stream,
}

impl Asking<'_> {
    /// `runFresh`: a program of its own, which ends with the chat.
    async fn afresh(&self, prompt: String) -> Result<String, AskError> {
        let answerers = &self.messages.0.answerers;
        let answer = answerers.ask_once(self.run, prompt, self.stream.listener());
        match self.chat {
            Some(chat) => {
                let asked = chat.clone();
                run_cli_for_chat(&chat.id, move || asked.has_ended(), answer).await
            }
            None => answer.await,
        }
    }

    /// Asks the chat's session. One whose program ended before it wrote a word is replaced by a program of its own,
    /// which gets `whole_prompt`. After any other failure the session is of no use, and the question failed.
    async fn session(
        &self,
        session: &Arc<Session>,
        prompt: &str,
        primed: PrimedAnswerChat,
        whole_prompt: impl FnOnce() -> String,
    ) -> Result<String, AskError> {
        let sessions = &self.messages.0.sessions;
        let asked = session.session.ask(prompt, Some(self.stream.listener()));
        match asked.await {
            Ok(answer) => {
                *session
                    .primed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(primed);
                sessions.touch(session);
                Ok(answer)
            }
            Err(error) => {
                sessions.discard(session);
                let ended_early =
                    error.failure == AnswerSessionFailure::Exited && error.before_text;
                if !ended_early || self.chat.is_some_and(Chat::has_ended) {
                    return Err(error.into());
                }
                self.afresh(whole_prompt()).await
            }
        }
    }
}

fn primed_of(session: Option<&Arc<Session>>) -> Option<PrimedAnswerChat> {
    let primed = &session?.primed;
    primed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

impl SearchMessages {
    /// `IPC.KNOWLEDGE_GRAPH_ANSWER`
    pub async fn answer(&self, question: AnswerQuestion) -> KnowledgeGraphAnswerResult {
        self.answered(question).await.unwrap_or_else(|error| {
            if let Some(caught) = error.to_report() {
                (self.0.report)(&caught, &[("area", "search"), ("step", "answer")]);
            }
            failed(error.to_string(), None)
        })
    }

    async fn answered(
        &self,
        asked: AnswerQuestion,
    ) -> Result<KnowledgeGraphAnswerResult, AskError> {
        let parts = &self.0;
        let question = js::trim(&asked.question);
        if question.is_empty() {
            return Ok(failed("ask a question first", None));
        }
        let open_project_id = asked
            .project_id
            .or_else(|| parts.projects.open_project_id());
        let context = asked.context;
        let known = parts.projects.list().map_err(AskError::Projects)?;
        let Some(scope) = Scope::new(open_project_id, context.project_ids.as_deref(), &known)
        else {
            return Ok(failed("no project open", None));
        };

        // `end_chat` accepts only such an id. A session under any other could never be ended.
        let chat_id = context.chat_id.filter(|id| is_caller_segment(id));
        let chat = chat_id.map(|id| Chat::new(&parts.sessions, id));
        let has_ended = || chat.as_ref().is_some_and(Chat::has_ended);
        let request_id = Some(asked.request_id.as_str()).filter(|id| is_caller_segment(id));
        let caller_chat = chat.as_ref().map(|chat| chat.id.as_str());
        let caller_chat = caller_chat.or(request_id).unwrap_or("oneshot").to_owned();
        let run = match parts
            .answerers
            .resolve(&scope.home.id, &caller_chat)
            .await?
        {
            Ok(run) => run,
            Err(missing) => return Ok(failed(missing.to_string(), missing.setup())),
        };

        // The code is never indexed where no model runs, whatever the settings say.
        let config = parts.settings.app().knowledge_graph;
        let is_code_indexed = parts.models.is_supported() && code_index_on(config.as_ref());
        let granularity = asked
            .granularity
            .unwrap_or(KnowledgeGraphGranularity::Balanced);
        let scope_doc_keys = context.scope_doc_keys.flatten();
        let scope_signature =
            scope.signature(granularity, scope_doc_keys.as_deref(), is_code_indexed);
        let take_session = || chat.as_ref()?.take_session(&*parts.answerers, &run);
        let mut session = take_session();
        let mut primed = primed_of(session.as_ref());
        // A session that holds the table of another scope starts over, or it would have two.
        if let Some(other) = session.as_ref().filter(|_| {
            let primed = primed.as_ref();
            primed.is_some_and(|primed| primed.scope_signature != scope_signature)
        }) {
            parts.sessions.discard(other);
            session = take_session();
            primed = primed_of(session.as_ref());
        }
        let mut primed_table = primed.map(|primed| primed.table);

        for project in &scope.projects {
            parts.index.refresh_records(&project.id);
        }

        let mut history = context.history.unwrap_or_default();
        history.drain(..history.len().saturating_sub(HISTORY_TURNS));
        let anchor_questions: Vec<String> =
            history.iter().map(|turn| turn.question.clone()).collect();
        let embedder = parts.index.embedder();
        let texts = related_query_texts(question, &anchor_questions);
        let query_vectors =
            embed_query_texts(embedder.as_deref(), &texts, Some(RELATED_EMBED_WAIT_MS)).await;
        let request = PrepareAnswer {
            projects: scope.asked(),
            granularity,
            scope_doc_keys,
            question: question.to_owned(),
            anchor_questions,
            pinned_keys: history
                .last()
                .map(|turn| turn.task_keys.clone())
                .unwrap_or_default(),
            query_vectors,
            code: is_code_indexed,
            primed: primed_table.is_some(),
            summary_names_on: task_summaries_on(parts.settings.app().knowledge_graph.as_ref()),
        };
        let timeout = CallTimeout::After(ANSWER_PREPARE_TIMEOUT);
        let prepared = match call(&*parts.calls, &request, timeout).await {
            Err(CallError::Unavailable(_)) => return Ok(failed(INDEX_RESTARTING, None)),
            prepared => prepared?,
        };
        let PreparedAnswer {
            status,
            table: fresh_table,
            nodes_in_scope,
            related,
            summaries,
        } = prepared;
        if status == PreparedStatus::MapBuilding {
            return Ok(failed("the map is still building", None));
        }
        if has_ended() {
            return Ok(failed("the chat ended", None));
        }
        let agent_name = run.agent.display_name().to_owned();
        if primed_table
            .as_ref()
            .unwrap_or(&fresh_table)
            .rows
            .is_empty()
        {
            return Ok(KnowledgeGraphAnswerResult::Ok {
                ok: Is,
                answer: t!(
                    "Nothing in the indexed conversations matched that question, so there is nothing to answer from."
                ),
                rows: Vec::new(),
                related: Vec::new(),
                handed_count: 0.into(),
                prompt_tokens: 0.into(),
                agent_name,
            });
        }

        // The tickets are those of the table the session holds. A new table can number its rows in another way.
        let mut refs = scope.refs_of(primed_table.as_ref().unwrap_or(&fresh_table));
        let row_of: HashMap<&str, &AnswerTaskRow> = fresh_table
            .rows
            .iter()
            .map(|row| (row.key.as_str(), row))
            .collect();
        // A task made since the session's first question has no ticket there, so the session starts over.
        let is_new = |ProjectRelatedWorkTask { task, .. }: &ProjectRelatedWorkTask| {
            !refs.by_key.contains_key(&task.key) && row_of.contains_key(task.key.as_str())
        };
        if primed_table.is_some() && related.handed.iter().any(is_new) {
            if let Some(session) = &session {
                parts.sessions.discard(session);
            }
            session = take_session();
            primed_table = None;
            refs = scope.refs_of(&fresh_table);
        }
        let is_follow_up = primed_table.is_some();
        let table = primed_table.as_ref().unwrap_or(&fresh_table);

        let sources = Sources {
            scope: &scope,
            refs: &refs,
            related: &related,
            row_of: &row_of,
        };
        let stream = Stream {
            windows: parts.windows.clone(),
            request_id: asked.request_id,
        };
        let handed: Vec<_> = related
            .handed
            .iter()
            .map(|task| sources.related_task(task))
            .collect();
        let handed_count = Number::from(handed.len());
        stream.push(|request_id| KnowledgeGraphAnswerStreamPush::Set {
            related: handed.clone(),
            handed_count,
            request_id,
        });

        let related_for_prompt = sources.for_prompt(&summaries);
        let code = is_code_indexed.then(|| sources.code_for_prompt());
        let whole_prompt = || {
            let earlier = |turn: &KnowledgeGraphAnswerHistoryTurn| AnswerHistoryTurn {
                question: turn.question.clone(),
                answer: turn.answer.clone(),
                refs: turn
                    .task_keys
                    .iter()
                    .filter_map(|key| refs.by_key.get(key).cloned())
                    .collect(),
            };
            let projects = scope.is_across().then(|| PromptProjects {
                names: scope
                    .projects
                    .iter()
                    .map(|project| project.name.clone())
                    .collect(),
                search_default: scope.home.name.clone(),
            });
            time_sync_work("answer:prompt", || {
                let context = AnswerPromptContext {
                    tasks: table,
                    now_ms: (parts.now_ms)(),
                    related: &related_for_prompt,
                    history: &history.iter().map(earlier).collect::<Vec<_>>(),
                    search_budget: run.search.as_ref().map(|_| ANSWER_SEARCH_BUDGET as usize),
                    projects: projects.as_ref(),
                    code: code.as_deref(),
                };
                build_answer_prompt(question, &context)
            })
        };
        let prompt = if is_follow_up {
            build_follow_up_prompt(
                question,
                &related_for_prompt,
                run.search.is_some(),
                code.as_deref(),
            )
        } else {
            whole_prompt()
        };
        let prompt_tokens = estimate_tokens(&prompt).into();

        // The agent's own searches are shown as it makes them.
        let watch = run.search.as_ref().map(|_| {
            let (by_session, by_task) = doc_keys_of(nodes_in_scope);
            let stream = stream.clone();
            parts.traces.watch(
                &format!("{ANSWER_CALLER_PREFIX}{caller_chat}"),
                Arc::new(move |search| {
                    stream.push(|request_id| KnowledgeGraphAnswerStreamPush::Search {
                        query: search.query.clone(),
                        doc_keys: search_doc_keys(search, &by_session, &by_task),
                        request_id,
                    });
                }),
                &scope.ids(),
            )
        });
        let asking = Asking {
            messages: self,
            run: &run,
            chat: chat.as_ref(),
            stream: &stream,
        };
        let raw = match &session {
            Some(session) => {
                let primed = PrimedAnswerChat {
                    scope_signature,
                    table: table.clone(),
                };
                let again = || {
                    if is_follow_up {
                        whole_prompt()
                    } else {
                        prompt.clone()
                    }
                };
                asking.session(session, &prompt, primed, again).await
            }
            None => asking.afresh(prompt).await,
        };
        if let Some(stop) = watch {
            stop();
        }
        // It ends also when the answer failed, or a window would wait for the rest of it.
        stream.push(|request_id| KnowledgeGraphAnswerStreamPush::Done { request_id });
        let raw = raw?;
        if raw.is_empty() {
            return Ok(failed("the agent returned nothing", None));
        }
        let (answer, rows) = sources.rows_of(&raw);
        Ok(KnowledgeGraphAnswerResult::Ok {
            ok: Is,
            answer,
            rows,
            related: handed,
            handed_count,
            prompt_tokens,
            agent_name,
        })
    }
}
