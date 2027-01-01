//! A search over projects with no rows, and an index with nothing in it.

use std::sync::Arc;

use futures_util::FutureExt;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_mcp_http::tools::answer_searches::AnswerSearches;
use kangentic_agent_mcp_http::tools::search_tools::SearchTools;
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::Later;
use kangentic_database::SystemStamps;
use kangentic_git_worktrees::state::search_core::SearchParts;
use kangentic_retrieval_index::search::retrieval_queries::{RankedRelatedWork, RetrievalQueries};
use kangentic_retrieval_index::types::{EmbedOptions, Embedded, Embedder};
use kangentic_retrieval_index::worker::calls::{CallError, CallTimeout, RetrievalCalls};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::world::Log;

/// The app of these tests has no model. Its world names one all the same.
pub struct Model {
    pub answers: String,
    pub log: Log,
}

impl Embedder for Model {
    fn embed(&self, _: Vec<String>, _: EmbedOptions) -> Later<Embedded> {
        self.log.push(json!("embeds"));
        panic!("there is no model {}", self.answers)
    }
    fn dimensions(&self) -> usize {
        0
    }
    fn model_tag(&self) -> &str {
        &self.answers
    }
    fn noise_floor(&self) -> f64 {
        0.0
    }
}

struct EmptyIndex;

impl RetrievalCalls for EmptyIndex {
    fn send(
        &self,
        method: &'static str,
        _: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        let answer = match method {
            "related.rank" => json!(RankedRelatedWork::default()),
            _ => json!([]),
        };
        async { Ok(answer) }.boxed()
    }
    fn notify_running(&self, _: &'static str, _: Value) {}
    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// Its databases are in `folder`.
pub fn empty_search(folder: &TempDir) -> SearchTools {
    let folder = folder.path().to_str().unwrap();
    let paths = AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(format!("{folder}/data")),
        app_data: Some(format!("{folder}/settings")),
        home: folder.to_owned(),
    });
    let databases = Databases::new(
        paths.unwrap(),
        Arc::new(LocalDisk),
        Arc::new(SystemStamps),
        ProjectAccess::Owner,
    );
    SearchTools {
        everything: SearchParts {
            databases: Arc::new(databases),
            disk: Arc::new(SystemFiles),
            platform: Platform::current(),
            agent_paths_of: Arc::new(|path, _| panic!("no session was found in {path}")),
            events_path_of: Arc::new(str::to_owned),
            agent_name_of: Arc::new(|_| None),
        },
        queries: RetrievalQueries::new(Arc::new(EmptyIndex), Arc::new(|| ())),
        answers: Arc::new(AnswerSearches::new()),
        caller_session_id: None,
    }
}
