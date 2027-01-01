//! The messages that fill a preview with made-up data, for the test bridge on its page. Only a preview has them.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_core::registry::AgentRegistry;
use kangentic_artifacts::artifacts::linking::ArtifactLinks;
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::outside::TaskLocks;
use kangentic_artifacts::service::LocalArtifacts;
use kangentic_config::config::{ConfigManager, app_config};
use kangentic_devtools::app_data::AppData;
use kangentic_devtools::preview::clones::{PreviewCloneError, PreviewClones};
use kangentic_devtools::scroll_latency::HostError;
use kangentic_devtools::seed::artifacts::ArtifactSeeds;
use kangentic_devtools::seed::{
    CurrentProject, MirrorIndex, SeedApp, SeedIndex, SeededTurns, Seeds, WriteDocuments,
    WrittenChunks,
};
use kangentic_devtools_screens::messages::{
    CreateEphemeralProject, SeedArtifacts, SeedGitChanges, SeedKnowledgeGraph,
    SeedKnowledgeGraphReal, SeedLargeConversation, SeedUsageData, SimulateLowMemory,
};
use kangentic_devtools_screens::worker::{
    self as messages, BuildGraphNow, PurgeCorpora, RecordTurns,
};
use kangentic_diagnostics::memory::host_memory::HostMemory;
use kangentic_ipc_handlers::app::{Failure, OpenProject as _};
use kangentic_ipc_handlers::register_all::messages::{Answering, Answers};
use kangentic_ipc_session_handlers::app_thread::AppThread;
use kangentic_retrieval_embedder::embedder::CentralEmbedEngine;
use kangentic_retrieval_index::remote_targets::RemoteTargets;
use kangentic_retrieval_index::retrieval_service::{EmbedEngine, RetrievalService};
use kangentic_retrieval_index::retrieval_service::{IndexSweep, IndexSweepSteps};
use kangentic_retrieval_index::search::corpora::IndexCorpus;
use kangentic_retrieval_index::worker::calls::{CallTimeout, RetrievalRequest, call};
use kangentic_retrieval_index::worker::retrieval_client::RetrievalClient;
use kangentic_shared_types::Project;
use kangentic_window_api::messages::dev::SeedKnowledgeGraphDemo;
use kangentic_workflows::Workflows;

use super::inspected::OnDesk;
use crate::shared::OpenNow;
use crate::startup::app_program::carries_on;
use crate::thread::Registry;

/// The app, for a seeder.
pub struct AppForSeeds {
    pub open: OpenNow,
    pub settings: ConfigManager,
    pub agents: Arc<AgentRegistry>,
    pub desk: AppThread<OnDesk>,
}

impl SeedApp for AppForSeeds {
    fn current_project(&self) -> Option<CurrentProject> {
        Some(CurrentProject {
            id: self.open.id()?,
            path: self.open.path()?,
        })
    }

    fn embedding_model(&self) -> Option<String> {
        app_config(&self.settings.load())
            .knowledge_graph?
            .local_model
    }

    fn session_type(&self, agent: &str) -> Option<String> {
        let adapter = self.agents.get(agent)?;
        Some(adapter.facts().session_type.to_owned())
    }

    fn mcp_token(&self) -> Option<String> {
        // Every project's address has the one token of this launch.
        let id = self.open.id().unwrap_or_default();
        let connection = self.desk.ask(move |here| here.connection(&id)).flatten()?;
        Some(connection.token.0)
    }

    fn mcp_url(&self, project_id: &str) -> Option<String> {
        let id = project_id.to_owned();
        let connection = self.desk.ask(move |here| here.connection(&id)).flatten()?;
        Some(connection.url)
    }
}

/// The index of the app, which its worker writes.
pub struct IndexForSeeds {
    pub calls: RetrievalClient,
    pub index: Arc<RetrievalService>,
    pub engine: Arc<CentralEmbedEngine>,
}

impl IndexForSeeds {
    /// A seed takes as long as it takes.
    async fn ask<Request: RetrievalRequest>(
        &self,
        request: Request,
    ) -> Result<Request::Answer, HostError> {
        let asked = call(&self.calls, &request, CallTimeout::Never);
        asked.await.map_err(|error| HostError(error.to_string()))
    }
}

#[async_trait]
impl SeedIndex for IndexForSeeds {
    async fn write_documents(&self, write: WriteDocuments) -> Result<WrittenChunks, HostError> {
        let written = self.ask(messages::WriteDocuments::from(write)).await?;
        Ok(written.into())
    }

    async fn mirror_index(&self, mirror: MirrorIndex) -> Result<WrittenChunks, HostError> {
        let written = self.ask(messages::MirrorIndex::from(mirror)).await?;
        Ok(written.into())
    }

    async fn record_turns(
        &self,
        project_id: &str,
        sessions: Vec<SeededTurns>,
    ) -> Result<(), HostError> {
        self.ask(RecordTurns {
            project_id: project_id.to_owned(),
            sessions: sessions.into_iter().map(Into::into).collect(),
        })
        .await
    }

    async fn build_graph_now(&self, project_id: &str) -> Result<(), HostError> {
        let project_id = project_id.to_owned();
        self.ask(BuildGraphNow { project_id }).await.map(drop)
    }

    async fn sweep_tasks(&self, project_id: &str) -> Result<(), HostError> {
        self.ask(IndexSweep {
            project_id: project_id.to_owned(),
            job_id: None,
            steps: IndexSweepSteps {
                tasks: true,
                ..IndexSweepSteps::default()
            },
            remote_targets: RemoteTargets::default(),
        })
        .await
        .map(drop)
    }

    async fn purge_commits(&self, project_id: &str) -> Result<(), HostError> {
        self.ask(PurgeCorpora {
            project_id: project_id.to_owned(),
            corpora: vec![IndexCorpus::Commit],
        })
        .await
    }

    fn mark_dirty(&self, project_id: &str) {
        EmbedEngine::mark_dirty(&*self.engine, project_id);
    }

    fn refresh_records(&self, project_id: &str) {
        self.index.refresh_records(project_id);
    }
}

/// What the seeder of artifacts works with, but for the folder of the preview.
pub struct ArtifactsForSeeds {
    pub data: AppData,
    pub locks: Arc<dyn TaskLocks>,
    pub links: Arc<ArtifactLinks>,
    pub artifacts: LocalArtifacts,
    pub conversions: Arc<FileConversions>,
}

/// All that fills a preview.
pub struct PreviewFiller {
    pub seeds: Arc<Seeds>,
    pub clones: PreviewClones,
    pub artifacts: ArtifactsForSeeds,
    pub memory: Arc<HostMemory>,
    pub workflows: Rc<Workflows>,
    /// The folder the preview was started for, once the start has it.
    pub folder: OnceCell<String>,
}

impl PreviewFiller {
    fn folder(&self) -> Result<String, Failure> {
        let folder = self.folder.get().cloned();
        folder.ok_or_else(|| "The app is not initialized yet.".into())
    }

    /// The projects that another core of this preview has made already.
    fn made_before(&self) -> Result<HashSet<String>, PreviewCloneError> {
        if !carries_on() {
            return Ok(HashSet::new());
        }
        let projects = self
            .artifacts
            .data
            .with_projects(|projects| projects.list())?;
        Ok(projects.into_iter().map(|project| project.id).collect())
    }

    fn artifact_seeds(&self, worktree: String) -> ArtifactSeeds {
        let from = &self.artifacts;
        let links = Arc::clone(&from.links);
        ArtifactSeeds {
            data: from.data.clone(),
            locks: Arc::clone(&from.locks),
            announce: Box::new(move |project, task| links.announce_changed(project, task)),
            artifacts: from.artifacts.clone(),
            conversions: Arc::clone(&from.conversions),
            disk: Arc::new(SystemFiles),
            platform: Platform::current(),
            worktree,
        }
    }

    /// Turning it on tells the workflows at once. The next sample can be a minute away.
    fn simulate_low_memory(&self, is_on: bool) {
        self.memory.set_simulated_low(is_on);
        if let Some(sample) = self.memory.last_sample().filter(|_| is_on) {
            self.workflows
                .note_memory_sample(&self.memory.as_read(&sample));
        }
    }
}

/// The clones are counted from one, by a core that carries on too, and one that is there is given back as it is. So this goes
/// past those. Each gets the board of its commit again, as after a restart.
async fn next_clone<Made>(
    there: &HashSet<String>,
    clone: impl Fn() -> Made,
) -> Result<Project, PreviewCloneError>
where
    Made: Future<Output = Result<Project, PreviewCloneError>>,
{
    loop {
        let project = clone().await?;
        if !there.contains(&project.id) {
            return Ok(project);
        }
    }
}

/// One answer that needs the seeds.
fn seeded<T: 'static, E: Into<Failure>, Work: Future<Output = Result<T, E>> + 'static>(
    work: Work,
) -> Answering<T> {
    Box::pin(async move { work.await.map_err(Into::into) })
}

/// Registers the messages. A core that is no preview does not know them.
pub fn answer(to: &mut Registry, filler: &Rc<PreviewFiller>) {
    let from = Rc::clone(filler);
    to.answer(move |_, _: CreateEphemeralProject| {
        let from = Rc::clone(&from);
        Box::pin(async move {
            let (folder, there) = (from.folder()?, from.made_before()?);
            Ok(next_clone(&there, || from.clones.create_and_fill(&folder)).await?)
        })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedGitChanges| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.git_changes(&asked.target_paths).await })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedLargeConversation| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.large_conversation(asked.count).await })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedUsageData| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.usage_data(asked.days).await })
    });
    let from = Rc::clone(filler);
    to.answer(move |_, asked: SeedArtifacts| {
        let from = Rc::clone(&from);
        Box::pin(async move {
            let seeds = from.artifact_seeds(from.folder()?);
            Ok(seeds.seed(&asked.project_id, &asked.task_id).await?)
        })
    });
    let from = Rc::clone(filler);
    to.answer(move |_, asked: SimulateLowMemory| {
        from.simulate_low_memory(asked.on);
        Box::pin(async { Ok(()) })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedKnowledgeGraph| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.knowledge_graph(&asked.options).await })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedKnowledgeGraphReal| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.knowledge_graph_from_real_index(asked.options).await })
    });
    let seeds = Arc::clone(&filler.seeds);
    to.answer(move |_, asked: SeedKnowledgeGraphDemo| {
        let seeds = Arc::clone(&seeds);
        seeded(async move { seeds.knowledge_graph_demo(&asked.plan) })
    });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use serde_json::json;

    use super::*;

    fn project(number: u32) -> Project {
        let nothing = json!(null);
        let project = json!({
            "id": format!("id-{number}"), "name": format!("Project {number}"), "path": "/mock", "position": number,
            "github_url": nothing, "default_agent": "mock", "default_model": nothing, "default_effort": nothing,
            "group_id": nothing, "last_opened": "", "created_at": "",
        });
        serde_json::from_value(project).unwrap()
    }

    /// The name of the project that a press of the button gives.
    async fn pressed(count: &Cell<u32>, there: &[&str]) -> String {
        let there = there.iter().map(|id| (*id).to_owned()).collect();
        let clone = || {
            count.set(count.get() + 1);
            let number = count.get();
            async move { Ok(project(number)) }
        };
        next_clone(&there, clone).await.unwrap().name
    }

    #[tokio::test]
    async fn a_core_that_carries_on_makes_a_new_project() {
        let count = Cell::new(0);
        assert_eq!(pressed(&count, &["id-1", "id-2"]).await, "Project 3");
        assert_eq!(
            pressed(&count, &["id-1", "id-2", "id-3"]).await,
            "Project 4"
        );
        // The first core of a preview counts on, whatever is there.
        assert_eq!(pressed(&Cell::new(2), &[]).await, "Project 3");
    }
}
