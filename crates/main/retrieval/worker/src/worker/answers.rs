//! What an answer about the board is made from (`answer-prepare.ts`): the table of the tasks, the work related to the
//! question, and the summaries of the tasks that are handed over.

use std::collections::HashSet;

use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_retrieval_embedder::code::names_code_identifier;
use kangentic_retrieval_embedder::summary::store::SummaryStore;
use kangentic_retrieval_index::answer::answer_tasks::{
    AnswerTablePart, AnswerTaskTable, build_answer_task_table, merge_answer_task_tables,
};
use kangentic_retrieval_index::search::query_vectors::{PrecomputedEmbedder, QueryVectors};
use kangentic_retrieval_index::search::related_work::{
    ProjectNodes, ProjectRelatedWork, RelatedQuestion, RelatedWorkNode, RelatedWorkTools,
    board_record_tasks, read_board_task_facts, search_related_work, search_related_work_across,
    to_project_related_work,
};
use kangentic_retrieval_index::store::connection::{IndexDatabase, ProjectDatabases};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::types::Embedder;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_shared_types::{
    KnowledgeGraphGranularity, KnowledgeGraphNode, KnowledgeGraphProjection,
};
use serde::{Deserialize, Serialize};

use crate::error::WorkerError;

/// A project the answer is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerProject {
    pub id: String,
    pub name: String,
    pub ref_prefix: Option<String>,
}

/// `answer.prepare`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareAnswer {
    pub projects: Vec<AnswerProject>,
    pub granularity: KnowledgeGraphGranularity,
    /// The conversations the map shows. None is all of them.
    pub scope_doc_keys: Option<Vec<String>>,
    pub question: String,
    /// The earlier questions of the chat.
    pub anchor_questions: Vec<String>,
    /// The tasks its last answer was about.
    pub pinned_keys: Vec<String>,
    /// None searches by words alone.
    pub query_vectors: Option<QueryVectors>,
    /// Also looks for source code.
    pub code: bool,
    /// Whether the chat has a table already.
    pub primed: bool,
    pub summary_names_on: bool,
}

impl RetrievalRequest for PrepareAnswer {
    const METHOD: &'static str = "answer.prepare";
    type Answer = PreparedAnswer;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PreparedStatus {
    Ready,
    /// No project in question has a map yet.
    MapBuilding,
    /// There is nothing to answer from.
    NoRows,
}

/// A conversation of the map.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerNode {
    pub doc_key: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedAnswer {
    pub status: PreparedStatus,
    pub table: AnswerTaskTable,
    pub nodes_in_scope: Vec<AnswerNode>,
    pub related: ProjectRelatedWork,
    /// By `${projectId}:${taskId}`.
    pub summaries: IndexMap<String, String>,
}

/// What an answer is prepared with.
pub struct AnswerTools<'a, Databases> {
    pub databases: &'a Databases,
    pub clock: &'a dyn WorkClock,
    pub timer: &'a SyncWorkTimer,
    pub zone: &'a TimeZone,
}

struct Part<'a> {
    project: &'a AnswerProject,
    projection: Option<KnowledgeGraphProjection>,
}

impl Part<'_> {
    fn nodes(&self) -> &[KnowledgeGraphNode] {
        self.projection
            .as_ref()
            .map_or(&[], |projection| &projection.nodes)
    }
}

impl<Databases: ProjectDatabases> AnswerTools<'_, Databases> {
    /// `prepareAnswer`. `read_projection` gives a project's map.
    ///
    /// # Errors
    /// When a map cannot be read.
    pub async fn prepare(
        &self,
        request: &PrepareAnswer,
        read_projection: impl Fn(&str) -> Result<Option<KnowledgeGraphProjection>, WorkerError>,
    ) -> Result<PreparedAnswer, WorkerError> {
        let scope: Option<HashSet<String>> = request
            .scope_doc_keys
            .as_ref()
            .map(|keys| keys.iter().cloned().collect());
        let mut parts = Vec::new();
        for project in &request.projects {
            let projection = read_projection(&project.id)?;
            parts.push(Part {
                project,
                projection,
            });
        }
        let nothing = |status, table| PreparedAnswer {
            status,
            table,
            nodes_in_scope: Vec::new(),
            related: ProjectRelatedWork::default(),
            summaries: IndexMap::new(),
        };
        if parts.iter().all(|part| part.projection.is_none()) {
            let empty = AnswerTaskTable {
                rows: Vec::new(),
                dropped_tasks: 0,
                conversation_count: 0,
                scoped: scope.is_some(),
                earliest_ms: None,
                latest_ms: None,
                projects: None,
            };
            return Ok(nothing(PreparedStatus::MapBuilding, empty));
        }
        let table = self.table(request, &parts, scope.as_ref());
        if table.rows.is_empty() && !request.primed {
            return Ok(nothing(PreparedStatus::NoRows, table));
        }
        let is_in_scope = |node: &&KnowledgeGraphNode| {
            scope
                .as_ref()
                .is_none_or(|scope| scope.contains(&node.doc_key))
        };
        let projects: Vec<ProjectNodes> = parts
            .iter()
            .map(|part| ProjectNodes {
                project_id: part.project.id.clone(),
                nodes: part
                    .nodes()
                    .iter()
                    .filter(is_in_scope)
                    .map(related_node)
                    .collect(),
                // A map that shows only some conversations leaves out the tasks that have none.
                record_only_tasks: if scope.is_some() {
                    Vec::new()
                } else {
                    time_sync_work(self.timer, "answer:record-tasks", || {
                        board_record_tasks(self.databases, &part.project.id)
                    })
                },
            })
            .collect();
        let related = self.related(request, &projects).await;
        let summaries = time_sync_work(self.timer, "answer:summaries", || self.summaries(&related));
        let nodes_in_scope = parts
            .iter()
            .flat_map(|part| part.nodes().iter().filter(is_in_scope))
            .map(|node| AnswerNode {
                doc_key: node.doc_key.clone(),
                session_id: node.session_id.clone(),
                task_id: node.task_id.clone(),
            })
            .collect();
        Ok(PreparedAnswer {
            status: PreparedStatus::Ready,
            table,
            nodes_in_scope,
            related,
            summaries,
        })
    }

    fn table(
        &self,
        request: &PrepareAnswer,
        parts: &[Part<'_>],
        scope: Option<&HashSet<String>>,
    ) -> AnswerTaskTable {
        let mut tables: Vec<AnswerTablePart> = parts
            .iter()
            .map(|part| {
                let board = time_sync_work(self.timer, "answer:board-tasks", || {
                    read_board_task_facts(self.databases, &part.project.id, self.zone)
                });
                let clusterings = part
                    .projection
                    .as_ref()
                    .map_or(&[][..], |projection| &projection.clusterings);
                AnswerTablePart {
                    table: time_sync_work(self.timer, "answer:table", || {
                        build_answer_task_table(
                            part.nodes(),
                            clusterings,
                            request.granularity,
                            scope,
                            &board,
                        )
                    }),
                    project_id: part.project.id.clone(),
                    name: part.project.name.clone(),
                    ref_prefix: part.project.ref_prefix.clone(),
                }
            })
            .collect();
        if tables.len() == 1 {
            tables.remove(0).table
        } else {
            merge_answer_task_tables(&tables)
        }
    }

    async fn related(
        &self,
        request: &PrepareAnswer,
        projects: &[ProjectNodes],
    ) -> ProjectRelatedWork {
        let embedder = request.query_vectors.clone().map(PrecomputedEmbedder::from);
        let vectors: Vec<Vec<f32>> = request
            .query_vectors
            .iter()
            .flat_map(|vectors| &vectors.vectors)
            .map(|(_, vector)| vector.clone())
            .collect();
        let pinned_keys = request.pinned_keys.iter().cloned().collect();
        let question = RelatedQuestion {
            question: &request.question,
            anchor_questions: &request.anchor_questions,
            embedder: embedder.as_ref().map(|embedder| embedder as &dyn Embedder),
            embed_wait_ms: None,
            query_vectors: Some(&vectors),
            pinned_keys: &pinned_keys,
            code: request.code,
            keyword_text: None,
        };
        let tools = RelatedWorkTools {
            names_code: &names_code_identifier,
            clock: self.clock,
            timer: self.timer,
        };
        if let [project] = projects {
            let work = search_related_work(
                &question,
                &project.project_id,
                &project.nodes,
                &project.record_only_tasks,
                self.databases,
                tools,
            )
            .await;
            to_project_related_work(work, &project.project_id)
        } else {
            search_related_work_across(&question, projects, self.databases, tools).await
        }
    }

    fn summaries(&self, related: &ProjectRelatedWork) -> IndexMap<String, String> {
        let mut by_project: IndexMap<&str, Vec<String>> = IndexMap::new();
        for task in &related.handed {
            if let Some(task_id) = task.task.task_id.as_ref().filter(|id| !id.is_empty()) {
                by_project
                    .entry(&task.project_id)
                    .or_default()
                    .push(task_id.clone());
            }
        }
        let mut found = IndexMap::new();
        for (project_id, task_ids) in by_project {
            let Some(database) = self.databases.open(project_id) else {
                continue;
            };
            // An answer without a summary is still one.
            let summaries = database
                .with(|connection| SummaryStore::new(connection).summaries_for(&task_ids))
                .unwrap_or_default();
            for (task_id, summary) in summaries {
                found.insert(format!("{project_id}:{task_id}"), summary);
            }
        }
        found
    }
}

fn related_node(node: &KnowledgeGraphNode) -> RelatedWorkNode {
    RelatedWorkNode {
        doc_key: node.doc_key.clone(),
        task_id: node.task_id.clone(),
        display_id: node.display_id,
        title: node.title.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use kangentic_config::config::{AppPaths, LaunchEnvironment};
    use kangentic_config::databases::{DatabaseHandle, Databases, ProjectAccess};
    use kangentic_config::disk::LocalDisk;
    use kangentic_database::SystemStamps;
    use kangentic_retrieval_index::store::connection::ProjectDatabases;
    use kangentic_retrieval_index::store::write_budget::SystemWorkClock;
    use serde_json::{Value, json};

    use super::*;
    use crate::error::{WorkerDatabases, WorkerError};

    /// The app's databases, which have the project `p` alone.
    struct OnlyP(Databases);

    impl ProjectDatabases for OnlyP {
        type Database = DatabaseHandle;

        fn open(&self, project_id: &str) -> Option<DatabaseHandle> {
            let id = (project_id == "p").then_some(project_id)?;
            self.0.project(id).ok().map(|project| project.handle())
        }
    }

    impl WorkerDatabases for OnlyP {
        fn open_or_fail(&self, project_id: &str) -> Result<DatabaseHandle, WorkerError> {
            self.open(project_id)
                .ok_or_else(|| WorkerError::ProjectClosed(project_id.to_owned()))
        }
    }

    fn handed(project_id: &str, task_id: Value) -> Value {
        json!({
            "key": "k", "taskId": task_id, "displayId": null, "title": "T", "score": 1.0, "relevance": 1.0,
            "strength": 1.0, "matches": 1, "firstMs": null, "lastMs": null, "docKeys": [], "bestChunkId": null,
            "sessionId": null, "turnUuid": null, "projectId": project_id,
        })
    }

    /// `answer-prepare.ts`: a summary goes by its project and task.
    #[test]
    fn the_summaries_of_the_handed_tasks_come_with_the_answer() {
        let folder = tempfile::tempdir().unwrap();
        let text = |path: &std::path::Path| path.to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(text(&folder.path().join("data"))),
            app_data: Some(text(&folder.path().join("settings"))),
            home: text(folder.path()),
        })
        .unwrap();
        let databases = OnlyP(Databases::new(
            paths,
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let project = databases.0.project("p").unwrap();
        project
            .execute_batch(
                "INSERT INTO memory_task_summaries (task_id, summary, input_hash, agent, created_at)
                   VALUES ('t', 'It is kept.', 'h', 'a', '2026-01-01T00:00:00.000Z')",
            )
            .unwrap();

        let related: ProjectRelatedWork = serde_json::from_value(json!({
            "ranked": [],
            "handed": [handed("p", json!("t")), handed("p", Value::Null), handed("gone", json!("t"))],
            "passages": {}, "code": [], "semantic": false, "elapsedMs": 0,
        }))
        .unwrap();
        let timer: SyncWorkTimer = Arc::new(|_, _| {});
        let zone = TimeZone::UTC;
        let tools = AnswerTools {
            databases: &databases,
            clock: &SystemWorkClock,
            timer: &timer,
            zone: &zone,
        };
        assert_eq!(
            json!(tools.summaries(&related)),
            json!({ "p:t": "It is kept." })
        );
    }
}
