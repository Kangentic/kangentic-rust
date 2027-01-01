//! What the windows take from other crates, as `fixtures/record/pop-out-parts.ts` stands in for it. A component
//! draws one `<other-part>` with its properties, and a function writes down that it was called.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexSet;
use kangentic_core_link::Failure;
use kangentic_shared_types::*;
use kangentic_ui_kit::link::{Answer as CoreAnswer, CoreLink, Following, RawUpdate};
use kangentic_ui_pop_out::app::{
    AppScreens, AppStores, BrowserPane, ChangesPanel, DiffViewer, DrawTrigger, Pushes, TaskChanges,
    TaskWindowLayer, TaskWindows,
};
use kangentic_ui_pop_out::page::{HearKey, PopOutPage};
use kangentic_ui_stores_board::open::DiffContent;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::window::{Answer, OpenProject};
use kangentic_ui_stores_board::{Ids, Shared, Subscription};
use kangentic_window_api::window_start::WindowStart;
use serde_json::{Value, json};

use crate::fake_window::{FakeWindow, sorted};
use crate::rows::{grow, shrink};

pub static PROJECT_PATH: GlobalSignal<Option<String>> = Signal::global(|| None);
pub static CONFIG: GlobalSignal<Shared<AppConfig>> = Signal::global(Shared::default);
pub static IS_CONFIG_LOADED: GlobalSignal<bool> = Signal::global(|| false);
pub static OPEN_POP_OUTS: GlobalSignal<Ids> = Signal::global(Ids::default);
pub static COMMAND_SLOTS: GlobalSignal<Vec<String>> = Signal::global(Vec::new);
pub static TASK_WINDOW: GlobalSignal<Option<String>> = Signal::global(|| None);
pub static TASK_CHANGES: GlobalSignal<TaskChanges> = Signal::global(|| TaskChanges {
    is_loading: true,
    ..TaskChanges::default()
});

type Act = Rc<dyn Fn(&[Value])>;

/// Listeners in the order they came, by a number.
pub struct Listeners<T: ?Sized>(Rc<RefCell<BTreeMap<usize, Rc<T>>>>);

impl<T: ?Sized> Default for Listeners<T> {
    fn default() -> Self {
        Self(Rc::default())
    }
}

impl<T: ?Sized + 'static> Listeners<T> {
    fn add(&self, listener: Rc<T>, at_end: impl FnOnce() + 'static) -> Subscription {
        let id = self
            .0
            .borrow()
            .last_key_value()
            .map_or(0, |(last, _)| last + 1);
        self.0.borrow_mut().insert(id, listener);
        let all = Rc::clone(&self.0);
        Subscription::new(move || {
            all.borrow_mut().remove(&id);
            at_end();
        })
    }

    pub fn all(&self) -> Vec<Rc<T>> {
        self.0.borrow().values().cloned().collect()
    }
}

type HearsKey = dyn Fn(&dyn kangentic_ui_pop_out::page::KeyPress);
type HearsPush = dyn Fn(Value);

/// The page, and everything a scenario can reach.
#[derive(Default)]
pub struct FakePage {
    pub window: RefCell<Option<Rc<FakeWindow>>>,
    pub start: RefCell<Option<WindowStart>>,
    pub hash: RefCell<String>,
    pub title: RefCell<String>,
    pub has_window_in_a_layer: RefCell<bool>,
    pub keys: Listeners<HearsKey>,
    pub unloads: Listeners<dyn Fn()>,
    pub config_changes: Listeners<dyn Fn()>,
    pub pushes: RefCell<HashMap<String, Listeners<HearsPush>>>,
    pub hears: Rc<RefCell<Vec<String>>>,
    pub stops: Rc<RefCell<Vec<String>>>,
    pub acts: RefCell<HashMap<&'static str, Act>>,
    pub watched_workflows: RefCell<Vec<String>>,
    /// How often a diff got another object for the same links.
    pub needless_links: Cell<usize>,
    names: Names,
}

thread_local! {
    /// Each scenario runs in a thread of its own.
    static PAGE: Rc<FakePage> = Rc::default();
}

pub fn page() -> Rc<FakePage> {
    PAGE.with(Rc::clone)
}

/// The way to the main process.
pub struct FakeLink(pub Rc<FakeWindow>);

/// What `preload.ts` calls each message, and its parameters.
struct Names {
    calls: HashMap<String, String>,
    pushes: HashMap<String, String>,
    parameters: HashMap<String, Vec<String>>,
}

impl Default for Names {
    fn default() -> Self {
        let recorded = |name: &str| {
            let folder = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../shared/window-api/fixtures"
            );
            let text = std::fs::read_to_string(format!("{folder}/{name}.json")).unwrap();
            let recording: Value = serde_json::from_str(&text).unwrap();
            recording["cases"].as_array().unwrap().clone()
        };
        let method = |case: &Value| case["input"][0].as_str().unwrap().to_owned();
        let by_channel = |name: &str| {
            let cases = recorded(name).into_iter();
            cases
                .filter_map(|case| {
                    Some((
                        case["output"]["channel"].as_str()?.to_owned(),
                        method(&case),
                    ))
                })
                .collect()
        };
        Self {
            calls: by_channel("preload-calls"),
            pushes: by_channel("preload-pushes"),
            parameters: recorded("preload-signatures")
                .iter()
                .filter_map(|case| {
                    let takes = case["output"]["takes"].as_array()?;
                    let names = takes
                        .iter()
                        .map(|one| one["name"].as_str().unwrap().to_owned());
                    Some((method(case), names.collect()))
                })
                .collect(),
        }
    }
}

/// A value as the messages carry it: what is missing or `null` is left out.
pub fn plain(value: Value) -> Value {
    fn bare(value: Value) -> Value {
        match value {
            Value::Array(items) => items.into_iter().map(bare).collect(),
            Value::Object(members) => members
                .into_iter()
                .filter(|(_, member)| !member.is_null())
                .map(|(key, member)| (key, bare(member)))
                .collect(),
            other => other,
        }
    }
    sorted(bare(shrink(value)))
}

impl FakePage {
    /// A push, as the window hears it.
    pub fn push(&self, method: &str, with: &[Value]) {
        let names = &self.names.parameters[method];
        let push = names
            .iter()
            .cloned()
            .zip(with.iter().map(|value| grow(value.clone())))
            .collect();
        let push = Value::Object(push);
        let listeners = self
            .pushes
            .borrow()
            .get(method)
            .map(Listeners::all)
            .unwrap_or_default();
        assert!(!listeners.is_empty(), "nothing hears {method}");
        for listener in listeners {
            listener(push.clone());
        }
    }

    fn can(&self, name: &'static str, act: impl Fn(&[Value]) + 'static) {
        self.acts.borrow_mut().insert(name, Rc::new(act));
    }
}

/// Calls something that gives no answer, or one that nobody waits for.
pub fn say(name: &str, arguments: Vec<Value>) {
    let window = page().window.borrow().clone().unwrap();
    drop(window.call::<Value>(name, arguments));
}

fn stand_in(name: &'static str, properties: Value, children: Element) -> Element {
    let with = plain(properties).to_string();
    rsx! {
        other-part { "of": name, "with": with, {children} }
    }
}

fn plain_part(name: &'static str) -> Element {
    stand_in(name, json!({}), VNode::empty())
}

impl CoreLink for FakeLink {
    fn request(&self, name: &'static str, params: Value) -> CoreAnswer {
        let page = page();
        let method = &page.names.calls[name];
        // A kind of window and its parameters are one value in the port.
        let mut params = params;
        if let Some(Value::Object(descriptor)) = params.get("descriptor").cloned() {
            params.as_object_mut().unwrap().extend(descriptor);
        }
        let names = &page.names.parameters[method];
        for name in params
            .as_object()
            .into_iter()
            .flat_map(|params| params.keys())
        {
            assert!(
                name == "descriptor" || names.contains(name),
                "{method} has no {name}"
            );
        }
        let names = names.iter();
        let arguments = names.map(|name| params.get(name).cloned().unwrap_or_default());
        let answer = self.0.call::<Value>(method, arguments.collect());
        Box::pin(async {
            let answer = answer.await;
            answer.map_err(|error| Failure::new(error.name.unwrap_or_default(), error.message))
        })
    }

    fn follow(&self, topic: &'static str, _hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        panic!("no window follows {topic}")
    }
}

impl Pushes for FakeWindow {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let page = page();
        let method = page.names.pushes[channel].clone();
        page.hears.borrow_mut().push(method.clone());
        let stops = Rc::clone(&page.stops);
        let mut pushes = page.pushes.borrow_mut();
        let listeners = pushes.entry(method.clone()).or_default();
        listeners.add(Rc::from(listener), move || stops.borrow_mut().push(method))
    }
}

impl PopOutPage for FakeWindow {
    fn window_start(&self) -> WindowStart {
        page().start.borrow().clone().unwrap()
    }

    fn adopt(&self, adoption: &PopOutAdoption) {
        page().start.borrow_mut().as_mut().unwrap().adopt(adoption);
    }

    fn address_hash(&self) -> String {
        page().hash.borrow().clone()
    }

    fn set_title(&self, title: &str) {
        title.clone_into(&mut page().title.borrow_mut());
    }

    fn on_key_down(&self, listener: HearKey) -> Subscription {
        page().keys.add(Rc::from(listener), || {})
    }

    fn on_before_unload(&self, listener: Box<dyn Fn()>) -> Subscription {
        page().unloads.add(Rc::from(listener), || {})
    }

    fn has_window_in_a_layer(&self) -> bool {
        *page().has_window_in_a_layer.borrow()
    }
}

impl AppStores for FakeWindow {
    fn load_projects(&self) {
        say("project.loadProjects", vec![]);
    }

    fn load_current_project(&self) -> LocalBoxFuture<'static, ()> {
        let answer = self.call::<Value>("project.loadCurrent", vec![]);
        Box::pin(async { drop(answer.await) })
    }

    fn set_current_project(&self, project: Project) {
        *PROJECT_PATH.write() = Some(project.path.clone());
        self.project.replace(Some(OpenProject {
            id: project.id,
            path: project.path,
        }));
    }

    fn current_project_path(&self) -> Option<String> {
        PROJECT_PATH()
    }

    fn config(&self) -> Shared<AppConfig> {
        CONFIG()
    }

    fn is_config_loaded(&self) -> bool {
        IS_CONFIG_LOADED()
    }

    fn on_config_change(&self, listener: Box<dyn Fn()>) -> Subscription {
        page().config_changes.add(Rc::from(listener), || {})
    }

    fn load_config(&self) -> Answer<()> {
        self.call("config.loadConfig", vec![])
    }

    fn load_agent_list(&self) -> Answer<()> {
        self.call("config.loadAgentList", vec![])
    }

    fn set_diff_view_mode(&self, mode: AppConfigDiffViewMode) {
        say("config.updateConfig", vec![json!({ "diffViewMode": mode })]);
    }

    fn open_pop_outs(&self) -> Ids {
        OPEN_POP_OUTS()
    }

    fn set_open_pop_outs(&self, keys: Vec<String>) {
        *OPEN_POP_OUTS.write() = Shared::new(IndexSet::from_iter(keys));
    }

    fn sync_sessions(&self) -> Answer<bool> {
        self.call("session.syncSessions", vec![])
    }

    fn sync_queue_snapshot(&self) {
        say("session.syncQueueSnapshot", vec![]);
    }

    fn remove_session(&self, session_id: &str) {
        say("session.removeSession", vec![json!(session_id)]);
    }

    fn mark_session_exited(&self, session_id: &str, exit_code: Number) {
        let updates = json!({ "status": "exited", "exitCode": exit_code });
        say(
            "session.updateSessionStatus",
            vec![json!(session_id), updates],
        );
    }

    fn mark_first_output(&self, session_id: &str) {
        say("session.markFirstOutput", vec![json!(session_id)]);
    }

    fn update_activity(&self, session_id: &str, state: ActivityState, reason: ActivityReason) {
        say(
            "session.updateActivity",
            vec![json!(session_id), json!(state), json!(reason)],
        );
    }

    fn update_message_trail(&self, session_id: &str, entries: Vec<AssistantMessageTrailEntry>) {
        say(
            "session.updateMessageTrail",
            vec![json!(session_id), json!(entries)],
        );
    }

    fn set_queue_snapshot(&self, snapshot: QueueSnapshot) {
        say("session.setQueueSnapshot", vec![json!(snapshot)]);
    }

    fn set_spawn_progress(&self, task_id: &str, label: Option<&str>) {
        say(
            "session.setSpawnProgress",
            vec![json!(task_id), json!(label)],
        );
    }

    fn enqueue_session_update(&self, update: Box<dyn FnOnce()>) {
        say("coalescer.sessionUpdate", vec![]);
        update();
    }

    fn enqueue_usage(&self, session_id: &str, usage: SessionUsage) {
        say("coalescer.usage", vec![json!(session_id), json!(usage)]);
    }

    fn enqueue_event(&self, session_id: &str, event: SessionEvent) {
        say("coalescer.event", vec![json!(session_id), json!(event)]);
    }

    fn open_monitor(&self) {
        say("monitor.open", vec![]);
    }

    fn hydrate_monitor_view(&self, view: &MonitorView) {
        say("monitor.hydrateView", vec![json!(view)]);
    }

    fn apply_monitor_activity(
        &self,
        session_id: &str,
        state: ActivityState,
        reason: ActivityReason,
    ) {
        say(
            "monitor.applyActivity",
            vec![json!(session_id), json!(state), json!(reason)],
        );
    }

    fn apply_monitor_snapshot(&self, snapshot: MonitorSnapshot) {
        say("monitor.applySnapshot", vec![json!(snapshot)]);
    }

    fn load_monitor_snapshot(&self) {
        say("monitor.loadSnapshot", vec![]);
    }

    fn open_knowledge_graph(&self) {
        say("knowledgeGraph.open", vec![]);
    }

    fn close_knowledge_graph(&self) {
        say("knowledgeGraph.close", vec![]);
    }

    fn open_usage_dashboard(&self) {
        say("usage.open", vec![]);
    }

    fn load_all_workflows(&self) {
        say("workflow.loadAllWorkflows", vec![]);
    }

    fn load_watched_workflows(&self) {
        say("workflow.loadWatchedDetails", vec![]);
    }

    fn handle_workflow_changed(&self, event: &WorkflowChangedEvent) {
        say("workflow.handleChanged", vec![json!(event)]);
    }

    fn is_workflow_watched(&self, workflow_id: &str) -> bool {
        page()
            .watched_workflows
            .borrow()
            .iter()
            .any(|id| id == workflow_id)
    }

    fn has_watched_workflows(&self) -> bool {
        !page().watched_workflows.borrow().is_empty()
    }

    fn open_workflows_page(&self) {
        say("workflowsPage.open", vec![]);
    }

    fn open_workflow(&self, home_project_id: &str, workflow_id: &str) {
        say(
            "workflowsPage.openWorkflow",
            vec![json!(home_project_id), json!(workflow_id)],
        );
    }

    fn apply_publish_ended(&self, event: &ArtifactPublishEndedEvent) {
        say("localArtifacts.applyPublishEnded", vec![json!(event)]);
    }

    fn apply_build_ended(&self, event: &ArtifactBuildEndedEvent) {
        say("localArtifacts.applyBuildEnded", vec![json!(event)]);
    }

    fn load_known_artifact_tasks(&self) {
        say("localArtifacts.loadKnownTasks", vec![]);
    }

    fn show_design_guide_toast(&self, event: &DesignGuideChangedEvent) {
        say("artifacts.showDesignGuideToast", vec![json!(event)]);
    }

    fn handle_artifacts_changed(&self, event: &LocalArtifactsChangedEvent) {
        say("artifacts.handleChanged", vec![json!(event)]);
    }
}

/// A hook that says once that it is used.
fn use_said(name: &'static str, arguments: Vec<Value>) {
    use_effect_on((), move |()| say(name, arguments));
}

impl TaskWindows for FakeWindow {
    fn command_terminal_slots(&self) -> Vec<String> {
        COMMAND_SLOTS()
    }

    fn has_task_window(&self) -> bool {
        TASK_WINDOW.read().is_some()
    }

    fn task_anchor(&self, project_id: &str, task_id: &str) -> String {
        format!("{project_id}:{task_id}")
    }

    fn is_anchor_open(&self, anchor: &str) -> bool {
        TASK_WINDOW.peek().as_deref() == Some(anchor)
    }

    fn open_task_window(&self, anchor: &str, title: &str) -> String {
        say("taskWindows.open", vec![json!(anchor), json!(title)]);
        *TASK_WINDOW.write() = Some(anchor.to_owned());
        "window-1".to_owned()
    }

    fn maximize_task_window(&self, window_id: &str) {
        say("taskWindows.maximize", vec![json!(window_id)]);
    }

    fn first_task_window(&self) -> Option<String> {
        TASK_WINDOW.peek().is_some().then(|| "window-1".to_owned())
    }

    fn request_window_close(&self, window_id: &str) {
        say("taskWindows.requestClose", vec![json!(window_id)]);
    }

    fn use_task_pop_out_sync(&self) {
        use_said(
            "taskWindows.useDetailOwnershipSync",
            vec![json!("task-pop-out")],
        );
    }

    fn use_monitor_detail_ownership(&self) {
        use_said("monitor.useDetailOwnership", vec![]);
    }

    fn use_workflows_detail_ownership(&self) {
        use_said("workflows.useDetailOwnership", vec![]);
    }

    fn use_close_command_window_on_removal(&self) {
        use_said("commandTerminal.useCloseOnRemoval", vec![]);
    }
}

/// The paths a link could name in `LINKS`.
const LINKS: [&str; 4] = ["", "src/a.ts", "src/b.ts", "src/gone.ts"];

impl AppScreens for FakeWindow {
    fn tooltip(&self, label: String, draw: DrawTrigger) -> Element {
        // `drawn.rs` looks for it on what the tip explains.
        let tip = Attribute::new("data-tip", "", None, false);
        stand_in("Tooltip", json!({ "label": label }), draw(vec![tip]))
    }

    fn centered_spinner(
        &self,
        class: Option<&'static str>,
        test_id: Option<&'static str>,
    ) -> Element {
        let properties = json!({ "className": class, "testId": test_id });
        stand_in("CenteredSpinner", properties, VNode::empty())
    }

    fn error_boundary(&self, children: Element) -> Element {
        stand_in("ErrorBoundary", json!({}), children)
    }

    fn panel_error_boundary(
        &self,
        panel: &'static str,
        message: String,
        children: Element,
    ) -> Element {
        stand_in(
            "PanelErrorBoundary",
            json!({ "panel": panel, "message": message }),
            children,
        )
    }

    fn toast_container(&self, bottom_offset_px: u32) -> Element {
        stand_in(
            "ToastContainer",
            json!({ "bottomOffsetPx": bottom_offset_px }),
            VNode::empty(),
        )
    }

    fn window_dictation(&self) -> Element {
        plain_part("WindowDictation")
    }

    fn stats_dashboard(&self) -> Element {
        plain_part("LazyStatsDashboard")
    }

    fn shell_pane(&self, session_id: String) -> Element {
        stand_in(
            "ShellPane",
            json!({ "sessionId": session_id }),
            VNode::empty(),
        )
    }

    fn browser_pane(&self, pane: BrowserPane) -> Element {
        let properties = json!({
            "sessionId": pane.session_id, "taskId": pane.task_id, "cwd": pane.cwd, "projectId": pane.project_id,
        });
        stand_in("BrowserPane", properties, VNode::empty())
    }

    fn monitor(&self) -> Element {
        plain_part("LazyMonitor")
    }

    fn monitor_detail_layer(&self, left_inset_class: &'static str) -> Element {
        let properties = json!({ "leftInsetClass": left_inset_class });
        stand_in("MonitorDetailLayer", properties, VNode::empty())
    }

    fn knowledge_graph(&self) -> Element {
        plain_part("LazyKnowledgeGraph")
    }

    fn knowledge_graph_detail_layer(
        &self,
        bottom_inset_class: &'static str,
        left_inset_class: &'static str,
    ) -> Element {
        let properties =
            json!({ "bottomInsetClass": bottom_inset_class, "leftInsetClass": left_inset_class });
        stand_in("KnowledgeGraphDetailLayer", properties, VNode::empty())
    }

    fn workflows_page_body(&self) -> Element {
        plain_part("WorkflowsPageBody")
    }

    fn workflows_detail_layer(&self, inset_class: &'static str) -> Element {
        stand_in(
            "WorkflowsDetailLayer",
            json!({ "insetClass": inset_class }),
            VNode::empty(),
        )
    }

    fn command_terminal_layer(&self, on_hide: Callback) -> Element {
        page().can("CommandTerminalLayer.onHide", move |_| on_hide(()));
        stand_in(
            "CommandTerminalLayer",
            json!({ "host": "window" }),
            VNode::empty(),
        )
    }

    fn command_terminal_browser_bridge(&self, scope_project_id: String) -> Element {
        let properties = json!({ "scopeProjectId": scope_project_id });
        stand_in("CommandTerminalBrowserBridge", properties, VNode::empty())
    }

    fn command_terminal_browser_host(&self, scope_project_id: String) -> Element {
        let properties = json!({ "scopeProjectId": scope_project_id });
        stand_in("CommandTerminalBrowserHost", properties, VNode::empty())
    }

    fn task_window_layer(&self, layer: TaskWindowLayer) -> Element {
        page().can("MonitorDetailContent.requestClose", move |_| {
            (layer.request_close)(())
        });
        let properties = json!({
            "portalHostId": layer.portal_host_id, "overlayTestId": layer.overlay_test_id,
            "overlayClassName": layer.overlay_class, "ownsOsWindow": layer.owns_os_window,
        });
        let task = stand_in(
            "MonitorDetailContent",
            json!({ "windowId": "window-1" }),
            VNode::empty(),
        );
        stand_in("WindowManagerLayer", properties, task)
    }

    fn changes_panel(&self, panel: ChangesPanel) -> Element {
        let properties = json!({
            "entityId": panel.entity_id, "scrollKey": panel.scroll_key, "projectPath": panel.project_path,
            "worktreePath": panel.worktree_path, "baseBranch": panel.base_branch, "task": panel.task,
            "filePopOutParams": panel.file_pop_out_params, "completedChanges": panel.completed_changes,
        });
        stand_in("ChangesPanel", properties, VNode::empty())
    }

    fn completed_changes_empty(&self, reason: GitTaskChangesEmptyReason) -> Element {
        stand_in(
            "CompletedChangesEmpty",
            json!({ "reason": reason }),
            VNode::empty(),
        )
    }

    fn completed_changes_entity_id(&self, task_id: &str) -> String {
        format!("completed-{task_id}")
    }

    fn use_task_changes(&self, _project_id: &str, _task_id: &str) -> TaskChanges {
        TASK_CHANGES()
    }

    fn diff_viewer(&self, viewer: DiffViewer) -> Element {
        // While it shows, the original keeps the object of its links as long as the same files are listed.
        let links = viewer.linked_files.listed.clone();
        let last = use_hook(|| Rc::new(RefCell::new(None::<Ids>)));
        let before = last.replace(Some(links.clone()));
        // A claim in here would fail no test. The play looks at the number.
        if before.is_some_and(|before| before != links && *before == *links) {
            let needless = &page().needless_links;
            needless.set(needless.get() + 1);
        }
        let (open, change_mode) = (viewer.linked_files.open, viewer.on_view_mode_change);
        page().can("DiffViewer.open", move |with| {
            open(with[0].as_str().unwrap().to_owned())
        });
        page().can("DiffViewer.onViewModeChange", move |with| {
            change_mode(serde_json::from_value(with[0].clone()).unwrap());
        });
        let listed = LINKS
            .iter()
            .filter(|path| viewer.linked_files.listed.contains(**path));
        let scope = &viewer.content_scope;
        let text = &viewer.content.text;
        let properties = json!({
            "original": text.original, "modified": text.modified, "language": text.language,
            "image": viewer.content.image,
            "filePath": viewer.file_path, "contentFilePath": viewer.content_file_path,
            "scrollKey": viewer.scroll_key,
            "status": viewer.entry.status, "binary": viewer.entry.binary,
            "worktreePath": scope.worktree_path, "projectPath": scope.project_path,
            "viewMode": viewer.view_mode, "blameEligible": viewer.blame_eligible,
            "showEditorBootSpinner": viewer.shows_editor_boot_spinner,
            "contentScope": {
                "worktreePath": scope.worktree_path, "projectPath": scope.project_path,
                "baseBranch": scope.base_branch, "scope": scope.scope, "commitOid": scope.commit_oid,
                "range": scope.range,
            },
            "listed": listed.collect::<Vec<_>>(),
        });
        stand_in("DiffViewer", properties, VNode::empty())
    }

    fn warm_diff(
        &self,
        original: &'static str,
        modified: &'static str,
        on_drawn: Callback,
    ) -> Element {
        page().can("WarmDiff.onDrawn", move |_| on_drawn(()));
        stand_in(
            "WarmDiff",
            json!({ "original": original, "modified": modified }),
            VNode::empty(),
        )
    }

    fn diff_content_from_seed(&self, seed: &Value, file_path: &str) -> Option<DiffContent> {
        (seed["filePath"] == file_path)
            .then(|| serde_json::from_value(seed["content"].clone()).unwrap())
    }

    fn is_same_diff_content(&self, first: &DiffContent, second: &DiffContent) -> bool {
        first == second
    }

    fn fetch_diff_content(
        &self,
        input: GitFileContentInput,
        binary: bool,
        previous: Option<Shared<DiffContent>>,
    ) -> Answer<DiffContent> {
        let arguments = vec![json!(input), json!(binary), json!(previous.is_some())];
        self.call("diff.fetch", arguments)
    }

    fn open_changes_file_window(&self, params: PopOutChangesFileParams) {
        say("diff.openFileWindow", vec![json!(params)]);
    }
}
