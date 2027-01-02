//! The tools that drive a Browser pane, on the pages of `fixtures/record/browser.ts`.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::request::caller_task::CallerSessions;
use kangentic_agent_mcp_http::tools::browser_capture_file::{
    CaptureCaller, CaptureParts, CapturePrefix, Captures, browser_capture_directory,
    dropped_file_name, evaluated_value_text,
};
use kangentic_agent_mcp_http::tools::browser_tools::{
    self, BrowserToolParts, BrowserTools, HistoryDirection, PageHistory, invalid_throttle_input,
};
use kangentic_agent_mcp_http::{ToolReports, Toolbox};
use kangentic_browser_cdp::{FileReason, ImageFormat, Screenshot, ScreenshotImage, ShotFiles};
use kangentic_browser_sessions::drive::agent_input::AGENT_INPUT_BURST_QUIET;
use kangentic_browser_sessions::drive::engine::browser_engine;
use kangentic_browser_sessions::drive::pane_driver::USERS_PAGE_NOTE;
use kangentic_browser_sessions::drive::throttle::Throttles;
use kangentic_browser_sessions::pane::pane_detach::PaneDetacher;
use kangentic_browser_sessions::registry::guest_stores::GuestId;
use kangentic_browser_sessions::registry::guests::{Guest, GuestKind, GuestOwner};
use kangentic_browser_sessions::registry::{BrowserSurfaceKind, RegisterSurface};
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_hosts::error::{HostError, Result};
use kangentic_remote_hosts::files::host_transfer::{HostAccess, HostCommandAccess, ProjectHosts};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, PathPresence, RemoveFilesResult,
};
use kangentic_shared_domain::browser::ResolvedBrowserAutomationConfig;
use kangentic_shared_domain::browser::{
    command_terminal_browser_owner, design_agent_browser_owner,
};
use kangentic_shared_types::{BrowserPaneVisibility, ProjectRemote};
use regex::{Captures as Found, Regex};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::desk::{APP, Desk, PROJECT, SESSION, TASK};
use crate::fakes::{Answer, FakePage};
use crate::memory::MemoryFiles;
use crate::scripted_page::{Rule, ScriptedPage};
use crate::world::{Agent, World, lock};

const START_MS: i64 = 1_767_225_600_000;
const MINUTE_MS: i64 = 60_000;
const DAY_MS: i64 = 86_400_000;
const FOLDER: &str = "/projects/proj-1";

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

#[derive(Clone, Deserialize)]
struct Pane {
    handle: String,
    owner: Option<String>,
    /// `null` is a pane of no known project.
    #[serde(default = "own_project")]
    project: Option<String>,
    kind: Option<BrowserSurfaceKind>,
    url: Option<String>,
    visibility: Option<BrowserPaneVisibility>,
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "serde asks for the type of the field"
)]
fn own_project() -> Option<String> {
    Some(PROJECT.to_owned())
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default)]
struct History {
    back: bool,
    forward: bool,
    arrives: Option<bool>,
}

#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct HostFacts {
    folder: Option<String>,
    files: IndexMap<String, String>,
    sizes: BTreeMap<String, u64>,
    down: bool,
    gone: bool,
}

/// `Scene` of the recorder.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Scene {
    panes: Option<Vec<Pane>>,
    replies: Vec<Rule>,
    events: Vec<(i64, String, Value)>,
    days: i64,
    config: Map<String, Value>,
    caller: String,
    history: History,
    load: Option<String>,
    runs: bool,
    homeless: bool,
    host: Option<HostFacts>,
    before: Vec<(String, Value)>,
}

struct FixedClock(i64);

impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        self.0
    }
}

struct Terminals {
    has_names: bool,
}

impl CallerSessions for Terminals {
    fn task_of(&self, _: &str) -> Option<String> {
        None
    }
    fn command_terminal_slot(&self, _: &str) -> Option<String> {
        None
    }
    fn design_agent_for(&self, _: &str) -> Option<String> {
        None
    }
    fn command_terminal_name(&self, project_id: &str, slot: &str) -> Option<String> {
        self.has_names
            .then(|| format!("Shell {slot} of {project_id}"))
    }
}

struct PagesShown {
    history: History,
    pages: BTreeMap<GuestId, ScriptedPage>,
}

impl PageHistory for PagesShown {
    fn can_go(&self, _: &Guest, direction: HistoryDirection) -> bool {
        match direction {
            HistoryDirection::Back => self.history.back,
            HistoryDirection::Forward => self.history.forward,
        }
    }

    fn go(&self, guest: &Guest, direction: HistoryDirection) {
        let direction = match direction {
            HistoryDirection::Back => "back",
            HistoryDirection::Forward => "forward",
        };
        self.pages[&guest.id].go(direction, self.history.arrives.unwrap_or(true));
    }
}

/// The host of `fakeHost` in the recorder.
struct FakeHost {
    facts: HostFacts,
    files: Mutex<IndexMap<String, Vec<u8>>>,
    removed: Mutex<Vec<String>>,
}

impl FakeHost {
    fn new(facts: HostFacts) -> Self {
        let files = facts.files.iter();
        let files = files.map(|(path, text)| (path.clone(), text.clone().into_bytes()));
        Self {
            files: Mutex::new(files.collect()),
            removed: Mutex::default(),
            facts,
        }
    }

    fn answer(&self, request: &HostCommandRequest) -> String {
        let [path, offset, length, ..] = &request.args[3..] else {
            panic!("no arguments: {:?}", request.args);
        };
        let mut files = lock(&self.files);
        if request.stdin.is_some() || matches!(length.as_str(), "finish" | "abort") {
            let bytes = STANDARD
                .decode(request.stdin.as_deref().unwrap_or_default())
                .unwrap();
            match length.as_str() {
                "first" => drop(files.insert(path.clone(), bytes)),
                "more" => files.entry(path.clone()).or_default().extend(bytes),
                _ => {}
            }
            return "KG:ok\n".to_owned();
        }
        let Some(file) = files.get(path) else {
            return "KG:missing\n".to_owned();
        };
        if let Some(size) = self.facts.sizes.get(path) {
            return format!("KG:size:{size}\nKG:toobig\n");
        }
        let (offset, length): (usize, usize) = (offset.parse().unwrap(), length.parse().unwrap());
        let part = file.iter().skip(offset).take(length).copied();
        let part = STANDARD.encode(part.collect::<Vec<u8>>());
        format!("KG:size:{}\nKG:out:{part}\n", file.len())
    }

    fn left(&self) -> Value {
        let files = lock(&self.files);
        let files = files
            .iter()
            .map(|(path, bytes)| (path.clone(), json!(String::from_utf8_lossy(bytes))));
        json!({ "files": files.collect::<Map<_, _>>(), "removed": *lock(&self.removed) })
    }
}

impl HostCommandAccess for FakeHost {
    fn run_command(&self, request: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        let answer = if self.facts.down {
            Err(HostError::new("the link is down"))
        } else {
            Ok(HostCommandResult {
                code: Some(0),
                stdout: self.answer(&request),
                stderr: String::new(),
                timed_out: false,
                error: None,
            })
        };
        Box::pin(async { answer })
    }
}

impl HostAccess for FakeHost {
    fn host_id(&self) -> &str {
        "host-1"
    }
    fn path_presence(&self, _: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        panic!("no tool asks this")
    }
    fn remove_files(&self, paths: Vec<String>) -> Later<Result<RemoveFilesResult>> {
        let removed = paths.len() as u64;
        lock(&self.removed).extend(paths);
        Box::pin(async move {
            Ok(RemoveFilesResult {
                removed,
                conflicts: None,
            })
        })
    }
    fn listening_ports(&self) -> Later<Result<Vec<u16>>> {
        panic!("no tool asks this")
    }
}

/// The settings of a case over ones that allow everything.
fn config(changes: &Map<String, Value>) -> ResolvedBrowserAutomationConfig {
    let mut config = json!({
        "enabled": true, "allowInteraction": true, "allowNavigation": true, "allowEval": true,
        "restrictNavigationToLocalhost": false,
    });
    config.as_object_mut().unwrap().extend(changes.clone());
    serde_json::from_value(config).unwrap()
}

fn captures(scene: &Scene, files: &Arc<MemoryFiles>, host: Option<&Arc<FakeHost>>) -> Captures {
    let (is_known, is_homeless) = (scene.caller != "nobody", scene.homeless);
    let host = host.map(Arc::clone);
    let is_on_host = host.is_some();
    let is_gone = scene.host.as_ref().is_some_and(|host| host.gone);
    let folder = scene.host.as_ref().and_then(|host| host.folder.clone());
    let folder = folder.unwrap_or_else(|| "/home/dev/proj".to_owned());
    Captures::new(CaptureParts {
        caller: Arc::new(move || {
            Ok(CaptureCaller {
                project_id: PROJECT.to_owned(),
                project_path: (!is_homeless).then(|| FOLDER.to_owned()),
                session_id: is_known.then(|| SESSION.to_owned()),
                session_cwd: (is_known && !is_homeless)
                    .then(|| format!("{FOLDER}/.kangentic/worktrees/7")),
            })
        }),
        shots: Arc::clone(files) as Arc<dyn ShotFiles>,
        files: Arc::clone(files) as Arc<dyn Files>,
        clock: Arc::new(FixedClock(START_MS + scene.days * DAY_MS)),
        hosts: ProjectHosts {
            platform: Platform::Linux,
            remote_of_project: Arc::new(move |path| {
                let remote = ProjectRemote {
                    host_id: "host-1".to_owned(),
                    path: folder.clone(),
                };
                Ok((is_on_host && path == FOLDER).then_some(remote))
            }),
            access: Arc::new(move |_| {
                let host = host.clone().filter(|_| !is_gone)?;
                Some(host as Arc<dyn HostAccess>)
            }),
        },
        temp_folder: "/tmp".to_owned(),
    })
}

/// Where the agent of `task-1` gets its pictures.
pub fn usual_captures(files: &Arc<MemoryFiles>) -> Captures {
    captures(&Scene::default(), files, None)
}

/// The tools of an agent with no pane open.
pub fn listed_browser_tools() -> BrowserTools {
    let captures = usual_captures(&Arc::new(MemoryFiles::new(&BTreeMap::new())));
    tools_at(
        &Desk::new(),
        &Scene::default(),
        captures,
        BTreeMap::new(),
        Platform::Linux,
    )
}

/// The tools of a scene's caller at a desk.
fn tools_at(
    desk: &Desk,
    scene: &Scene,
    captures: Captures,
    pages: BTreeMap<GuestId, ScriptedPage>,
    platform: Platform,
) -> BrowserTools {
    let config = config(&scene.config);
    let owner = match scene.caller.as_str() {
        "nobody" => None,
        "terminal" => Some(command_terminal_browser_owner(PROJECT, "slot-2")),
        "designer" => Some(design_agent_browser_owner(TASK)),
        _ => Some(TASK.to_owned()),
    };
    BrowserTools::new(BrowserToolParts {
        registry: Arc::clone(&desk.registry),
        driver: Arc::clone(&desk.driver),
        viewports: Arc::clone(&desk.sizes),
        throttles: Arc::new(Throttles::new(
            Arc::clone(&desk.guests),
            Arc::clone(&desk.throttles),
        )),
        opener: Arc::clone(&desk.opener),
        detacher: Arc::new(PaneDetacher::new(
            Arc::clone(&desk.opener),
            Arc::clone(&desk.sizes),
        )),
        history: Arc::new(PagesShown {
            history: scene.history,
            pages,
        }),
        engine: || browser_engine(None, None),
        config: Arc::new(move || config),
        sessions: Some(Arc::new(Terminals {
            has_names: scene.caller != "unnamed",
        })),
        captures,
        clock: Arc::new(FixedClock(START_MS)),
        platform,
        project_id: PROJECT.to_owned(),
        caller_session_id: (scene.caller != "nobody").then(|| SESSION.to_owned()),
        caller_owner: owner,
    })
}

fn give(agent: &Agent, tools: BrowserTools) {
    let reports: Arc<ToolReports> = World::new(json!({})).reports;
    agent.give(move || {
        let mut toolbox = Toolbox::new("", Arc::clone(&reports), ToolCaller::External);
        browser_tools::register(&mut toolbox, &tools);
        toolbox.finish().unwrap()
    });
}

/// Times to the minute, as the recorder cuts them.
fn cut(value: Value) -> Value {
    static TIME: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(\d{4}-\d\d-\d\dT\d\d:\d\d):\d\d\.\d{3}Z").unwrap());
    static MOMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b1767\d{9}\b").unwrap());
    let minutes = |found: &Found| {
        let moment: i64 = found[0].parse().unwrap();
        (moment / MINUTE_MS).to_string()
    };
    match value {
        Value::String(text) => json!(MOMENT.replace_all(&TIME.replace_all(&text, "$1"), minutes)),
        Value::Number(number) => match number.as_i64() {
            Some(moment) if moment / 1_000_000_000 == 1767 => json!(moment / MINUTE_MS),
            _ => Value::Number(number),
        },
        Value::Array(members) => members.into_iter().map(cut).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(name, value)| (name, cut(value)))
            .collect(),
        other => other,
    }
}

/// Puts the keys of a link in the order the original writes them. Here the MCP library picks the order, and no
/// client reads it.
fn in_link_order(mut answer: Value) -> Value {
    let blocks = answer["content"].as_array_mut().into_iter().flatten();
    for block in blocks.filter(|block| block["type"] == "resource_link") {
        let fields = block.as_object_mut().unwrap();
        for name in ["type", "uri", "mimeType", "name", "description"] {
            if let Some(value) = fields.shift_remove(name) {
                fields.insert(name.to_owned(), value);
            }
        }
    }
    answer
}

/// Whether the driver sends it to get ready, whichever tool is called.
fn is_setup(method: &str) -> bool {
    method.ends_with(".enable")
        || method.ends_with(".disable")
        || method.starts_with("WebAuthn.")
        || method.starts_with("Target.")
        || method == "Emulation.setFocusEmulationEnabled"
        || method == "Runtime.runIfWaitingForDebugger"
}

/// The page's own programs are long, and the driver has recordings of them.
fn short(mut params: Value) -> Value {
    for value in params.as_object_mut().into_iter().flat_map(Map::values_mut) {
        if let Some(length) = value.as_str().map(|text| text.encode_utf16().count())
            && length > 200
        {
            *value = json!(format!("{length} characters"));
        }
    }
    params
}

/// Plays a case, and leaves its files as they are after it.
async fn played(agent: &Agent, case: &Case, platform: Platform) {
    let scene: Scene = case.argument(0);
    let files = Arc::new(MemoryFiles::new(case.files()));
    let host = scene
        .host
        .clone()
        .map(|facts| Arc::new(FakeHost::new(facts)));
    let desk = Desk::new();
    desk.computer.wait(scene.days * DAY_MS);
    let panes = scene
        .panes
        .clone()
        .unwrap_or_else(|| vec![serde_json::from_value(json!({ "handle": "pane_a" })).unwrap()]);
    let mut pages = BTreeMap::new();
    for pane in panes {
        let url = pane.url.unwrap_or_else(|| APP.to_owned());
        let page = ScriptedPage::new(&url, scene.replies.clone(), scene.load.as_deref());
        let is_lane = pane.kind == Some(BrowserSurfaceKind::Lane);
        let kind = if is_lane {
            GuestKind::HiddenWindow
        } else {
            GuestKind::Pane
        };
        let guest = desk.guests.add(kind, "jar", Arc::new(page.clone()));
        let shown = if is_lane {
            BrowserPaneVisibility::Offscreen
        } else {
            BrowserPaneVisibility::Showing
        };
        desk.registry.register(RegisterSurface {
            owner_session_id: Some(SESSION.to_owned()),
            task_id: pane.owner.unwrap_or_else(|| TASK.to_owned()),
            project_id: pane.project,
            guest: guest.id,
            url: Some(url),
            handle: Some(pane.handle),
            kind: pane.kind,
            visibility: Some(pane.visibility.unwrap_or(shown)),
        });
        if !scene.events.is_empty() {
            assert!(guest.driver.attach());
        }
        pages.insert(guest.id, page);
    }
    for (minutes, method, params) in &scene.events {
        desk.computer.wait(minutes * MINUTE_MS);
        for page in pages.values() {
            page.emit(method, params.clone());
        }
    }
    let captures = captures(&scene, &files, host.as_ref());
    give(
        agent,
        tools_at(&desk, &scene, captures, pages.clone(), platform),
    );
    for (tool, arguments) in &scene.before {
        agent
            .call(&format!("kangentic_browser_{tool}"), arguments)
            .await;
    }
    let answer = agent
        .call(&case.argument::<String>(1), &case.argument::<Value>(2))
        .await;
    tokio::task::yield_now().await;
    let sent = pages.values().enumerate().map(|(index, page)| {
        let sent = page
            .sent()
            .into_iter()
            .filter(|(method, _)| !is_setup(method));
        let sent: Vec<_> = sent
            .map(|(method, params)| json!([method, short(params)]))
            .collect();
        let sent = if scene.runs {
            json!(!sent.is_empty())
        } else {
            json!(sent)
        };
        (index.to_string(), sent)
    });
    let sent: Map<String, Value> = sent.collect();
    // The recorder has no guard against passkeys to say it of.
    let heard: Vec<_> = desk.heard();
    let heard: Vec<_> = heard
        .iter()
        .map(|line| line.replace(" guarded", ""))
        .collect();
    let did: Vec<_> = pages.values().map(ScriptedPage::did).collect();
    let mut result = json!({ "answer": in_the_words_of_0_74(cut(in_link_order(answer))), "sent": sent, "did": did, "heard": heard });
    if let Some(host) = host {
        result["host"] = host.left();
    }
    case.assert_returns(&result);
    case.assert_files(&files.all());
}

#[tokio::test]
async fn lists_the_browser_tools_as_the_original_does() {
    let agent = Agent::start().await;
    give(&agent, listed_browser_tools());
    let listed = json!(agent.list().await).to_string();
    for (now, _) in &WORDS_OF_A_PRESS[..2] {
        assert!(listed.contains(now), "no tool says it: {now}");
    }
    for case in cases("browser-list") {
        case.assert_returns(&with_the_texts_of_a_page_that_reloads(agent.list().await));
    }
}

/// The original's page loads again when its pane moves, and ours goes on. So these two tools say something else. All
/// but their text is compared with the original's.
pub fn with_the_texts_of_a_page_that_reloads(listed: Vec<Value>) -> Vec<Value> {
    let recorded: Value =
        serde_json::from_str(include_str!("../../fixtures/browser-list.json")).unwrap();
    let with_text = |mut tool: Value| {
        let name = tool["name"].as_str().unwrap().to_owned();
        if ["kangentic_browser_pop_out", "kangentic_browser_dock"].contains(&&*name) {
            let original = described(&recorded, &name).unwrap();
            assert!(original.contains("RELOADS it"), "{name}: {original}");
            let ours = tool["description"].as_str().unwrap();
            assert!(ours.contains("MOVES the page as it is"), "{name}: {ours}");
            assert!(ours.contains("`note`"), "{name}: {ours}");
            tool["description"] = original.into();
        }
        tool
    };
    let listed: Vec<Value> = listed.into_iter().map(with_text).collect();
    serde_json::from_value(in_the_words_of_0_74(json!(listed))).unwrap()
}

/// In 0.74.0 a press of the user ended no throttle and no dialog answer. Each text that says so now, and the one
/// it had.
const WORDS_OF_A_PRESS: [(&str, &str); 3] = [
    (
        "answer every later dialog this way, until the user clicks or types in the page. Default",
        "answer every later dialog this way. Default",
    ),
    (
        "when your session ends, when the page moves to a new surface (kangentic_browser_pop_out and \
         kangentic_browser_dock start one with none), or when the user clicks or types in the page.",
        "when your session ends, or when the page moves to a new surface (kangentic_browser_pop_out and \
         kangentic_browser_dock start one with none).",
    ),
    (
        "your session ends, the page moves to a new surface (kangentic_browser_pop_out and kangentic_browser_dock \
         start one with no throttle), or the user clicks or types in the page.",
        "your session ends, or the page moves to a new surface (kangentic_browser_pop_out and \
         kangentic_browser_dock start one with no throttle).",
    ),
];

fn in_the_words_of_0_74(value: Value) -> Value {
    match value {
        Value::String(text) => {
            let old = WORDS_OF_A_PRESS
                .iter()
                .fold(text, |text, (now, before)| text.replace(now, before));
            json!(old)
        }
        Value::Array(members) => members.into_iter().map(in_the_words_of_0_74).collect(),
        Value::Object(fields) => fields
            .into_iter()
            .map(|(name, value)| (name, in_the_words_of_0_74(value)))
            .collect(),
        other => other,
    }
}

/// The description of a tool, wherever its list lies in the recording.
fn described(value: &Value, name: &str) -> Option<String> {
    match value {
        Value::Object(fields) if fields.get("name").and_then(Value::as_str) == Some(name) => {
            fields.get("description")?.as_str().map(str::to_owned)
        }
        Value::Object(fields) => fields.values().find_map(|field| described(field, name)),
        Value::Array(items) => items.iter().find_map(|item| described(item, name)),
        _ => None,
    }
}

#[tokio::test]
async fn drives_a_pane_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("browser-calls") {
        played(&agent, &case, Platform::Linux).await;
    }
    for case in cases("browser-calls-mac") {
        played(&agent, &case, Platform::MacOs).await;
    }
}

#[tokio::test]
async fn waits_for_the_page_as_the_original_does() {
    let agent = Agent::start().await;
    for case in cases("browser-waits") {
        played(&agent, &case, Platform::Linux).await;
    }
}

/// A picture in a file of the driver is copied from there, and one from anywhere else is not.
#[tokio::test]
async fn copies_a_picture_only_from_the_drivers_own_folder() {
    for case in cases("capture-copies") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let shot = Screenshot {
            image: ScreenshotImage::File {
                file_path: case.argument(0),
                file_uri: String::new(),
                reason: FileReason::Requested,
            },
            format: ImageFormat::Jpeg,
            byte_length: 0,
            width: 0,
            height: 0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            device_scale_factor: 1.0,
            pixels_per_css_pixel: 1.0,
            metrics_available: true,
            scale: 1.0,
            full_page: false,
            element_clip: None,
            retries: 0,
            note: None,
        };
        let captures = captures(&Scene::default(), &files, None);
        let copy = captures
            .copy_screenshot(CapturePrefix::Artifact, &shot)
            .await;
        let copy = copy.unwrap();
        // A copy is only ever on this computer, so the port's has no field for it.
        case.assert_returns(&copy.map(
            |copy| json!({ "filePath": copy.file_path, "fileUri": copy.file_uri, "location": "local" }),
        ));
        case.assert_files(&files.all());
    }
}

/// The driver's own folder is one an agent needs approval for, so the picture that is handed over names the copy.
#[tokio::test]
async fn a_copied_picture_is_handed_over_under_the_name_of_its_copy() {
    let mut copied = 0;
    for case in cases("capture-copies") {
        let files = Arc::new(MemoryFiles::new(case.files()));
        let file_path: String = case.argument(0);
        let shot = Screenshot {
            image: ScreenshotImage::File {
                file_path: file_path.clone(),
                file_uri: String::new(),
                reason: FileReason::Requested,
            },
            format: ImageFormat::Jpeg,
            byte_length: 0,
            width: 0,
            height: 0,
            viewport_width: 0.0,
            viewport_height: 0.0,
            device_scale_factor: 1.0,
            pixels_per_css_pixel: 1.0,
            metrics_available: true,
            scale: 1.0,
            full_page: false,
            element_clip: None,
            retries: 0,
            note: None,
        };
        let captures = captures(&Scene::default(), &files, None);
        let handed = captures.copy_and_name(CapturePrefix::Artifact, shot).await;
        let (shot, copy) = handed.unwrap();
        let ScreenshotImage::File {
            file_path: named, ..
        } = shot.image
        else {
            panic!("a picture in a file became another one");
        };
        match copy {
            Some(copy) => {
                assert_eq!(named, copy.file_path);
                assert_ne!(named, file_path);
                copied += 1;
            }
            None => assert_eq!(named, file_path),
        }
    }
    assert!(copied > 0, "no case has a picture that is copied");
}

#[test]
fn puts_captures_where_their_agent_may_read() {
    for (fixture, platform) in [
        ("capture-directories", Platform::Linux),
        ("capture-directories-windows", Platform::Windows),
    ] {
        for case in cases(fixture) {
            let caller: Value = case.argument(0);
            let text = |name: &str| caller[name].as_str().map(str::to_owned);
            let caller = CaptureCaller {
                project_id: text("projectId").unwrap(),
                project_path: text("projectPath"),
                session_id: text("callerSessionId"),
                session_cwd: text("sessionCwd"),
            };
            case.assert_returns(&browser_capture_directory(&caller, platform, "/tmp"));
        }
    }
}

#[test]
fn names_and_writes_files_as_the_original_does() {
    for case in cases("dropped-file-names") {
        case.assert_returns(&dropped_file_name(&case.argument::<String>(0)));
    }
    for case in cases("evaluated-texts") {
        let (text, extension) = evaluated_value_text(&case.argument(0));
        case.assert_returns(&json!({ "text": text, "extension": extension }));
    }
}

/// The tool's schema refuses these first, except from a caller that does not go through it.
#[test]
fn refuses_a_throttle_no_page_can_have() {
    for case in cases("invalid-throttles") {
        case.assert_returns(&invalid_throttle_input(&case.argument(0)));
    }
}

fn text_of(answer: &Value) -> Value {
    assert_eq!(answer.get("isError"), None, "{answer}");
    serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap()
}

/// The tools of the task's agent at a desk whose pop-out windows move the pane.
fn sit(agent: &Agent) -> (Desk, FakePage) {
    let desk = Desk::new();
    let (_, page) = desk.app.mount(PROJECT, TASK, APP);
    let moves = |desk: &Desk| {
        let (app, registry) = (Arc::clone(&desk.app), Arc::clone(&desk.registry));
        move || {
            for entry in registry.by_task(TASK, Some(PROJECT)) {
                registry.unregister_guest(
                    entry.guest,
                    kangentic_browser_sessions::registry::PaneUnregisterReason::RendererUnmount,
                );
            }
            app.mount(PROJECT, TASK, APP);
        }
    };
    desk.pop_outs.when_opened(moves(&desk));
    desk.pop_outs.when_closed(moves(&desk));
    let scene = Scene::default();
    let captures = captures(&scene, &Arc::new(MemoryFiles::new(&BTreeMap::new())), None);
    give(
        agent,
        tools_at(&desk, &scene, captures, BTreeMap::new(), Platform::Linux),
    );
    (desk, page)
}

/// How a page is laid out is for `browser-sessions` to prove. The tool hands on every wish.
/// The names of an answer, in order.
fn names(answer: &Value) -> Vec<&str> {
    answer
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

/// What `applyViewport` and `clearViewport` of the original answer. Both need a window, which no recording has.
const SIZED: [&str; 11] = [
    "mechanism",
    "requested",
    "viewport",
    "deviceScaleFactor",
    "zoom",
    "display",
    "maxWindowViewport",
    "exact",
    "visibleFraction",
    "paneHeightFill",
    "note",
];

#[tokio::test]
async fn sizes_a_page_and_lets_go_of_it() {
    let agent = Agent::start().await;
    let (_desk, page) = sit(&agent);
    let size = json!({ "width": 1600, "height": 900, "deviceScaleFactor": 2, "zoom": 0.5 });
    let sized = text_of(&agent.call("kangentic_browser_set_viewport", &size).await);
    assert_eq!(names(&sized), SIZED);
    assert_eq!(sized["mechanism"], "device-emulation");
    assert_eq!(sized["requested"], json!({ "width": 1600, "height": 900 }));
    let sent = page.sent("Emulation.setDeviceMetricsOverride");
    let sent = sent.last().unwrap();
    // The zoom halves what the page sees of it.
    assert_eq!(sent["deviceScaleFactor"].as_f64(), Some(4.0));
    assert!(
        page.did().contains(&"zoom 0.5".to_owned()),
        "{:?}",
        page.did()
    );
    assert_eq!(page.sent("Emulation.clearDeviceMetricsOverride").len(), 0);
    let reset = json!({ "reset": true, "width": 1600 });
    let reset = text_of(&agent.call("kangentic_browser_set_viewport", &reset).await);
    assert_eq!(names(&reset), SIZED);
    assert_eq!(page.sent("Emulation.clearDeviceMetricsOverride").len(), 1);
}

#[tokio::test]
async fn moves_the_pane_to_a_window_and_back() {
    let agent = Agent::start().await;
    let (desk, _) = sit(&agent);
    let wish = json!({ "width": 1200, "height": 700, "position": "bottom-right" });
    let out = text_of(&agent.call("kangentic_browser_pop_out", &wish).await);
    assert_eq!(out["moved"], true);
    // The original adds the size last. The struct of kangentic-browser-sessions has it before the display.
    let mut parts = names(&out);
    parts.retain(|name| *name != "viewport");
    assert_eq!(parts, ["moved", "pane", "sessionId", "display", "note"]);
    assert_eq!(names(&out["viewport"]), ["width", "height"]);
    let window = desk.pop_outs.window(PROJECT, TASK).unwrap();
    assert_eq!(window.did(), ["size 1200x700", "move 1360,692"]);
    let back = text_of(&agent.call("kangentic_browser_dock", &json!({})).await);
    assert_eq!(back["moved"], true);
    assert_eq!(
        names(&back),
        ["moved", "pane", "sessionId", "display", "note"]
    );
    assert_eq!(back["display"], Value::Null);
    assert_ne!(back["sessionId"], out["sessionId"]);
    assert!(desk.pop_outs.window(PROJECT, TASK).is_none());

    text_of(
        &agent
            .call("kangentic_browser_pop_out", &json!({ "maximized": true }))
            .await,
    );
    let window = desk.pop_outs.window(PROJECT, TASK).unwrap();
    assert_eq!(window.did(), ["maximize"]);
}

/// The original's own test of a page that closed: the pane comes, and the call answers with it.
#[tokio::test]
async fn opens_a_pane_where_there_is_none() {
    let agent = Agent::start().await;
    let desk = Desk::new();
    let scene = Scene::default();
    let captures = captures(&scene, &Arc::new(MemoryFiles::new(&BTreeMap::new())), None);
    give(
        &agent,
        tools_at(&desk, &scene, captures, BTreeMap::new(), Platform::Linux),
    );
    let wish = json!({ "url": "http://localhost:4000", "purpose": "own-work", "reason": "measuring the page" });
    let opened = tokio::time::timeout(
        Duration::from_secs(20),
        agent.call("kangentic_browser_open_pane", &wish),
    );
    let opened = text_of(&opened.await.unwrap());
    assert_eq!(opened["opened"], true);
    assert_eq!(opened["pane"]["url"], "http://localhost:4000/");
    assert_eq!(
        desk.reasons.get(TASK).map(|given| given.reason).as_deref(),
        Some("measuring the page")
    );
}

/// The note of an answer, which is in its text and in its data.
fn note_of(answer: &Value) -> Option<&str> {
    let told = answer["structuredContent"]["pageControlNote"].as_str();
    let blocks = answer["content"].as_array().unwrap();
    let in_text = blocks
        .iter()
        .filter(|block| block["text"] == USERS_PAGE_NOTE);
    assert_eq!(in_text.count(), usize::from(told.is_some()), "{answer}");
    told
}

/// The pane in the window or the task is the user's, as the app registers it.
fn as_users_page(desk: &Desk) -> Arc<Guest> {
    let entry = desk.registry.by_task(TASK, Some(PROJECT)).remove(0);
    let guest = desk.registry.resolve_live_guest(&entry).unwrap();
    guest.bind_owner(GuestOwner::new(PROJECT, TASK));
    guest
}

/// The driver says once that it let go of the page. Whatever the answer is, the agent reads it there.
#[tokio::test]
async fn says_beside_any_answer_that_the_page_was_let_go() {
    let agent = Agent::start().await;
    let (desk, _) = sit(&agent);
    let guest = as_users_page(&desk);
    let call = async |tool: &str, arguments: Value| {
        agent
            .call(&format!("kangentic_browser_{tool}"), &arguments)
            .await
    };
    assert_eq!(note_of(&call("console", json!({})).await), None);
    let listed = call("console", json!({})).await;
    assert_eq!(note_of(&listed), Some(USERS_PAGE_NOTE));
    assert_eq!(listed["structuredContent"]["items"], json!([]));
    // An error of the tool's own.
    let none = call("query_all", json!({ "selector": "#gone" })).await;
    assert_eq!(none["isError"], true);
    assert_eq!(note_of(&none), Some(USERS_PAGE_NOTE));
    // A wait looks several times, and says it once.
    let wish = json!({ "selector": "#gone", "timeoutMs": 300, "intervalMs": 50 });
    let missed = call("wait", wish).await;
    assert_eq!(missed["structuredContent"]["matched"], false);
    assert_eq!(note_of(&missed), Some(USERS_PAGE_NOTE));

    let wish = json!({ "url": APP, "purpose": "own-work", "reason": "looking" });
    let opened = call("open_pane", wish.clone()).await;
    assert_eq!(text_of(&opened)["navigated"], true);
    assert_eq!(note_of(&opened), Some(USERS_PAGE_NOTE));
    assert_eq!(note_of(&call("open_pane", wish).await), None);
    assert!(guest.driver.is_attached(), "the page is the agent's now");

    // A window of its own is sized by a call on its page.
    assert_eq!(note_of(&call("pop_out", json!({})).await), None);
    let guest = as_users_page(&desk);
    // A press during the agent's burst gives nothing back, and the server answers in real time.
    tokio::time::sleep(AGENT_INPUT_BURST_QUIET + Duration::from_millis(200)).await;
    desk.passkeys.release_agent_control(&guest);
    let sized = call("pop_out", json!({ "width": 800, "height": 600 })).await;
    assert_eq!(text_of(&sized)["moved"], false);
    assert_eq!(note_of(&sized), Some(USERS_PAGE_NOTE));
}

/// A page busy in its own code is one that shows nothing yet, and a wait goes on.
#[tokio::test]
async fn waits_on_while_the_page_does_not_answer() {
    let agent = Agent::start().await;
    let (_desk, page) = sit(&agent);
    page.answer("Page.enable", Answer::After(1500, Ok(json!({}))));
    let wish = json!({ "selector": "h1", "timeoutMs": 200 });
    let missed = text_of(&agent.call("kangentic_browser_wait", &wish).await);
    assert_eq!(missed, json!({ "matched": false, "timedOutAfterMs": 200 }));
}
