//! Made-up conversations around six subjects, for a Knowledge Graph that is there at once.

use kangentic_db_repositories::{SessionRepository, SwimlaneRepository, TaskRepository};
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_shared_content::retrieval::embedding_models::resolve_embedding_model;
use kangentic_shared_domain::js;
use kangentic_shared_types::{DevSeedKnowledgeGraphOptions, DevSeedKnowledgeGraphResult, Number};
use serde_json::json;
use sha1::{Digest, Sha1};

use super::vectors::{
    CHUNK_NOISE, CLUSTER_NOISE, EMBEDDING_BACKLOG_CHUNKS, SeededRandom, cluster_centroids,
    jitter_unit_vector, pending_chunk_counts,
};
use super::{
    CurrentProject, EndedSession, SeedDocument, SeedError, Seeds, WriteDocuments, create_task,
    pick, refused, todo_lane, whole,
};
use crate::app_data::AppData;
use crate::blocking;

pub(super) const CORPUS: &str = "conversation";
const DESCRIPTION: &str = "Throwaway task backing seeded Knowledge Graph conversations. Created by the Test Harness \"Seed Knowledge Graph\" button.";

struct Topic {
    label: &'static str,
    words: [&'static str; 8],
}

#[rustfmt::skip]
const TOPICS: [Topic; 6] = [
    Topic { label: "terminal", words: ["terminal", "pty", "shell", "xterm", "scrollback", "resize", "conpty", "session"] },
    Topic { label: "database", words: ["sqlite", "migration", "schema", "repository", "query", "index", "transaction", "column"] },
    Topic { label: "renderer", words: ["react", "zustand", "render", "component", "hook", "store", "layout", "overlay"] },
    Topic { label: "agent", words: ["agent", "adapter", "spawn", "claude", "prompt", "permission", "model", "cli"] },
    Topic { label: "git", words: ["git", "worktree", "branch", "commit", "rebase", "diff", "merge", "remote"] },
    Topic { label: "packaging", words: ["electron", "builder", "installer", "notarize", "sign", "bundle", "asar", "release"] },
];

const DOCUMENTS: usize = 240;
const CHUNKS_PER_DOCUMENT: usize = 12;
const SESSIONS_PER_TASK: usize = 3;
const WORDS_PER_CHUNK: usize = 40;
const RANDOM_SEED: u32 = 0x9e37_79b9;

/// Goes round the subjects.
fn topic(index: usize) -> &'static Topic {
    let [first, ..] = &TOPICS;
    TOPICS.get(index % TOPICS.len()).unwrap_or(first)
}

/// `makeChunkText(clusterIndex, documentIndex, seq, random)`
fn chunk_text(cluster: usize, document: usize, seq: usize, random: &mut SeededRandom) -> String {
    let Topic { label, words } = topic(cluster);
    let mut chosen = Vec::with_capacity(WORDS_PER_CHUNK);
    for _ in 0..WORDS_PER_CHUNK {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "below the eight words, and never below zero"
        )]
        let index = (random.next() * 8.0) as usize;
        chosen.extend(words.get(index));
    }
    let chosen: Vec<&str> = chosen.into_iter().copied().collect();
    let words = chosen.join(" ");
    format!("[DEV SEED] {label} conversation {document}, chunk {seq}. {words}")
}

struct Plan {
    documents: usize,
    chunks_per_document: usize,
    /// For each document, oldest first.
    pending: Vec<usize>,
    dimensions: usize,
}

impl Seeds {
    /// The handler of `DEV_SEED_KNOWLEDGE_GRAPH`: seeds the project on screen, and builds its map.
    ///
    /// # Errors
    /// When no project is open, it has no To Do column, or a database or the index fails.
    pub async fn knowledge_graph(
        &self,
        options: &DevSeedKnowledgeGraphOptions,
    ) -> Result<DevSeedKnowledgeGraphResult, SeedError> {
        let project = (self.parts.app.current_project())
            .ok_or_else(|| refused("Open a project first to seed the knowledge graph"))?;
        let documents = options.document_count.map_or(DOCUMENTS, whole);
        let chunks_per_document = options
            .chunks_per_document
            .map_or(CHUNKS_PER_DOCUMENT, whole);
        let backlog = options
            .embedding_backlog
            .map_or(EMBEDDING_BACKLOG_CHUNKS, whole);
        let mut pending = pending_chunk_counts(&vec![chunks_per_document; documents], backlog);
        pending.reverse();
        let model = resolve_embedding_model(self.parts.app.embedding_model().as_deref());
        let plan = Plan {
            documents,
            chunks_per_document,
            pending,
            dimensions: model.dimensions,
        };

        let (app, now) = (self.parts.clones.parts().app.clone(), self.now());
        let project_id = project.id.clone();
        let (tasks, written) = blocking(move || write_board(&app, &project, &plan, &now)).await?;
        let index = &self.parts.index;
        let written = index
            .write_documents(WriteDocuments {
                project_id,
                dimensions: model.dimensions,
                model_tag: model.model_tag.to_owned(),
                documents: written,
            })
            .await?;
        // The project on screen by now, as in the original.
        if let Some(project) = self.parts.app.current_project() {
            index.build_graph_now(&project.id).await?;
            index.mark_dirty(&project.id);
        }
        Ok(DevSeedKnowledgeGraphResult {
            documents: documents.into(),
            chunks: written.chunks.into(),
            pending_chunks: written.pending_chunks.into(),
            clusters: Number::from(TOPICS.len()),
            tasks: tasks.into(),
            dimensions: model.dimensions.into(),
            model_tag: model.model_tag.to_owned(),
        })
    }
}

/// The tasks and sessions first, so that no document is in the index without its session. Answers how many tasks
/// there are, and the documents.
fn write_board(
    app: &AppData,
    project: &CurrentProject,
    plan: &Plan,
    now: &str,
) -> Result<(usize, Vec<SeedDocument>), SeedError> {
    let database = app.databases.project(&project.id)?;
    let lane = todo_lane(
        &SwimlaneRepository::new(&database, &*app.stamps),
        "No To Do column to seed knowledge-graph tasks into",
    )?;
    let tasks = TaskRepository::new(&database, &*app.stamps);
    let sessions = SessionRepository::new(&database, &*app.stamps);
    let mut random = SeededRandom::new(RANDOM_SEED);
    let centroids = cluster_centroids(TOPICS.len(), plan.dimensions, &mut random);

    let mut task_ids = Vec::new();
    for index in 0..plan.documents.div_ceil(SESSIONS_PER_TASK).max(1) {
        let label = topic(index).label;
        let side = if index % 2 == 0 {
            "backend"
        } else {
            "frontend"
        };
        let title = format!("[DEV SEED] {label} work {}", index + 1);
        let labels = [label.to_owned(), side.to_owned()];
        task_ids.push(create_task(&tasks, &title, DESCRIPTION, &lane, Some(&labels))?.id);
    }

    let mut documents = Vec::with_capacity(plan.documents);
    for (document, pending) in plan.pending.iter().enumerate() {
        let task = (document / SESSIONS_PER_TASK) % task_ids.len();
        let cluster = task % TOPICS.len();
        let (Some(task_id), Some(centroid)) = (task_ids.get(task), centroids.get(cluster)) else {
            continue;
        };
        let (session_id, agent_session_id) = (app.stamps.new_id(), app.stamps.new_id());
        let session = EndedSession {
            id: session_id.clone(),
            task_id,
            session_type: "claude_agent",
            agent_session_id: Some(&agent_session_id),
            cwd: &project.path,
            now,
        };
        sessions.insert(session.input())?;
        let vector = jitter_unit_vector(centroid, CLUSTER_NOISE, &mut random);
        let count = |count: usize| i64::try_from(count).unwrap_or_default();
        let chunk = |seq| {
            let text = chunk_text(cluster, document, seq, &mut random);
            ChunkInput {
                seq: count(seq),
                content_hash: hex(&Sha1::digest(&text)),
                token_estimate: count(text.len().div_ceil(4)),
                role: pick(&["user", "assistant"], seq)
                    .unwrap_or_default()
                    .to_owned(),
                text,
                ts_start: None,
                ts_end: None,
                turn_uuid_start: None,
                turn_uuid_end: None,
            }
        };
        let chunks: Vec<ChunkInput> = (0..plan.chunks_per_document).map(chunk).collect();
        let embedded = plan.chunks_per_document - pending;
        let vectors = (0..plan.chunks_per_document)
            .map(|seq| {
                (seq < embedded).then(|| jitter_unit_vector(&vector, CHUNK_NOISE, &mut random))
            })
            .collect();
        documents.push(SeedDocument {
            corpus: CORPUS,
            agent_session_id,
            session_id,
            task_id: task_id.clone(),
            meta_json: js::stringify(
                &json!({ "devSeed": "knowledge-graph", "cluster": topic(cluster).label }),
            ),
            chunks,
            vectors,
        });
    }
    Ok((task_ids.len(), documents))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_text_of_a_chunk_as_the_original_does() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "seed-chunk-text") {
            let mut random = SeededRandom::new(case.argument(3));
            let text = chunk_text(
                case.argument(0),
                case.argument(1),
                case.argument(2),
                &mut random,
            );
            let hash = hex(&Sha1::digest(&text));
            case.assert_returns(&(text, hash));
        }
    }
}
