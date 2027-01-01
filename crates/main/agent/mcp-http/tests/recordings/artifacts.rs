//! The tools for artifacts, with the page of `fixtures/record/artifacts.ts` in the caller's browser.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kangentic_agent_mcp_http::Toolbox;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::tools::artifact_tools::{self, ArtifactTools};
use kangentic_agent_mcp_http::tools::browser_capture_file::Captures;
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_artifacts::error::Result as ArtifactResult;
use kangentic_artifacts::originals::pane::{CAPTURE_OPENED_PAGE_NOTE, CallerBrowser, PaneAnswer};
use kangentic_artifacts::page::live_page::{FileAnswer, PageFiles};
use kangentic_artifacts::page::page_copy::serialize_kit_script;
use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::browser::design_agent_browser_owner;
use serde_json::{Value, json};

use crate::browser::usual_captures;
use crate::desk::TASK;
use crate::memory::MemoryFiles;
use crate::world::{Agent, Log, World, lock};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

struct NoFiles;

#[async_trait]
impl PageFiles for NoFiles {
    async fn fetch(&self, address: &str) -> ArtifactResult<FileAnswer> {
        panic!("the page has no files: {address}")
    }
}

/// The browser of the caller, which shows one page. A page with a note is of a Design agent, whose browser has
/// to be opened first.
struct OnePage {
    page: Value,
    owner: String,
    is_open: AtomicBool,
    script: Arc<Mutex<Option<String>>>,
}

#[async_trait]
impl CallerBrowser for OnePage {
    fn owner(&self) -> Option<&str> {
        Some(&self.owner)
    }

    async fn read(&self, script: String) -> Result<PaneAnswer, DriveRefusal> {
        if !self.is_open.load(Ordering::Relaxed) {
            return Err(DriveRefusal::new("no-pane-open", "Open one first."));
        }
        if let Some(detail) = self.page["read"]["detail"].as_str() {
            return Err(DriveRefusal::new("page-not-saved", detail));
        }
        *lock(&self.script) = Some(script);
        Ok(PaneAnswer {
            evaluated: Ok(json!({
                "html": "<html></html>", "images": [], "styles": [], "attributeStyles": [], "loaded": null,
                "base": self.page["url"], "fontRanges": [], "title": self.page["title"], "width": 1280,
            })),
            url: self.page["url"].as_str().unwrap().to_owned(),
            files: Arc::new(NoFiles),
            note: None,
        })
    }

    async fn open(&self) -> Result<Option<&'static str>, DriveRefusal> {
        self.is_open.store(true, Ordering::Relaxed);
        Ok(None)
    }
}

/// The tools of the agent of `task-1`, or of nobody, and the last script its page ran.
fn artifact_tools_of(
    page: Value,
    log: &Log,
    role: DesignRole,
    is_nobody: bool,
    captures: Option<Captures>,
) -> (ArtifactTools, Arc<Mutex<Option<String>>>) {
    let (log, script) = (log.clone(), Arc::default());
    let ran = Arc::clone(&script);
    let browser = move || -> Arc<dyn CallerBrowser> {
        log.push(json!({ "read": "browser" }));
        let note = page["read"]["note"].as_str();
        if let Some(note) = note {
            assert_eq!(note, CAPTURE_OPENED_PAGE_NOTE);
        }
        Arc::new(OnePage {
            page: page.clone(),
            owner: note.map_or_else(|| TASK.to_owned(), |_| design_agent_browser_owner(TASK)),
            is_open: AtomicBool::new(note.is_none()),
            script: Arc::clone(&ran),
        })
    };
    let known = |id: &str| (!is_nobody).then(|| id.to_owned());
    let tools = ArtifactTools {
        browser: Arc::new(browser),
        captures,
        caller_task_id: known("task-1"),
        caller_session_id: known("sess-a"),
        design_role: role,
    };
    (tools, script)
}

/// The tools of a caller whose browser nobody asks for.
pub fn listed_artifact_tools(world: &World, role: DesignRole, is_nobody: bool) -> ArtifactTools {
    artifact_tools_of(Value::Null, &world.log, role, is_nobody, None).0
}

fn give(agent: &Agent, world: World, tools: ArtifactTools) {
    agent.give(move || {
        let mut toolbox = Toolbox::new("", Arc::clone(&world.reports), ToolCaller::External);
        artifact_tools::register(&mut toolbox, &world.resolver, &tools);
        toolbox.finish().unwrap()
    });
}

#[tokio::test]
async fn lists_the_artifact_tools_for_each_caller() {
    let agent = Agent::start().await;
    for case in cases("newer/artifact-lists") {
        let world = World::new(json!({}));
        let tools = listed_artifact_tools(&world, case.argument(0), case.argument(1));
        give(&agent, world, tools);
        case.assert_returns(&agent.list().await);
    }
}

/// The selectors the kit was asked for, as the command got them.
fn picked(log: &[Value]) -> Vec<String> {
    let kit = log
        .iter()
        .find(|entry| entry["command"] == "artifact_kit")
        .unwrap();
    let picks = kit["params"]["picks"].as_array().unwrap().iter();
    picks
        .map(|pick| pick["selector"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn handles_artifacts_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("newer/artifact-calls") {
        let (scene, tool): (Value, String) = (case.argument(0), case.argument(1));
        let world = World::new(scene.get("world").cloned().unwrap_or_else(|| json!({})));
        let (log, files) = (
            world.log.clone(),
            Arc::new(MemoryFiles::new(&BTreeMap::new())),
        );
        let role =
            serde_json::from_value(scene.get("role").cloned().unwrap_or_else(|| json!("unset")));
        let page = scene.get("page").cloned().unwrap_or_default();
        let captures = (scene["savesNothing"] != true).then(|| usual_captures(&files));
        let is_nobody = scene["nobody"] == true;
        let (tools, script) = artifact_tools_of(page, &log, role.unwrap(), is_nobody, captures);
        give(&agent, world, tools);
        let name = match tool.as_str() {
            "design_guide" => "kangentic_design_guide".to_owned(),
            tool => format!("kangentic_artifact_{tool}"),
        };
        let result = agent.call(&name, &case.argument(2)).await;
        let log = log.take();
        if let Some(script) = lock(&script).take().filter(|_| tool == "kit") {
            assert_eq!(script, serialize_kit_script(&picked(&log)));
        }
        case.assert_returns(&json!({ "result": result, "log": log }));
        case.assert_files(&files.all());
    }
}
