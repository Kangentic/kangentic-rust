//! What the worker answers, by the name of the method (`methods.ts`).
//!
//! It runs on one thread, in a `LocalSet`. Two requests take turns only where one of them waits.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_activity_tracking::{ActivityIntervalStore, EventLogs, replay_tool_breakdowns};
use kangentic_agent_commands::retrieval::{SessionSummaries, TaskSubagentUsage, TaskSubagents};
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_config::platform::AppNapCheckResult;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    BackgroundCallRepository, SessionRepository, TurnWindow, UsageHistoryRepository, UsageWindow,
};
use kangentic_retrieval_embedder::branch::DefaultBranch;
use kangentic_retrieval_embedder::code::names_code_identifier;
use kangentic_retrieval_embedder::commit::{COMMIT_HITS, search_commits};
use kangentic_retrieval_embedder::embedder::{EmbedNextBatch, EmbedWrite, LocalEmbedStore};
use kangentic_retrieval_embedder::summary::pass_store::{
    LocalSummaryStore, ReadSummaryCandidates, SaveSummaries,
};
use kangentic_retrieval_embedder::summary::sources::read_summary_fingerprint;
use kangentic_retrieval_embedder::summary::store::{IndexedTaskRecords, SummaryStore};
use kangentic_retrieval_index::retrieval_service::{
    ArchiveSession, ArchiveSweep, BuildIndexesWhenQuiet, CancelJob, ConvertLegacyTranscripts,
    IndexCommandTerminalConversation, IndexSession, IndexSweep, MigrateVecLayout, PlanRebuild,
    ReadIndexStatus, ReadSummaryFingerprint, ReadTaskSummary, RebuildIndex,
};
use kangentic_retrieval_index::search::memory_search::{
    ConversationSearch, search_conversation_memory,
};
use kangentic_retrieval_index::search::query_text::PASSAGES_SHOWN;
use kangentic_retrieval_index::search::query_vectors::{PrecomputedEmbedder, QueryVectors};
use kangentic_retrieval_index::search::related_work::{
    ConversationOwners, RelatedQuestion, RelatedWorkNode, RelatedWorkTools, board_record_tasks,
    read_board_task_facts, search_related_work,
};
use kangentic_retrieval_index::search::retrieval_queries::{
    ProjectCommitHit, RankRelated, RankedRelatedWork, SearchCommandTerminalConversations,
    SearchCommits, SearchConversations,
};
use kangentic_retrieval_index::search::task_knowledge::read_task_knowledge;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::checkpoint_driver::{
    CheckpointProjects, CheckpointedProject,
};
use kangentic_retrieval_index::store::connection::IndexDatabase;
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_retrieval_index::types::Embedder;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_retrieval_index::worker::graph_facade::{
    ReadGraphSnapshot, RefreshGraph, RequestRegionNames,
};
use kangentic_retrieval_index::worker::retrieval_client::{CheckWorkerAppNap, CloseProject};
use kangentic_retrieval_index::worker::worker_messages::{EventMessage, RetrievalEventName};
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphRebuildPlan, Number};
use kangentic_usage_stats::merge_tool_breakdowns;
use rusqlite::Connection;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::answers::{AnswerTools, PrepareAnswer};
use super::checkpoints::CheckpointRow;
use super::conversations::Conversations;
use super::index_status::IndexStatusReader;
use super::jobs::{Job, Jobs};
use super::phones::PhoneTranscripts;
use super::requests::{
    ProjectIndexSummaryRow, ProjectSummaries, ReadTaskKnowledge, ReadUsage,
    RecordOffTaskAgentTurns, ReplayToolBreakdowns, TaskConversations, UsageRead,
};
use super::upkeep::{self, LegacyTranscripts};
use crate::agents::WorkerAgents;
use crate::archive::{ArchiveFiles, ArchiveReader};
use crate::conversation::terminal_search::search_command_terminal_conversations;
use crate::conversation::usage::ConversationUsageStore;
use crate::error::{WorkerDatabases, WorkerError, on};
use crate::graph::service::{GraphDeps, GraphService};

/// What the worker's process does for the methods.
pub trait WorkerHost: WorkerDatabases<Database: Clone + 'static> + 'static {
    /// The default branch of a repository, by git.
    type Branch: DefaultBranch;

    fn branch(&self) -> &Self::Branch;

    /// Whether the app closed the project for good.
    fn is_closed(&self, project_id: &str) -> bool;

    /// Shuts the project's database for good, so that the app can delete its file.
    fn close(&self, project_id: &str) -> impl Future<Output = ()>;

    /// Copies the project's write-ahead log into its database. None when `SQLite` says nothing.
    fn checkpoint(
        &self,
        project_id: &str,
    ) -> impl Future<Output = Result<Option<CheckpointRow>, WorkerError>>;

    /// Why the search by meaning cannot run.
    fn vec_load_error(&self) -> Option<String>;

    /// Tells the app something it did not ask for.
    fn tell(&self, event: EventMessage);

    fn app_nap_self_check(&self) -> AppNapCheckResult;
}

/// What the methods need beside the databases.
#[derive(Clone)]
pub struct WorkerTools {
    pub clock: Arc<dyn WorkClock>,
    /// Milliseconds since 1970.
    pub epoch_ms: Arc<dyn Fn() -> f64 + Send + Sync>,
    pub timer: SyncWorkTimer,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    /// The zone of the computer.
    pub zone: TimeZone,
    pub agents: WorkerAgents,
    /// The conversations of the agents, for a read of a whole one.
    pub files: Arc<dyn Files>,
    /// The same files, for the index and the archive.
    pub archive_files: Arc<dyn ArchiveFiles>,
    pub phones: Arc<dyn PhoneTranscripts>,
    pub platform: Platform,
    pub event_logs: Arc<dyn EventLogs + Send + Sync>,
    /// Whether each checkpoint that did something else than the last one is logged.
    pub is_development: bool,
}

/// The worker, without the process around it.
pub struct Worker<Host: WorkerHost> {
    pub(super) host: Arc<Host>,
    pub(super) tools: WorkerTools,
    pub(super) archive: ArchiveReader,
    pub(super) jobs: Jobs,
    conversations: Conversations,
    /// What an agent is called, by the type of its sessions.
    pub(super) agent_names: AgentNames,
    graph: GraphService<Host>,
    status: IndexStatusReader,
    owners: ConversationOwners,
    logged_checkpoints: Mutex<HashMap<String, String>>,
}

pub(super) type Answered = Result<Value, WorkerError>;

pub(super) type AgentNames = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// `Date.now()` for the reads of conversations.
struct EpochClock(Arc<dyn Fn() -> f64 + Send + Sync>);

impl Clock for EpochClock {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a time in whole milliseconds"
    )]
    fn now_ms(&self) -> i64 {
        (self.0)() as i64
    }
}

/// The search by meaning, of vectors the app made.
struct Meaning {
    embedder: Option<PrecomputedEmbedder>,
    vectors: Vec<Vec<f32>>,
}

impl Meaning {
    fn of(query_vectors: Option<QueryVectors>) -> Self {
        let vectors = query_vectors.iter().flat_map(|query| &query.vectors);
        Self {
            vectors: vectors.map(|(_, vector)| vector.clone()).collect(),
            embedder: query_vectors.map(PrecomputedEmbedder::from),
        }
    }

    fn embedder(&self) -> Option<&dyn Embedder> {
        self.embedder
            .as_ref()
            .map(|embedder| embedder as &dyn Embedder)
    }
}

pub(super) fn unreadable(error: &serde_json::Error) -> WorkerError {
    WorkerError::Read(error.to_string())
}

pub(super) fn wire(answer: &impl Serialize) -> Answered {
    serde_json::to_value(answer).map_err(|error| unreadable(&error))
}

/// Reads the request, and writes the answer it has to have.
pub(super) async fn answer<Request>(
    params: Value,
    handle: impl AsyncFnOnce(Request) -> Result<Request::Answer, WorkerError>,
) -> Answered
where
    Request: RetrievalRequest<Answer: Serialize> + DeserializeOwned,
{
    let request = serde_json::from_value(params).map_err(|error| unreadable(&error))?;
    wire(&handle(request).await?)
}

impl<Host: WorkerHost> Worker<Host> {
    #[must_use]
    pub fn new(host: Arc<Host>, tools: WorkerTools) -> Self {
        let (changed, progressed, epoch_ms) = (
            Arc::clone(&host),
            Arc::clone(&host),
            Arc::clone(&tools.epoch_ms),
        );
        let agents = tools.agents.clone();
        let agent_names: AgentNames = Arc::new(move |session_type| {
            let adapter = agents.of_session(session_type)?;
            Some(adapter.facts().display_name.to_owned())
        });
        let graph = GraphService::new(GraphDeps {
            databases: Arc::clone(&host),
            clock: Arc::clone(&tools.clock),
            epoch_ms: Box::new(move || epoch_ms()),
            timer: Arc::clone(&tools.timer),
            stamps: Arc::clone(&tools.stamps),
            agent_names: Arc::clone(&agent_names),
            on_changed: Box::new(move |project_id| {
                changed.tell(EventMessage {
                    event: RetrievalEventName::GraphChanged,
                    project_id: project_id.to_owned(),
                    progress: None,
                });
            }),
            on_build_progress: Box::new(move |project_id, progress| {
                progressed.tell(EventMessage {
                    event: RetrievalEventName::GraphProgress,
                    project_id: project_id.to_owned(),
                    progress: Some(progress),
                });
            }),
        });
        let archive = ArchiveReader::default();
        let conversations = Conversations::new(
            tools.agents.clone(),
            archive.clone(),
            Arc::clone(&tools.files),
            Arc::new(EpochClock(Arc::clone(&tools.epoch_ms))),
            Arc::clone(&tools.phones),
            tools.platform,
        );
        Self {
            archive,
            conversations,
            agent_names,
            status: IndexStatusReader::new(Arc::clone(&tools.clock), Arc::clone(&tools.timer)),
            host,
            tools,
            graph,
            owners: ConversationOwners::default(),
            jobs: Jobs::default(),
            logged_checkpoints: Mutex::default(),
        }
    }

    /// The map, which every request about it tells whether summaries may name its regions.
    fn graph(&self, summary_names_on: bool) -> &GraphService<Host> {
        self.graph.set_summary_names_on(summary_names_on);
        &self.graph
    }

    /// Whether a job may go on: until it is cancelled, or its project closed.
    pub(super) fn may_go_on<'a>(
        &'a self,
        project_id: &'a str,
        job: &'a Job,
    ) -> impl Fn() -> bool + Send + Sync + 'a {
        let host = &*self.host;
        move || !host.is_closed(project_id) && !job.is_cancelled()
    }

    /// Answers one request.
    ///
    /// # Errors
    /// What the method could not do, or [`WorkerError::UnknownMethod`].
    pub async fn handle(&self, method: &str, params: Value) -> Answered {
        match method {
            EmbedNextBatch::METHOD | EmbedWrite::METHOD => self.embed(method, params).await,
            ReadSummaryFingerprint::METHOD
            | ReadSummaryCandidates::METHOD
            | SaveSummaries::METHOD
            | ReadTaskSummary::METHOD => self.summaries(method, params).await,
            SessionSummaries::METHOD
            | ReplayToolBreakdowns::METHOD
            | ReadUsage::METHOD
            | TaskConversations::METHOD
            | TaskSubagents::METHOD => self.usage(method, params).await,
            ReadGraphSnapshot::METHOD
            | RefreshGraph::METHOD
            | RequestRegionNames::METHOD
            | PrepareAnswer::METHOD => self.map(method, params).await,
            SearchConversations::METHOD
            | SearchCommandTerminalConversations::METHOD
            | SearchCommits::METHOD
            | RankRelated::METHOD
            | ReadTaskKnowledge::METHOD => self.search(method, params).await,
            CancelJob::METHOD
            | RebuildIndex::METHOD
            | PlanRebuild::METHOD
            | ConvertLegacyTranscripts::METHOD
            | MigrateVecLayout::METHOD
            | BuildIndexesWhenQuiet::METHOD => self.upkeep(method, params).await,
            IndexSession::METHOD
            | RecordOffTaskAgentTurns::METHOD
            | IndexCommandTerminalConversation::METHOD
            | IndexSweep::METHOD
            | ArchiveSession::METHOD
            | ArchiveSweep::METHOD => self.indexing(method, params).await,
            _ if method.starts_with("transcript.") => {
                self.conversations.handle(&*self.host, method, params).await
            }
            _ => self.projects(method, params).await,
        }
    }

    async fn embed(&self, method: &str, params: Value) -> Answered {
        let store = LocalEmbedStore {
            projects: HostDatabases(&*self.host),
            clock: Arc::clone(&self.tools.clock),
            timer: Arc::clone(&self.tools.timer),
        };
        if method == EmbedNextBatch::METHOD {
            return answer(params, async |request: EmbedNextBatch| {
                // It says why a database does not open. The store only knows that it did not.
                self.host.open_or_fail(&request.project_id)?;
                Ok(store.next_batch(&request).await?)
            })
            .await;
        }
        answer(params, async |request: EmbedWrite| {
            if let Some(database) = self.host.open(&request.project_id) {
                await_write_turn(&database, &*self.tools.clock).await;
            }
            self.host.open_or_fail(&request.project_id)?;
            Ok(store.write(&request)?)
        })
        .await
    }

    async fn summaries(&self, method: &str, params: Value) -> Answered {
        let store = LocalSummaryStore {
            projects: HostDatabases(&*self.host),
            clock: Arc::clone(&self.tools.clock),
            timer: Arc::clone(&self.tools.timer),
            zone: self.tools.zone.clone(),
        };
        match method {
            ReadSummaryFingerprint::METHOD => {
                answer(params, async |request: ReadSummaryFingerprint| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    Ok(Some(database.with(read_summary_fingerprint)?))
                })
                .await
            }
            ReadSummaryCandidates::METHOD => {
                answer(params, async |request: ReadSummaryCandidates| {
                    self.host.open_or_fail(&request.project_id)?;
                    Ok(store.candidates(&request).await?)
                })
                .await
            }
            SaveSummaries::METHOD => {
                answer(params, async |request: SaveSummaries| {
                    self.host.open_or_fail(&request.project_id)?;
                    Ok(store.save(&request)?)
                })
                .await
            }
            _ => {
                answer(params, async |request: ReadTaskSummary| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    let task_ids = [request.task_id];
                    let mut found = database.with(|connection| {
                        SummaryStore::new(connection).summaries_for(&task_ids)
                    })?;
                    Ok(found.shift_remove(&task_ids[0]))
                })
                .await
            }
        }
    }

    async fn usage(&self, method: &str, params: Value) -> Answered {
        match method {
            SessionSummaries::METHOD => {
                answer(params, async |request: SessionSummaries| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    on(&database, |connection| {
                        SessionRepository::new(connection, &*self.tools.stamps)
                            .list_all_summaries(&|groups| merge_tool_breakdowns(&groups))
                    })
                })
                .await
            }
            ReplayToolBreakdowns::METHOD => {
                answer(params, async |request: ReplayToolBreakdowns| {
                    let (logs, folder) =
                        (&*self.tools.event_logs, Path::new(&request.sessions_dir));
                    Ok(replay_tool_breakdowns(logs, folder, &request.session_ids))
                })
                .await
            }
            ReadUsage::METHOD => {
                // A closed project is told before a read nobody knows.
                let named = params["projectId"].as_str().unwrap_or_default();
                self.host.open_or_fail(named)?;
                if let Some(unknown) = UsageRead::unknown_name(&params) {
                    return Err(WorkerError::Read(format!("Unknown usage read: {unknown}")));
                }
                answer(params, async |request: ReadUsage| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    let started = self.tools.clock.now();
                    let (label, read) = on(&database, |connection| {
                        Ok::<_, WorkerError>(self.read_usage(connection, request.read))
                    })?;
                    let elapsed = (self.tools.clock.now() - started).max(0.0);
                    (self.tools.timer)(label, Duration::from_secs_f64(elapsed / 1000.0));
                    read
                })
                .await
            }
            TaskConversations::METHOD => {
                answer(params, async |request: TaskConversations| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    Ok(database.with(|connection| {
                        ConversationUsageStore::new(connection)
                            .task_conversation_usage(&request.task_id)
                    })?)
                })
                .await
            }
            _ => {
                answer(params, async |request: TaskSubagents| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    Ok(database.with(|connection| {
                        let store = ConversationUsageStore::new(connection);
                        let by_subagent_type =
                            store.subagent_totals_by_type(None, None, Some(&request.task_id))?;
                        let turns: Number = by_subagent_type.iter().map(|row| row.turn_count).sum();
                        let fan_outs = if turns > Number::ZERO {
                            store.task_fan_outs(&request.task_id)?
                        } else {
                            Vec::new()
                        };
                        Ok(TaskSubagentUsage {
                            by_subagent_type,
                            fan_outs,
                        })
                    })?)
                })
                .await
            }
        }
    }

    /// One read of the usage page (`localUsageReader`), and what its time is counted under.
    fn read_usage(&self, connection: &Connection, read: UsageRead) -> (&'static str, Answered) {
        let history = UsageHistoryRepository::new(connection, &*self.tools.stamps);
        let turns = ConversationUsageStore::new(connection);
        match read {
            UsageRead::Totals(since, until) => {
                let window = window_of(since.as_deref(), until.as_deref());
                (
                    "usage:getUsageTotals",
                    read_wire(history.get_usage_totals(window)),
                )
            }
            UsageRead::Rollup(since, until, since_ms, until_ms) => {
                let window = window_of(since.as_deref(), until.as_deref());
                let turns = TurnWindow { since_ms, until_ms };
                (
                    "usage:listUsageRollup",
                    read_wire(history.list_usage_rollup(window, turns)),
                )
            }
            UsageRead::CostGroups(since, until, group_ms) => {
                let window = window_of(since.as_deref(), until.as_deref());
                (
                    "usage:listUsageCostGroups",
                    read_wire(history.list_usage_cost_groups(window, group_ms)),
                )
            }
            UsageRead::TurnGroups(since_ms, group_ms, until_ms, cost_since, cost_until) => (
                "usage:listTurnGroups",
                read_wire(turns.grouped_usage_since(
                    since_ms,
                    group_ms,
                    until_ms,
                    cost_since.as_deref(),
                    cost_until.as_deref(),
                )),
            ),
            UsageRead::CountSessions(since, until, sessions) => {
                let window = window_of(since.as_deref(), until.as_deref());
                (
                    "usage:countSessionsRepresented",
                    read_wire(history.count_sessions_represented(window, &sessions)),
                )
            }
            UsageRead::SumSessions(since, until, sessions) => {
                let window = window_of(since.as_deref(), until.as_deref());
                (
                    "usage:sumSessionsRepresented",
                    read_wire(history.sum_sessions_represented(window, &sessions)),
                )
            }
            UsageRead::SubagentTotals(since_ms, until_ms) => (
                "usage:listSubagentTotals",
                read_wire(turns.subagent_totals_by_type(since_ms, until_ms, None)),
            ),
            UsageRead::EarliestTurn() => (
                "usage:getEarliestTurnMs",
                read_wire(turns.earliest_turn_ms()),
            ),
            UsageRead::ActivityTotals(since_ms, until_ms) => {
                let totals = ActivityIntervalStore::new(connection)
                    .activity_totals(since_ms.map(Number::get), until_ms.map(Number::get))
                    .map_err(|error| WorkerError::Read(error.to_string()));
                ("usage:getActivityTotals", read_wire(totals))
            }
            UsageRead::BackgroundCallGroups(since, until, group_ms) => {
                let calls = BackgroundCallRepository::new(connection);
                let groups = calls.list_groups(since.as_deref(), until.as_deref(), group_ms);
                ("usage:listBackgroundCallGroups", read_wire(groups))
            }
            UsageRead::DesignAgentGroups(since, until, since_ms, until_ms) => {
                let window = window_of(since.as_deref(), until.as_deref());
                let turns = TurnWindow { since_ms, until_ms };
                (
                    "usage:listDesignAgentGroups",
                    read_wire(history.list_design_agent_groups(window, turns)),
                )
            }
        }
    }

    async fn map(&self, method: &str, params: Value) -> Answered {
        match method {
            ReadGraphSnapshot::METHOD => {
                answer(params, async |request: ReadGraphSnapshot| {
                    self.graph(request.summary_names_on).snapshot(
                        &request.project_id,
                        &request.model_tag,
                        request.known_projection_key.as_deref(),
                    )
                })
                .await
            }
            RefreshGraph::METHOD => {
                answer(params, async |request: RefreshGraph| {
                    let graph = self.graph(request.summary_names_on);
                    Ok(graph.mark_dirty(
                        &request.project_id,
                        &request.model_tag,
                        request.dimensions,
                    ))
                })
                .await
            }
            RequestRegionNames::METHOD => {
                answer(params, async |request: RequestRegionNames| {
                    self.graph(request.summary_names_on)
                        .request_region_names(&request.project_id, request.urgent);
                    Ok(())
                })
                .await
            }
            _ => {
                answer(params, async |request: PrepareAnswer| {
                    let graph = self.graph(request.summary_names_on);
                    let tools = AnswerTools {
                        databases: &*self.host,
                        clock: &*self.tools.clock,
                        timer: &self.tools.timer,
                        zone: &self.tools.zone,
                    };
                    tools
                        .prepare(&request, |project_id| graph.projection(project_id))
                        .await
                })
                .await
            }
        }
    }

    async fn search(&self, method: &str, params: Value) -> Answered {
        match method {
            SearchConversations::METHOD => {
                answer(params, async |request: SearchConversations| {
                    let meaning = Meaning::of(request.query_vectors);
                    let search = ConversationSearch {
                        query: &request.query,
                        projects: &request.projects,
                        limit: request.k,
                        embed_wait_ms: None,
                        embedder: meaning.embedder(),
                        task_id: request.task_id.as_deref(),
                    };
                    let names = &*self.agent_names;
                    Ok(
                        search_conversation_memory(&search, &*self.host, names, &self.tools.timer)
                            .await?,
                    )
                })
                .await
            }
            SearchCommandTerminalConversations::METHOD => {
                answer(
                    params,
                    async |request: SearchCommandTerminalConversations| {
                        let found = self.host.open(&request.project_id).and_then(|database| {
                            database
                                .with(|connection| {
                                    Ok(search_command_terminal_conversations(
                                        connection,
                                        &request.query,
                                    ))
                                })
                                .ok()
                        });
                        Ok(found.unwrap_or_default())
                    },
                )
                .await
            }
            SearchCommits::METHOD => {
                answer(params, async |request: SearchCommits| {
                    let mut hits = Vec::new();
                    for project in &request.projects {
                        // A project that cannot be searched has nothing to add.
                        let found = self.host.open(&project.id).and_then(|database| {
                            database
                                .with(|connection| {
                                    let task_id = request.task_id.as_deref();
                                    search_commits(connection, &request.query, task_id, COMMIT_HITS)
                                })
                                .ok()
                        });
                        hits.extend(found.into_iter().flatten().map(|commit| ProjectCommitHit {
                            commit,
                            project_name: project.name.clone(),
                        }));
                    }
                    Ok(hits)
                })
                .await
            }
            ReadTaskKnowledge::METHOD => {
                answer(params, async |request: ReadTaskKnowledge| {
                    let database = self.host.open_or_fail(&request.project_id)?;
                    let limits = request.limits.map(Into::into).unwrap_or_default();
                    Ok(database.with(|connection| {
                        read_task_knowledge(
                            connection,
                            &request.task_ids,
                            limits,
                            &IndexedTaskRecords,
                        )
                    })?)
                })
                .await
            }
            _ => {
                answer(params, async |request: RankRelated| {
                    Ok(self.rank_related(request).await)
                })
                .await
            }
        }
    }

    /// `related.rank`: the tasks related to a text, with what a list of them shows.
    async fn rank_related(&self, request: RankRelated) -> RankedRelatedWork {
        let (host, project_id) = (&*self.host, &request.project_id);
        let excluded = request.exclude_task_id.as_deref();
        let is_wanted =
            |task_id: Option<&str>| excluded.is_none_or(|id| id.is_empty() || task_id != Some(id));
        let mut conversations = self.owners.nodes(host, project_id, &self.tools.timer);
        conversations.retain(|entry| is_wanted(entry.node.task_id.as_deref()));
        let nodes: Vec<RelatedWorkNode> = conversations
            .iter()
            .map(|entry| entry.node.clone())
            .collect();
        let mut record_only_tasks = board_record_tasks(host, project_id);
        record_only_tasks.retain(|record| excluded != Some(record.task_id.as_str()));
        let meaning = Meaning::of(request.query_vectors);
        let question = RelatedQuestion {
            question: &request.question,
            anchor_questions: &[],
            embedder: meaning.embedder(),
            embed_wait_ms: None,
            query_vectors: Some(&meaning.vectors),
            pinned_keys: &HashSet::new(),
            code: false,
            keyword_text: request.keyword_text.as_deref(),
        };
        let tools = RelatedWorkTools {
            names_code: &names_code_identifier,
            clock: &*self.tools.clock,
            timer: &self.tools.timer,
        };
        let related = search_related_work(
            &question,
            project_id,
            &nodes,
            &record_only_tasks,
            host,
            tools,
        )
        .await;
        let shown = &related.handed[..request
            .rows
            .unwrap_or(related.handed.len())
            .min(related.handed.len())];
        let handed: HashSet<&String> = shown.iter().flat_map(|task| &task.doc_keys).collect();
        let session_id_by_doc_key = conversations
            .iter()
            .filter(|entry| handed.contains(&entry.node.doc_key))
            .filter_map(|entry| Some((entry.node.doc_key.clone(), entry.session_id.clone()?)))
            .filter(|(_, session_id)| !session_id.is_empty())
            .collect();
        let mut facts_by_task_id = IndexMap::new();
        let mut summary_by_task_id = IndexMap::new();
        if request.with_extras {
            let task_ids = |count| {
                let ids = shown
                    .iter()
                    .take(count)
                    .filter_map(|task| task.task_id.clone());
                ids.filter(|id| !id.is_empty()).collect::<Vec<String>>()
            };
            let shown_ids: HashSet<String> = task_ids(shown.len()).into_iter().collect();
            facts_by_task_id = read_board_task_facts(host, project_id, &self.tools.zone)
                .into_iter()
                .filter(|facts| shown_ids.contains(&facts.task_id))
                .map(|facts| (facts.task_id.clone(), facts))
                .collect();
            let with_summary = task_ids(PASSAGES_SHOWN);
            // A list without summaries is still one.
            summary_by_task_id = host
                .open(project_id)
                .and_then(|database| {
                    database
                        .with(|connection| {
                            SummaryStore::new(connection).summaries_for(&with_summary)
                        })
                        .ok()
                })
                .unwrap_or_default();
        }
        RankedRelatedWork {
            related,
            session_id_by_doc_key,
            facts_by_task_id,
            summary_by_task_id,
        }
    }

    async fn upkeep(&self, method: &str, params: Value) -> Answered {
        let (host, clock) = (&*self.host, &*self.tools.clock);
        match method {
            CancelJob::METHOD => {
                answer(params, async |request: CancelJob| {
                    self.jobs.cancel(&request.job_id);
                    Ok(Value::Null)
                })
                .await
            }
            RebuildIndex::METHOD => {
                answer(params, async |request: RebuildIndex| {
                    Ok(upkeep::rebuild(
                        host,
                        &request.project_ids,
                        request.choice.as_ref(),
                    ))
                })
                .await
            }
            PlanRebuild::METHOD => {
                answer(params, async |request: PlanRebuild| {
                    Ok(KnowledgeGraphRebuildPlan {
                        summaries_to_rewrite: upkeep::plan_rebuild(
                            host,
                            &request.project_ids,
                            &request.choice,
                        ),
                    })
                })
                .await
            }
            ConvertLegacyTranscripts::METHOD => {
                answer(params, async |request: ConvertLegacyTranscripts| {
                    let job = self.jobs.begin(Some(&request.job_id));
                    let should_continue = self.may_go_on(&request.project_id, &job);
                    let transcripts = LegacyTranscripts {
                        databases: host,
                        clock,
                        should_continue: &should_continue,
                        is_closed: &|project_id| host.is_closed(project_id),
                    };
                    transcripts
                        .convert(&request.project_id, &request.other_project_ids)
                        .await
                })
                .await
            }
            MigrateVecLayout::METHOD => {
                answer(params, async |request: MigrateVecLayout| {
                    let job = self.jobs.begin(Some(&request.job_id));
                    let should_continue = self.may_go_on(&request.project_id, &job);
                    let moved = upkeep::migrate_vec_layout(
                        host,
                        &request.project_id,
                        clock,
                        should_continue,
                    )
                    .await?;
                    wire(&moved)
                })
                .await
            }
            _ => {
                answer(params, async |request: BuildIndexesWhenQuiet| {
                    let job = self.jobs.begin(Some(&request.job_id));
                    let should_continue = self.may_go_on(&request.project_id, &job);
                    let project_id = &request.project_id;
                    let timer = &self.tools.timer;
                    let built = upkeep::build_indexes_when_quiet(
                        host,
                        project_id,
                        clock,
                        timer,
                        should_continue,
                    )
                    .await?;
                    let built: Vec<Value> = built
                        .iter()
                        .map(|index| {
                            json!({
                                "name": index.name,
                                "ms": Number::new(index.ms),
                                "after": upkeep::after_of(index),
                            })
                        })
                        .collect();
                    Ok(json!({ "built": built }))
                })
                .await
            }
        }
    }

    async fn projects(&self, method: &str, params: Value) -> Answered {
        match method {
            CloseProject::METHOD => {
                answer(params, async |request: CloseProject| {
                    self.host.close(&request.project_id).await;
                    self.status.forget(&request.project_id);
                    self.owners.forget(&request.project_id);
                    self.graph.forget(&request.project_id);
                    Ok(())
                })
                .await
            }
            CheckWorkerAppNap::METHOD => {
                answer(params, async |_: CheckWorkerAppNap| {
                    Ok(self.host.app_nap_self_check())
                })
                .await
            }
            CheckpointProjects::METHOD => {
                answer(params, async |request: CheckpointProjects| {
                    let copies = request
                        .project_ids
                        .iter()
                        .map(|project_id| self.checkpoint(project_id));
                    Ok(futures_util::future::join_all(copies).await)
                })
                .await
            }
            ReadIndexStatus::METHOD => {
                answer(params, async |request: ReadIndexStatus| {
                    let vec_error = || self.host.vec_load_error();
                    Ok(self.status.read_all(&*self.host, &request, vec_error).await)
                })
                .await
            }
            ProjectSummaries::METHOD => {
                answer(params, async |request: ProjectSummaries| {
                    let rows = request.project_ids.into_iter().map(|project_id| {
                        let summary = self
                            .host
                            .open(&project_id)?
                            .with(|connection| {
                                RetrievalStore::new(connection).project_index_summary()
                            })
                            .ok()?;
                        Some(ProjectIndexSummaryRow {
                            project_id,
                            summary,
                        })
                    });
                    Ok(rows.collect())
                })
                .await
            }
            _ => Err(WorkerError::UnknownMethod(method.to_owned())),
        }
    }

    /// One project of `db.checkpoint`. None when it could not be copied.
    async fn checkpoint(&self, project_id: &str) -> Option<CheckpointedProject> {
        let row = self.host.checkpoint(project_id).await.ok()?;
        let copied = CheckpointedProject {
            project_id: project_id.to_owned(),
            wal_frames: row.map_or(0, |row| row.log),
            checkpointed: row.map_or(0, |row| row.checkpointed),
            busy: row.is_some_and(|row| row.busy != 0),
        };
        if self.tools.is_development {
            self.log_checkpoint(&copied).await;
        }
        Some(copied)
    }

    /// Logs a copy that did something else than the project's last one.
    async fn log_checkpoint(&self, copied: &CheckpointedProject) {
        let line = format!(
            "WAL {} pages, {} copied{}",
            copied.wal_frames,
            copied.checkpointed,
            if copied.busy { ", busy" } else { "" }
        );
        let mut logged = self.logged_checkpoints.lock().await;
        if logged.get(&copied.project_id) != Some(&line) {
            tracing::info!(
                "[retrieval] checkpoint {}: {line}",
                js::first_units(&copied.project_id, 8)
            );
            logged.insert(copied.project_id.clone(), line);
        }
    }
}

const fn window_of<'a>(since: Option<&'a str>, until: Option<&'a str>) -> UsageWindow<'a> {
    UsageWindow { since, until }
}

fn read_wire<T: Serialize, Failure: Into<WorkerError>>(read: Result<T, Failure>) -> Answered {
    wire(&read.map_err(Into::into)?)
}

/// The databases of a host, for a store that wants to own them.
pub(super) struct HostDatabases<'a, Host>(pub(super) &'a Host);

impl<Host: WorkerHost> kangentic_retrieval_index::store::connection::ProjectDatabases
    for HostDatabases<'_, Host>
{
    type Database = Host::Database;

    fn open(&self, project_id: &str) -> Option<Host::Database> {
        self.0.open(project_id)
    }
}

impl<Host: WorkerHost> WorkerDatabases for HostDatabases<'_, Host> {
    fn open_or_fail(&self, project_id: &str) -> Result<Host::Database, WorkerError> {
        self.0.open_or_fail(project_id)
    }
}
