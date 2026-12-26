//! The two processes the search has, as in the original: the one that reads and writes the index, and the one that holds
//! the model of the search by meaning. Each is this program again, with another word.
//!
//! A worker finds the data folder as the core did, because it gets the same variables. It ends once its input closes,
//! so none outlives the core. Outside the test container a worker that hangs is ended in that way too, and nothing is
//! killed.

use std::io;
use std::process::ExitCode;
use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_embeddings::embedder::EmbedWorkerLauncher;
use kangentic_embeddings::embedder::worker::{open_onnx_model, run_embed_worker};
use kangentic_run_guard::RunGuard;
use kangentic_search_index::retrieval_client::RetrievalWorkerLauncher;
use kangentic_search_worker::agents::WorkerAgents;
use kangentic_search_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_search_worker::worker::process::{WorkerSetup, run_search_worker};
use kangentic_shared_types::Number;
use serde_json::Value;

use kangentic_search_worker::worker::development::MakeDevelopmentMethods;

use super::agents::{AgentSide, NothingStarts};
use super::desk::{Desk, app_paths};
use super::starting::Starting;
use crate::dev::IS_DEV;
use crate::error::AppError;

#[cfg(feature = "devtools")]
mod developer;
#[cfg(test)]
mod tests;

/// What starts the two. Making it starts nothing.
pub struct Workers {
    pub search: Arc<dyn RetrievalWorkerLauncher>,
    pub embed: Arc<dyn EmbedWorkerLauncher>,
    /// Waits for what still has a database open.
    pub wait: Arc<dyn Fn() + Send + Sync>,
}

impl Workers {
    #[cfg(not(test))]
    pub fn new(desk: &Desk, starting: &Starting) -> io::Result<Self> {
        use kangentic_embeddings::embedder::EmbedWorkerProgram;
        use kangentic_search_worker::launcher::SearchWorkerProgram;

        use crate::command::{EMBED_WORKER, SEARCH_WORKER};

        let program = std::env::current_exe()?;
        let kills = starting.in_box.is_some();
        Ok(Self {
            search: Arc::new(SearchWorkerProgram {
                program: program.clone(),
                arguments: vec![SEARCH_WORKER.into()],
                runtime: desk.runtime.clone(),
                kills,
            }),
            embed: Arc::new(EmbedWorkerProgram {
                program,
                arguments: vec![EMBED_WORKER.into()],
                kills,
            }),
            // They let go of everything when they end.
            wait: Arc::new(|| {}),
        })
    }

    /// The program of a test is not the app, so the index is kept by a thread and there is no model.
    #[cfg(test)]
    pub fn new(desk: &Desk, starting: &Starting) -> io::Result<Self> {
        let here = Arc::new(tests::WorkerHere::new(desk.databases.paths(), starting));
        Ok(Self {
            search: here.clone(),
            embed: Arc::new(tests::NoWorker),
            wait: Arc::new(move || here.wait()),
        })
    }
}

/// Becomes the worker with the index. It comes back only when it could not begin.
pub fn become_search_worker(guard: &RunGuard) -> Result<ExitCode, AppError> {
    let setup = search_setup(guard)?;
    run_search_worker(move || setup)
}

/// Becomes the worker with the model.
pub fn become_embed_worker() -> ! {
    run_embed_worker(open_onnx_model())
}

/// What only a build for developers can ask the index.
#[cfg(feature = "devtools")]
#[expect(clippy::unnecessary_wraps, reason = "any other build has none")]
fn development() -> Option<MakeDevelopmentMethods> {
    Some(Box::new(developer::methods))
}

#[cfg(not(feature = "devtools"))]
fn development() -> Option<MakeDevelopmentMethods> {
    None
}

fn search_setup(guard: &RunGuard) -> Result<WorkerSetup, AppError> {
    let paths = app_paths(guard)?;
    let folder = paths.config_dir().to_owned();
    let started = Starting::new(guard, &folder).and_then(|starting| {
        let agents = AgentSide::new(&starting, &folder, Arc::new(NothingStarts))?;
        Ok((starting, agents))
    });
    let (starting, agents) = started.map_err(AppError::io("the search cannot open its data folder"))?;
    Ok(WorkerSetup {
        agents: WorkerAgents {
            registry: agents.registry,
            places: agents.targets,
        },
        paths,
        phones: Arc::new(NoPhones),
        off_main: starting.off_main,
        platform: Platform::current(),
        is_development: IS_DEV,
        development: development(),
    })
}

/// No phone is paired with the core, so nobody asks for these. #104 connects the link to the phones.
struct NoPhones;

impl PhoneTranscripts for NoPhones {
    fn window(&self, _: &ResolvedTaskTranscript, _: Option<Number>, _: Option<Number>) -> Value {
        Value::Null
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        Box::new(Self)
    }
}

impl PhoneSync for NoPhones {
    fn seed(&mut self, _conversation: &ResolvedTaskTranscript) {}

    fn diff(&mut self, _conversation: &ResolvedTaskTranscript) -> Vec<Value> {
        Vec::new()
    }
}
