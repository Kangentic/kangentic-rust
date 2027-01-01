//! `search-tools.ts`: one search over tasks, the backlog, what agents did, conversations and commits.

use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_git_worktrees::state::search_core::{
    self, ConversationSearch, SearchConversations, SearchEverythingInput, SearchParts,
};
use kangentic_mcp_server::schema::{SchemaExt, object, one_of, string};
use kangentic_mcp_server::{Access, Definition, ToolCall, ToolResult};
use kangentic_retrieval_index::search::fusion::MatchKind;
use kangentic_retrieval_index::search::memory_search::{ProjectRef, TranscriptSearchHit};
use kangentic_retrieval_index::search::query_text::{TASK_TEXT_CHARS, related_query_texts};
use kangentic_retrieval_index::search::retrieval_queries::{
    ConversationSearchRequest, INDEX_RESTARTING, RankRelatedWorkRequest, RankedRelatedWork,
    RetrievalQueries,
};
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_content::board::ticket_query::parse_ticket_query;
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{Number, Project, SearchHit, SearchHitConversationMatchKind};
use serde::{Deserialize, Serialize};

use crate::error::ToolError;
use crate::js::{cut, filled};
use crate::request::caller_url::is_answer_caller;
use crate::request::forward::project_selector;
use crate::request::project_resolver::{RequestResolver, Unresolved};
use crate::request::toolbox::{Answer, Toolbox};
use crate::tools::answer_searches::{ANSWER_SEARCH_BUDGET, AnswerSearchEvent, AnswerSearches};

mod ranked_tasks;
mod words;

pub use ranked_tasks::{
    RANKED_TASKS_RESPONSE_CHARS, facts_inline, format_ranked_tasks_for_agents, format_related_tasks,
};
pub use words::format_hits;

/// The most tasks `relatedToTask` gives.
pub const RELATED_TO_TASK_ROWS: usize = 12;

/// How long a question may take to become vectors, before the search goes on with its words alone.
const EMBED_WAIT_MS: u64 = 5_000;

const SEARCH_NEEDS_QUERY: &str =
    "Pass query to search, or relatedToTask to rank the work related to one task.";

/// What the search works with.
#[derive(Clone)]
pub struct SearchTools {
    pub everything: SearchParts,
    pub queries: RetrievalQueries,
    /// The answers being written now. The app has one of these.
    pub answers: Arc<AnswerSearches>,
    /// The caller's part of the server's address. An answer chat is told apart by it.
    pub caller_session_id: Option<String>,
}

/// Where a search looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchScope {
    Current,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchMode {
    Keyword,
    Hybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupBy {
    Kind,
    Task,
}

/// The arguments of a search.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SearchArguments {
    pub query: Option<String>,
    pub scope: Option<SearchScope>,
    pub mode: Option<SearchMode>,
    pub task_id: Option<String>,
    pub group_by: Option<GroupBy>,
    pub related_to_task: Option<String>,
    pub project: Option<String>,
}

/// Why these arguments cannot go together, if they cannot.
#[must_use]
pub fn search_argument_refusal(input: &SearchArguments) -> Option<&'static str> {
    let related_to_task = filled(input.related_to_task.as_deref());
    if filled(input.query.as_deref()).is_none() && related_to_task.is_none() {
        return Some(SEARCH_NEEDS_QUERY);
    }
    let all_projects =
        input.scope == Some(SearchScope::All) && filled(input.project.as_deref()).is_none();
    let has_task_id = filled(input.task_id.as_deref()).is_some();
    if related_to_task.is_some() {
        if has_task_id {
            return Some(
                "relatedToTask ranks the tasks like one task, and taskId searches inside one task. Pass one of them.",
            );
        }
        if input.group_by == Some(GroupBy::Kind) {
            return Some("relatedToTask always returns task rows. Drop groupBy.");
        }
        if all_projects {
            return Some(
                "relatedToTask ranks ONE project's tasks. Drop scope:\"all\", or pass project to name the task's board.",
            );
        }
    }
    if input.group_by == Some(GroupBy::Task) {
        if all_projects {
            return Some(
                "groupBy:\"task\" ranks the tasks of ONE project. Drop scope:\"all\", or pass project to name the one you want.",
            );
        }
        if has_task_id {
            return Some(
                "groupBy:\"task\" ranks every task, so it cannot be narrowed to one with taskId. Drop taskId to rank tasks, or drop groupBy to search that task's conversations.",
            );
        }
    }
    None
}

/// The app's search takes the hits of the index in a type of its own.
fn to_everything_hit(hit: TranscriptSearchHit) -> search_core::TranscriptSearchHit {
    search_core::TranscriptSearchHit {
        chunk_id: hit.chunk_id.into(),
        project_id: hit.project_id,
        project_name: hit.project_name,
        session_id: hit.session_id,
        task_id: hit.task_id,
        task_title: hit.task_title,
        agent_name: hit.agent_name,
        role: hit.role,
        turn_uuid: hit.turn_uuid,
        turn_ts: hit.turn_ts,
        snippet: hit.snippet,
        match_start: hit.match_start.into(),
        match_end: hit.match_end.into(),
        score: Number::new(hit.score),
        match_kind: match hit.match_kind {
            MatchKind::Lexical => SearchHitConversationMatchKind::Lexical,
            MatchKind::Semantic => SearchHitConversationMatchKind::Semantic,
            MatchKind::Hybrid => SearchHitConversationMatchKind::Hybrid,
        },
        match_count: hit.match_count.into(),
    }
}

fn refs_of(projects: &[Project]) -> Vec<ProjectRef> {
    let named = |project: &Project| ProjectRef {
        id: project.id.clone(),
        name: project.name.clone(),
    };
    projects.iter().map(named).collect()
}

/// Each once, in the order they came.
fn distinct<'a>(ids: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.filter(|id| seen.insert(*id)).cloned().collect()
}

/// The conversations behind these tasks.
fn session_ids_of(ranked: &RankedRelatedWork, handed: usize) -> Vec<String> {
    let handed = ranked.related.handed.iter().take(handed);
    let sessions = handed
        .flat_map(|task| &task.doc_keys)
        .filter_map(|key| ranked.session_id_by_doc_key.get(key));
    distinct(sessions.filter(|session| !session.is_empty()))
}

/// The search that ranks tasks, for one call.
struct Ranking<'a> {
    tools: &'a SearchTools,
    is_indexing: bool,
    embedder: Option<Arc<dyn Embedder>>,
    /// The answer chat that asks, if one does.
    answer_caller: Option<&'a str>,
}

impl Ranking<'_> {
    async fn rank(
        &self,
        request: RankRelatedWorkRequest<'_>,
    ) -> Result<Option<RankedRelatedWork>, ToolError> {
        let request = RankRelatedWorkRequest {
            embedder: self.embedder.as_deref(),
            embed_wait_ms: Some(EMBED_WAIT_MS),
            with_extras: self.answer_caller.is_none(),
            ..request
        };
        Ok(self.tools.queries.rank_related_work(&request).await?)
    }

    /// Tells the answer chat what was searched for.
    fn publish(&self, query: String, session_ids: Vec<String>) {
        if let Some(caller) = self.answer_caller {
            let event = AnswerSearchEvent {
                query,
                session_ids,
                task_ids: Vec::new(),
            };
            self.tools.answers.publish(caller, &event);
        }
    }

    /// `searchByTask`: the tasks a question is about.
    async fn by_query(&self, query: &str, project: &Project) -> Answer {
        if !self.is_indexing {
            return Ok(ToolResult::text(
                "Conversation indexing is off, so there are no conversations to rank tasks by.",
            ));
        }
        let request = RankRelatedWorkRequest {
            project_id: &project.id,
            question: query,
            vector_texts: &related_query_texts(query, &[]),
            ..EMPTY_REQUEST
        };
        let Some(ranked) = self.rank(request).await? else {
            return Ok(ToolResult::error(INDEX_RESTARTING));
        };
        let related = &ranked.related;
        if self.answer_caller.is_some() {
            self.publish(query.to_owned(), session_ids_of(&ranked, usize::MAX));
            return Ok(ToolResult::text(format_related_tasks(query, related)));
        }
        let header = format!(
            "{} of {} related task(s) for \"{query}\", strongest first.",
            related.handed.len(),
            related.ranked.len()
        );
        Ok(ToolResult::text(format_ranked_tasks_for_agents(
            &header,
            &related.handed,
            &ranked,
        )))
    }

    /// `searchRelatedToTask`: the tasks that are like one task.
    async fn by_task(
        &self,
        resolver: &RequestResolver,
        reference: &str,
        query: Option<&str>,
        project: &Project,
    ) -> Answer {
        let name = trim(reference);
        let name = name.strip_prefix('#').unwrap_or(name);
        // A board that cannot be read has no such task either.
        let Some(task) = resolver.task_of_project(&project.id, name).ok().flatten() else {
            return Ok(ToolResult::error(format!(
                "No task \"{reference}\" in project \"{}\". Pass the \"#N\" on its card or its id from kangentic_find_task, and pass project if it is on another board.",
                project.name
            )));
        };
        let label = format!("#{} {}", task.display_id, task.title);
        if !self.is_indexing {
            return Ok(ToolResult::text(format!(
                "The index is off (Settings > Knowledge Graph), so there is nothing to rank the work related to {label} by."
            )));
        }
        if self
            .answer_caller
            .is_some_and(|caller| !self.tools.answers.claim(caller))
        {
            return Ok(answer_budget_spent());
        }
        let focus = trim(query.unwrap_or_default());
        let lead = if focus.is_empty() {
            String::new()
        } else {
            format!("{focus}. ")
        };
        let text = format!("{lead}{}\n{}", task.title, task.description);
        let text = cut(&text, TASK_TEXT_CHARS);
        let request = RankRelatedWorkRequest {
            project_id: &project.id,
            question: &text,
            keyword_text: Some(&format!("{focus} {}", task.title)),
            exclude_task_id: Some(&task.id),
            vector_texts: std::slice::from_ref(&text),
            rows: Some(RELATED_TO_TASK_ROWS),
            ..EMPTY_REQUEST
        };
        let Some(mut ranked) = self.rank(request).await? else {
            return Ok(ToolResult::error(INDEX_RESTARTING));
        };
        ranked.related.handed.truncate(RELATED_TO_TASK_ROWS);
        let sessions = session_ids_of(&ranked, RELATED_TO_TASK_ROWS);
        self.publish(format!("related to #{}", task.display_id), sessions);
        let handed = &ranked.related.handed;
        if handed.is_empty() {
            return Ok(ToolResult::text(format!(
                "Nothing in the index is related to {label}."
            )));
        }
        if self.answer_caller.is_some() {
            let query = format!("related to {label}");
            return Ok(ToolResult::text(format_related_tasks(
                &query,
                &ranked.related,
            )));
        }
        let header = format!(
            "{} task(s) most related to {label}, strongest first (the task itself left out).",
            handed.len()
        );
        Ok(ToolResult::text(format_ranked_tasks_for_agents(
            &header, handed, &ranked,
        )))
    }
}

const EMPTY_REQUEST: RankRelatedWorkRequest<'static> = RankRelatedWorkRequest {
    project_id: "",
    question: "",
    keyword_text: None,
    exclude_task_id: None,
    embedder: None,
    vector_texts: &[],
    embed_wait_ms: None,
    rows: None,
    with_extras: false,
};

fn answer_budget_spent() -> ToolResult {
    ToolResult::text(format!(
        "This question has used its {ANSWER_SEARCH_BUDGET} searches. Do not search again: answer now from what you have already found."
    ))
}

impl SearchTools {
    /// The projects an answer chat may search, or `None` for a caller that may search them all.
    fn asked_across(
        &self,
        resolver: &RequestResolver,
        answer_caller: Option<&str>,
    ) -> Option<HashSet<String>> {
        let caller = answer_caller?;
        if self.answers.is_watched(caller) {
            return self.answers.projects_of(caller);
        }
        Some(HashSet::from([resolver.default_project().project_id]))
    }

    /// The search over everything, grouped by what was found.
    async fn by_kind(
        &self,
        query: &str,
        input: &SearchArguments,
        scope: SearchScope,
        projects: Vec<Project>,
        all_projects: Vec<Project>,
        ranking: &Ranking<'_>,
    ) -> Answer {
        let is_indexing = ranking.is_indexing;
        let is_unavailable = Arc::new(AtomicBool::new(false));
        let search: SearchConversations = {
            let (queries, embedder) = (self.queries.clone(), ranking.embedder.clone());
            let is_unavailable = Arc::clone(&is_unavailable);
            Arc::new(move |request| {
                let (queries, embedder) = (queries.clone(), embedder.clone());
                let is_unavailable = Arc::clone(&is_unavailable);
                Box::pin(async move {
                    let found = queries
                        .search_conversations(&ConversationSearchRequest {
                            query: &request.query,
                            projects: &refs_of(&request.projects),
                            embedder: embedder.as_deref(),
                            limit: Some(request.limit),
                            task_id: request.task_id.as_deref(),
                            embed_wait_ms: Some(request.embed_wait_ms),
                        })
                        .await;
                    if found.unavailable {
                        is_unavailable.store(true, Ordering::Relaxed);
                    }
                    Ok(found.hits.into_iter().map(to_everything_hit).collect())
                })
            })
        };
        let refs = refs_of(&projects);
        let hits = self
            .everything
            .run_search_everything(SearchEverythingInput {
                query: query.to_owned(),
                projects,
                include_project_hits: scope == SearchScope::All,
                projects_for_project_hits: Some(all_projects),
                conversation_search: is_indexing.then(|| ConversationSearch {
                    search,
                    embed_wait_ms: Some(EMBED_WAIT_MS),
                    task_id: input.task_id.clone(),
                }),
            })
            .await?;
        let mut commits = Vec::new();
        if is_indexing && parse_ticket_query(query).is_none() {
            let task_id = input.task_id.as_deref();
            let found = self.queries.search_commits(&refs, query, task_id).await;
            commits = found.hits;
            is_unavailable.fetch_or(found.unavailable, Ordering::Relaxed);
        }
        let by_meaning = input.mode != Some(SearchMode::Keyword);
        let note = if is_unavailable.load(Ordering::Relaxed) {
            Some(format!(
                "Conversations and commits were not searched. {INDEX_RESTARTING}"
            ))
        } else if !is_indexing {
            Some(
                "Conversations and commits were not searched: the index is off in Settings > Knowledge Graph."
                    .to_owned(),
            )
        } else if by_meaning && ranking.embedder.is_none() {
            Some("Conversations were matched by keyword only, because the Knowledge Graph's local model is off or not ready.".to_owned())
        } else {
            None
        };
        if let Some(caller) = ranking.answer_caller {
            let sessions = hits.iter().filter_map(|hit| match hit {
                SearchHit::Conversation { session_id, .. } => Some(session_id),
                _ => None,
            });
            let tasks = commits.iter().filter_map(|hit| hit.commit.task_id.as_ref());
            let event = AnswerSearchEvent {
                query: query.to_owned(),
                session_ids: distinct(sessions),
                task_ids: distinct(tasks.filter(|task| !task.is_empty())),
            };
            self.answers.publish(caller, &event);
        }
        Ok(ToolResult::text(words::format_hits(
            query,
            &hits,
            &commits,
            note.as_deref(),
            scope,
        )))
    }

    async fn search(&self, resolver: &RequestResolver, call: &ToolCall) -> Answer {
        let input: SearchArguments = call.parse()?;
        if let Some(refusal) = search_argument_refusal(&input) {
            return Ok(ToolResult::error(refusal));
        }
        let answer_caller = self
            .caller_session_id
            .as_deref()
            .filter(|caller| is_answer_caller(Some(caller)));
        let target = match resolver.resolve_project(input.project.as_deref()) {
            Ok(project) => project,
            Err(Unresolved::Refused(why)) => return Ok(ToolResult::error(why)),
            Err(Unresolved::Failed(error)) => return Err(error),
        };
        let scope = match input.scope {
            Some(scope) if target.is_default => scope,
            _ => SearchScope::Current,
        };
        let asked_across = self.asked_across(resolver, answer_caller);
        let mut all_projects = resolver.load_projects()?.to_vec();
        if let Some(asked) = &asked_across {
            all_projects.retain(|project| asked.contains(&project.id));
        }
        let mut to_scan = all_projects.clone();
        if scope == SearchScope::Current {
            to_scan.retain(|project| project.id == target.project_id);
        }
        // A bug of the original's, kept: with `scope: "all"` and `project` naming the caller's own project, the
        // searches that rank tasks take the first project of the list, whichever that is.
        let Some(first) = to_scan.first().cloned() else {
            let names: Vec<_> = all_projects
                .iter()
                .map(|project| project.name.as_str())
                .collect();
            return Ok(ToolResult::error(match asked_across {
                Some(_) => format!(
                    "This question is asked across {}. Search only those.",
                    names.join(", ")
                ),
                None => "No projects available to search.".to_owned(),
            }));
        };
        let related_to_task = filled(input.related_to_task.as_deref());
        // A search for work like one task is counted later, once there is such a task.
        let is_counted = related_to_task.is_none();
        if is_counted && answer_caller.is_some_and(|caller| !self.answers.claim(caller)) {
            return Ok(answer_budget_spent());
        }
        let by_meaning = input.mode != Some(SearchMode::Keyword);
        let ranking = Ranking {
            tools: self,
            embedder: by_meaning.then(|| resolver.memory_embedder()).flatten(),
            is_indexing: resolver.is_memory_indexing_enabled(),
            answer_caller,
        };
        let query = input.query.as_deref();
        if let Some(reference) = related_to_task {
            return ranking.by_task(resolver, reference, query, &first).await;
        }
        let Some(query) = query else {
            return Ok(ToolResult::error(SEARCH_NEEDS_QUERY));
        };
        if input.group_by == Some(GroupBy::Task) {
            return ranking.by_query(query, &first).await;
        }
        self.by_kind(query, &input, scope, to_scan, all_projects, &ranking)
            .await
    }
}

pub fn register(tools: &mut Toolbox, resolver: &Arc<RequestResolver>, search: &SearchTools) {
    let (resolver, search) = (Arc::clone(resolver), search.clone());
    tools.add(
        Definition::new("kangentic_search")
            .description(
                "The single unified search tool: one query across the active project (or all registered \
                projects with scope:\"all\") covering board tasks (active + archived, title and \
                description), backlog items, session events (the tool_start/tool_end/idle stream from \
                agent runs), past agent conversations, commits on the default branch (by subject, body, or \
                a sha prefix, each with the task it came from), and project names/paths. Returns a \
                per-kind grouped result with snippets, so you pinpoint the matching task, backlog item, \
                session event, conversation turn, commit, or project in one call. Conversations are \
                matched by MEANING and keyword by default (mode:\"hybrid\"), the \"have we solved this / \
                seen this before?\" recall path; mode:\"keyword\" matches literal words only. Conversation \
                hits carry a sessionId + turnUuid; follow up with kangentic_get_transcript (aroundUuid) to \
                read the surrounding turns. Pass taskId to restrict CONVERSATION and COMMIT hits to one \
                task's history (resolve the display \"#N\" to its internal id first with \
                kangentic_find_task or kangentic_get_current_task). Per-kind hit caps: 30 tasks, 20 \
                backlog, 50 session events, 10 projects, 20 conversations, 10 commits per project. Pass \
                groupBy:\"task\" to rank TASKS by how much their conversations, records, and commits are \
                about the query, each with its facts (cost, time, tokens, outcome, PR) and, for the \
                strongest, its summary and best passage: for counting or ranking work on a topic. Pass \
                relatedToTask to rank the tasks most like one task, for \"has anything like this been done \
                before?\". (kangentic_search_tasks already spans board + backlog within one project; reach \
                for this tool for session events, conversations, commits, meaning, or cross-project \
                scope.) Defaults to the active project; pass scope:\"all\" to widen across every \
                registered project. Passing project forces scope to \"current\" since explicit routing \
                already specifies the target.",
            )
            .arguments(
                object()
                    .field(
                        "query",
                        string().min(1).optional().describe(
                            "Search keyword or phrase, or - in mode:\"hybrid\" - a natural-language \
                                description of what you are looking for (case-insensitive). Required \
                                unless relatedToTask is set. A \"#<number>\" query (e.g. \"#42\") is a \
                                ticket lookup instead of a text search: it returns only board tasks whose \
                                display ID prefix-matches the number (\"#4\" matches #4, #40, #400), \
                                skipping the backlog, session-event, conversation, commit, and project \
                                kinds entirely. A bare number with no \"#\" stays a text search.",
                        ),
                    )
                    .field(
                        "scope",
                        one_of(["current", "all"]).optional().describe(
                            "\"current\" (default) searches only the active or `project`-routed \
                                project. \"all\" widens to every registered project on this machine and \
                                additionally surfaces project-name hits so an agent can discover routing \
                                targets. Ignored (forced to \"current\") when `project` is set.",
                        ),
                    )
                    .field(
                        "mode",
                        one_of(["keyword", "hybrid"]).optional().describe(
                            "How CONVERSATIONS are matched (tasks, backlog, session events, and \
                                projects are always keyword). \"hybrid\" (default) fuses keyword + \
                                semantic embedding so past conversations match by meaning, not just \
                                literal words - use it for \"have we done X before?\" recall. \"keyword\" \
                                is exact/lexical only and slightly faster. Both fall back to keyword \
                                automatically when the conversation embedding layer is off.",
                        ),
                    )
                    .field(
                        "taskId",
                        string().optional().describe(
                            "Restrict CONVERSATION and COMMIT hits to this one task's history (the \
                                internal task id, not the display \"#N\" - resolve it first with \
                                kangentic_find_task or kangentic_get_current_task). \
                                Task/backlog/session-event/project hits are unaffected.",
                        ),
                    )
                    .field(
                        "groupBy",
                        one_of(["kind", "task"]).optional().describe(
                            "\"kind\" (default) returns hits grouped by kind, as described above. \
                                \"task\" instead ranks the TASKS whose conversations, task records, and \
                                commits are about the query: every matching passage rolled up per task, \
                                strongest first, each with how many passages matched, the dates they span, \
                                and its facts; the strongest also carry their summary and best passage. \
                                Use it for \"which tasks touched X?\", \"how many times did we change Y?\" \
                                or \"what is most related to Z?\", where a list of snippets cannot be \
                                counted or ranked. One project at a time, so not with scope:\"all\" or \
                                taskId.",
                        ),
                    )
                    .field(
                        "relatedToTask",
                        string().optional().describe(
                            "Rank the OTHER tasks most like this one by its title and description: its \
                                prior and related work, strongest first, up to 12 task rows like \
                                groupBy:\"task\". Rows are candidates, and many share only an area with \
                                the task: judge each by its passage and summary before relying on it. \
                                \"#N\", \"N\", or the task id. The opposite of taskId, which narrows a \
                                search to one task. A query, if given, focuses the ranking. One project at \
                                a time.",
                        ),
                    )
                    .field("project", project_selector()),
            )
            .access(Access::ReadOnly),
        move |call| {
            let (resolver, search) = (Arc::clone(&resolver), search.clone());
            async move { search.search(&resolver, &call).await }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The app merges hits of several kinds of search, and each keeps how it was found.
    #[test]
    fn hands_on_how_a_conversation_was_found() {
        let found_by = |match_kind| {
            to_everything_hit(TranscriptSearchHit {
                chunk_id: 7,
                project_id: "p".to_owned(),
                project_name: "Kangentic".to_owned(),
                session_id: "s".to_owned(),
                task_id: None,
                task_title: String::new(),
                agent_name: "Claude Code".to_owned(),
                role: "assistant".to_owned(),
                turn_uuid: None,
                turn_ts: None,
                snippet: "relay".to_owned(),
                match_start: 0,
                match_end: 5,
                score: 1.0,
                match_kind,
                match_count: 1,
            })
            .match_kind
        };
        use SearchHitConversationMatchKind as Shown;
        assert_eq!(found_by(MatchKind::Lexical), Shown::Lexical);
        assert_eq!(found_by(MatchKind::Semantic), Shown::Semantic);
        assert_eq!(found_by(MatchKind::Hybrid), Shown::Hybrid);
    }
}
