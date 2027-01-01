//! `kangentic_search`, over real rows and the index of `fixtures/record/search.ts`.

use std::sync::Arc;

use futures_util::FutureExt;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::platform::Platform;
use kangentic_agent_mcp_http::Toolbox;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::tools::answer_searches::{AnswerSearchEvent, AnswerSearches};
use kangentic_agent_mcp_http::tools::search_tools::{
    self, SearchScope, SearchTools, facts_inline, format_hits, format_ranked_tasks_for_agents,
    format_related_tasks, search_argument_refusal,
};
use kangentic_config::config::{AppPaths, LaunchEnvironment};
use kangentic_config::databases::{Databases, ProjectAccess};
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::Later;
use kangentic_database::SystemStamps;
use kangentic_git_worktrees::state::search_core::SearchParts;
use kangentic_git_worktrees::state::worktree_list::AgentPaths;
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::search::retrieval_queries::{RankedRelatedWork, RetrievalQueries};
use kangentic_retrieval_index::types::{EmbedError, EmbedOptions, Embedded, Embedder};
use kangentic_retrieval_index::worker::calls::{
    CallError, CallTimeout, RetrievalCalls, WorkerFailure,
};
use kangentic_shared_types::{SearchHit, ValueLocation};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::world::{Agent, Log, World};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

/// The search worker, which answers what the case says.
struct Worker {
    index: Value,
    log: Log,
}

fn failure(fails: &Value) -> CallError {
    let text = |name: &str| fails[name].as_str().map(str::to_owned);
    CallError::Failed(WorkerFailure {
        message: text("message").unwrap(),
        name: text("name"),
        code: text("code"),
    })
}

impl RetrievalCalls for Worker {
    fn send(
        &self,
        method: &'static str,
        params: Value,
        _: CallTimeout,
    ) -> Later<Result<Value, CallError>> {
        self.log.push(json!({ "ask": method, "params": params }));
        let answer = match self.index.get(method) {
            Some(Value::Null) => Err(CallError::Unavailable("gone".to_owned())),
            Some(answer) if answer.get("fails").is_some() => Err(failure(&answer["fails"])),
            Some(answer) => Ok(answer.clone()),
            None if method == "related.rank" => Ok(json!(RankedRelatedWork::default())),
            None => Ok(json!([])),
        };
        async { answer }.boxed()
    }

    fn notify_running(&self, _: &'static str, _: Value) {}

    fn unavailable_reason(&self) -> Option<String> {
        None
    }
}

/// A model that counts the letters of a text.
pub struct Model {
    pub answers: String,
    pub log: Log,
}

impl Embedder for Model {
    fn embed(&self, texts: Vec<String>, options: EmbedOptions) -> Later<Embedded> {
        self.log.push(
            json!({ "embed": texts, "wait": options.timeout_ms, "isQuery": options.is_query }),
        );
        let vector = |text: &String| vec![text.encode_utf16().count() as f32 + 0.5, 0.25];
        let answer = match self.answers.as_str() {
            "fails" => Err(EmbedError("no model".to_owned())),
            "nothing" => Ok(None),
            _ => Ok(Some(texts.iter().map(vector).collect())),
        };
        async { answer }.boxed()
    }

    fn dimensions(&self) -> usize {
        2
    }

    fn model_tag(&self) -> &str {
        "small@q8"
    }

    fn noise_floor(&self) -> f64 {
        0.25
    }
}

/// Where a project is. No case has a session, so nothing in it is read.
struct Folder(ValueLocation, String);

impl AgentPaths for Folder {
    fn location(&self) -> ValueLocation {
        self.0
    }
    fn shell_folder(&self) -> &str {
        &self.1
    }
    fn project_folder(&self) -> &str {
        &self.1
    }
    fn is_host_path(&self, _: &str) -> bool {
        false
    }
    fn local_of_agent(&self, agent_path: &str) -> String {
        agent_path.to_owned()
    }
}

/// The search of one caller, with the rows of the world in databases of their own in `folder`.
pub fn search_tools_of(
    world: &World,
    index: Value,
    caller: Option<&str>,
    folder: &TempDir,
) -> SearchTools {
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
    for (project, statements) in world.app.world["sql"].as_object().into_iter().flatten() {
        let connection = databases.project(project).unwrap();
        for statement in statements.as_array().unwrap() {
            connection
                .execute_batch(statement.as_str().unwrap())
                .unwrap();
        }
    }
    let worker = Worker {
        index,
        log: world.log.clone(),
    };
    SearchTools {
        everything: SearchParts {
            databases: Arc::new(databases),
            disk: Arc::new(SystemFiles),
            platform: Platform::current(),
            agent_paths_of: Arc::new(|path, remote| match remote {
                None => Box::new(Folder(ValueLocation::Local, path.to_owned())),
                Some(remote) => Box::new(Folder(ValueLocation::Host, remote.path.clone())),
            }),
            events_path_of: Arc::new(str::to_owned),
            agent_name_of: Arc::new(|_| None),
        },
        queries: RetrievalQueries::new(Arc::new(worker), Arc::new(|| ())),
        answers: Arc::new(AnswerSearches::new()),
        caller_session_id: caller.map(str::to_owned),
    }
}

#[tokio::test]
async fn searches_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("search-calls") {
        let scene: Value = case.argument(0);
        let mut world = scene.get("world").cloned().unwrap_or_else(|| json!({}));
        world["embeds"] = scene["embeds"].clone();
        let world = World::new(world);
        let (log, folder) = (world.log.clone(), TempDir::new().unwrap());
        let caller = scene["caller"].as_str();
        let search = search_tools_of(&world, scene["index"].clone(), caller, &folder);
        let watch = scene.get("watched").map(|watched| {
            let log = log.clone();
            let projects: Option<Vec<String>> = serde_json::from_value(watched["projects"].clone()).unwrap();
            let heard = move |event: &AnswerSearchEvent| {
                log.push(json!({ "heard": {
                    "query": event.query, "sessionIds": event.session_ids, "taskIds": event.task_ids,
                } }));
            };
            search.answers.watch(caller.unwrap(), heard, projects.as_deref())
        });
        agent.give(move || {
            let mut tools = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
            search_tools::register(&mut tools, &world.resolver, &search);
            tools.finish().unwrap()
        });
        let mut results = Vec::new();
        for arguments in case.argument::<Vec<Value>>(1) {
            results.push(agent.call("kangentic_search", &arguments).await);
        }
        if let Some(watch) = watch {
            watch.stop();
        }
        case.assert_returns(&json!({ "results": results, "log": log.take() }));
    }
}

#[test]
fn refuses_arguments_that_cannot_go_together() {
    for case in cases("search-refusals") {
        case.assert_returns(&search_argument_refusal(&case.argument(0)));
    }
}

#[test]
fn prints_what_was_found_as_the_original_does() {
    for case in cases("search-hits") {
        let (query, hits, notes): (String, Vec<SearchHit>, Vec<String>) =
            (case.argument(0), case.argument(1), case.argument(3));
        let note = notes.first().map(String::as_str);
        let scope: SearchScope = case.argument(4);
        case.assert_returns(&format_hits(
            &query,
            &hits,
            &case.argument::<Vec<_>>(2),
            note,
            scope,
        ));
    }
    for case in cases("ranked-tasks") {
        let ranked: RankedRelatedWork = case.argument(1);
        let header: String = case.argument(0);
        case.assert_returns(&format_ranked_tasks_for_agents(
            &header,
            &ranked.related.handed,
            &ranked,
        ));
    }
    for case in cases("related-tasks") {
        let ranked: RankedRelatedWork = case.argument(1);
        case.assert_returns(&format_related_tasks(
            &case.argument::<String>(0),
            &ranked.related,
        ));
    }
    for case in cases("task-facts") {
        case.assert_returns(&facts_inline(&case.argument(0)));
    }
}
