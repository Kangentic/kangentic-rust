//! The messages of `fixtures/record/system.ts`: the app itself, and the computer it runs on.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::error::Error;
use std::io::ErrorKind;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files as _;
use kangentic_agent_common::process::{
    Child, ChildEvent, ChildHandle, ChildStdio, CliStopMode, ExitStatus, NodeError, Processes,
    Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::agent_list::{CliPathOverrides, HostProbe, Inventory};
use kangentic_agent_launch::launch::SummarizeSlots;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::NamingCall;
use kangentic_automations::app::ErrorFacts;
use kangentic_config::config::{Values as SavedValues, app_config};
use kangentic_git_core::error::{GitError, PlainError};
use kangentic_git_core::process::git_command_error::GitCommandError;
use kangentic_git_core::process::git_detector::GitInfo;
use kangentic_git_worktrees::WorktreeError;
use kangentic_ipc_task_lifecycle::files::clipboard_image::{
    Clipboard, ClipboardEntry, PastedImages, Picture,
};
use kangentic_ipc_task_lifecycle::files::open_path::{PathOpener, SystemShell};
use kangentic_notifications::custom_sound::CustomSounds;
use kangentic_pop_out::MessageTarget;
use kangentic_shared_domain::config::deep_merge_config;
use kangentic_shared_types::{
    AgentDetectionInfo, AgentExecutionServer, AppConfig, CustomSoundPick, GitBranchChoice,
    GitDetectResult, GitResolveRefResult, NotificationEventKey, OrUnknown, Project,
    RemoteServerStatus, ShellGetAvailableResultItem, WindowCaptureRegionRect,
};
use kangentic_workflows::agent::agent_app::Settings;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use tokio::sync::mpsc;

use super::bench::{Answer, Bench, Values, replay};
use super::fake_disk::FakeDisk;
use super::world::{FakeApp, World};
use super::{now, typed};
use crate::app::{Failure, MainWindow};
use crate::system::Broadcasts;
use crate::system::agent_commands::AgentCommandMessages;
use crate::system::agents::{
    AgentCatalog, AgentHosts, AgentMessages, AskForName, InstalledAgentsNews, NamingAgent,
};
use crate::system::clipboard::{ClipboardMessages, ClipboardText};
use crate::system::dialogs::{Choice, DialogMessages, OpenDialog, OpenDialogs};
use crate::system::git::{GitMessages, ProjectGit};
use crate::system::handoffs::HandoffMessages;
use crate::system::notifications::{
    AppEventSounds, DesktopNotice, DesktopNotices, EventSounds, NoticeEvent, NotificationMessages,
};
use crate::system::settings::{
    AppBadge, BoardSettings, GlobalShortcuts, MobileBridge, SettingsFollowers, SettingsMessages,
    SettingsStore, WantedMobileBridge,
};
use crate::system::shell::{ExternalLinks, ShellMessages, Shells};
use crate::system::windows::{AppWindow, PagePicture, Pages, WindowMessages};

#[derive(Deserialize)]
struct SystemWorld {
    #[serde(flatten)]
    world: World,
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// Whether the app can have projects on a host.
    #[serde(default)]
    hosting: bool,
}

thread_local! {
    /// The app of the list that runs, for the stand-ins that have to be `Send`.
    static APP: RefCell<Option<Rc<FakeApp>>> = const { RefCell::new(None) };
}

fn running_app() -> Rc<FakeApp> {
    APP.with_borrow(|app| app.clone().unwrap())
}

type NoticeListener = Rc<dyn Fn(NoticeEvent)>;

/// Everything around the port but its windows.
struct Outside {
    fake: Rc<FakeApp>,
    notices: RefCell<Vec<NoticeListener>>,
}

impl Outside {
    /// An answer as the port's own type.
    fn later<T: DeserializeOwned + 'static>(
        &self,
        name: &str,
        values: Value,
    ) -> LocalBoxFuture<'static, Result<T, Failure>> {
        let answer = self.fake.later(name, values);
        Box::pin(async move { Ok(typed(answer.await?)) })
    }

    /// `quiet`, for a question that has more than one asker.
    fn known<T: DeserializeOwned>(&self, name: &str, first: &str) -> Option<T> {
        self.fake.quiet(name, first)
    }
}

/// The default settings with these changes.
pub(super) fn settings_with(changes: Option<SavedValues>) -> Arc<SavedValues> {
    let defaults: SavedValues = typed(json!(AppConfig::default()));
    Arc::new(deep_merge_config(defaults, &changes.unwrap_or_default()))
}

fn plain(failure: Failure) -> Caught {
    Caught::named("Error", &failure.to_string())
}

fn git_error(failure: Failure) -> WorktreeError {
    let text = failure.to_string();
    let of_git = ["fatal: ", "You have not ", "xcrun: ", "error launching "];
    if of_git.iter().any(|start| text.starts_with(start)) {
        return GitError::from(GitCommandError::new("", &text, 128, &["branch"], None)).into();
    }
    GitError::from(PlainError::new(text)).into()
}

impl SettingsStore for Outside {
    fn load(&self) -> Arc<SavedValues> {
        settings_with(self.known("config", ""))
    }

    fn effective(&self, project_path: Option<&str>) -> Arc<SavedValues> {
        let changes = self.known("effective", project_path.unwrap_or("none"));
        settings_with(changes.or_else(|| self.known("config", "")))
    }

    fn save(&self, changes: &SavedValues) -> bool {
        let saved: Option<bool> = self.fake.tell("save", json!([changes]));
        saved.unwrap_or(true)
    }

    fn save_later(&self, changes: &SavedValues) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(SettingsStore::save(self, changes)))
    }

    fn project_overrides(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Option<SavedValues>> {
        Box::pin(ready(self.known("overrides", project_path)))
    }

    fn known_project_overrides(&self, project_path: &str) -> Option<SavedValues> {
        self.known("overrides", project_path)
    }

    fn save_project_overrides(&self, project_path: &str, overrides: SavedValues) {
        self.fake
            .tell("save-overrides", json!([project_path, overrides]))
    }

    fn project_overrides_written(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let written = self.later::<Option<bool>>("overrides-written", json!([project_path]));
        Box::pin(async move { written.await.unwrap().unwrap_or(true) })
    }
}

impl Settings for Outside {
    fn effective(&self, project_path: &str) -> Rc<AppConfig> {
        Rc::new(app_config(&SettingsStore::effective(
            self,
            Some(project_path),
        )))
    }

    fn global(&self) -> Rc<AppConfig> {
        Rc::new(app_config(&self.load()))
    }

    fn default_base_branch(&self, _: &str) -> String {
        unreachable!()
    }
}

impl BoardSettings for Outside {
    fn branch_and_stop_script(
        &self,
        other: Option<&str>,
        project_path: Option<&str>,
    ) -> LocalBoxFuture<'static, (Option<String>, Option<String>)> {
        let branch = self.known("board-branch", other.unwrap_or("open"));
        let stop_script = project_path.and_then(|path| self.known("stop-script", path));
        Box::pin(ready((branch, stop_script)))
    }
}

impl MobileBridge for Outside {
    fn reconcile(&self, wanted: WantedMobileBridge) {
        let wanted = json!({ "enabled": wanted.enabled, "relayUrl": wanted.relay_url });
        self.fake.tell("reconcile-bridge", json!([wanted]))
    }
}

impl AppBadge for Outside {
    fn refresh(&self) {
        self.fake.tell("refresh-badge", json!([]))
    }
}

impl SettingsFollowers for Outside {
    fn apply_runtime(&self, project_path: Option<&str>) {
        self.fake.tell("apply-runtime", json!([project_path]))
    }

    fn refresh_plan_approvals(&self) {
        self.fake.tell("refresh-plan-approvals", json!([]))
    }

    fn forget_agent_list(&self) {
        self.fake.tell("forget-agent-list", json!([]))
    }

    fn accounts_changed(&self) {
        self.fake.tell("accounts-changed", json!([]))
    }

    fn forget_found_agents(&self) {
        self.fake.tell("forget-detected", json!([]))
    }

    fn sync_tools_file(&self, project_id: &str, project_path: &str) {
        self.fake
            .tell("sync-mcp", json!([project_id, project_path]))
    }

    fn reconcile_embed_worker(&self) {
        self.fake.tell("reconcile-embed", json!([]))
    }

    fn start_pull_requests(&self, project: &Project) {
        self.fake.tell("start-pull-requests", json!([project.id]))
    }

    fn start_fetches(&self, project: &Project) {
        self.fake.tell("start-fetch", json!([project.id]))
    }

    fn start_index(&self, project: &Project) {
        self.fake.tell("start-index", json!([project.id]))
    }
}

impl Broadcasts for Outside {
    fn broadcast(&self, channel: &str) {
        self.fake.tell("broadcast", json!([channel]))
    }
}

impl GlobalShortcuts for Outside {
    fn is_registered(&self, accelerator: &str) -> bool {
        self.known("is-registered", accelerator).unwrap_or_default()
    }

    fn register(&self, accelerator: &str) -> Result<bool, Failure> {
        let registered = self.fake.ask("register", json!([accelerator]))?;
        Ok(registered.as_bool().unwrap_or(true))
    }

    fn unregister(&self, accelerator: &str) {
        self.fake.tell("unregister", json!([accelerator]))
    }
}

impl InstalledAgentsNews for Outside {
    fn installed_agents_changed(&self) {
        self.fake.tell("installed-agents-changed", json!([]))
    }
}

impl AgentCatalog for Outside {
    fn list(
        &self,
        cli_paths: &CliPathOverrides,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>> {
        let agents = self.later("list-agents", json!([cli_paths, force_refresh]));
        Box::pin(async move { agents.await.map_err(plain) })
    }

    fn list_on_host(
        &self,
        host_id: &str,
        probe: HostProbe,
        force_refresh: bool,
    ) -> LocalBoxFuture<'static, Result<Inventory, Caught>> {
        let agents = self.later("list-on-host", json!([host_id, force_refresh]));
        drop(probe("claude"));
        Box::pin(async move { agents.await.map_err(plain) })
    }

    fn name_learned_models(
        &self,
        agents: &[AgentDetectionInfo],
        learned: &IndexMap<String, Vec<String>>,
    ) -> Vec<AgentDetectionInfo> {
        self.fake.bench.log(json!(["name-models", agents, learned]));
        let mut agents = agents.to_vec();
        for agent in &mut agents {
            agent.display_name = "With its models".to_owned();
        }
        agents
    }

    fn runs_on_servers(&self, agent_name: &str) -> bool {
        agent_name == "remote"
    }

    fn probe_server(
        &self,
        agent_name: &str,
        server: AgentExecutionServer,
    ) -> Option<LocalBoxFuture<'static, Result<RemoteServerStatus, Caught>>> {
        assert_eq!(agent_name, "remote");
        let probed = self.later("probe-server", json!([server]));
        Some(Box::pin(async move { probed.await.map_err(plain) }))
    }
}

impl AgentHosts for Outside {
    fn host_of(&self, project_path: &str) -> Result<Option<String>, Failure> {
        Ok(self.known("host-of", project_path))
    }

    fn probe(&self, host_id: &str) -> HostProbe {
        let host_id = host_id.to_owned();
        Arc::new(move |cli_name| {
            let event = json!(["probe-agent", host_id, cli_name]);
            running_app().bench.log(event);
            Box::pin(std::future::pending())
        })
    }
}

impl NamingAgent for Outside {
    fn resolve(
        &self,
        project_path: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<AskForName, String>> {
        let found = self
            .fake
            .later("resolve-agent", json!([project_path, "naming"]));
        let fake = self.fake.clone();
        Box::pin(async move {
            let found = found.await.unwrap();
            if found["ok"] != true {
                return Err(typed(found["reason"].clone()));
            }
            let ask: AskForName = Box::new(move |prompt, call: NamingCall| {
                let said = json!({ "projectId": call.project_id, "job": call.job, "taskId": call.task_id });
                let name = fake.later("name-call", json!([prompt, said]));
                Box::pin(async move { Ok(typed(name.await?)) })
            });
            Ok(ask)
        })
    }
}

/// The recorder gives an error that starts with a system code that code.
impl ErrorFacts for Outside {
    fn caught(&self, error: &(dyn Error + 'static)) -> Caught {
        let message = error.to_string();
        let code = message.starts_with("EACCES").then_some("EACCES");
        let facts = json!({ "name": "Error", "message": message, "code": code });
        Caught::new(typed(facts), None)
    }
}

impl Shells for Outside {
    fn available(&self) -> LocalBoxFuture<'static, Vec<ShellGetAvailableResultItem>> {
        Box::pin(self.later("shells", json!([])).map(Result::unwrap))
    }

    fn default_shell(&self) -> LocalBoxFuture<'static, String> {
        Box::pin(self.later("default-shell", json!([])).map(Result::unwrap))
    }
}

impl SystemShell for Outside {
    fn open_path(&self, path: &str) -> LocalBoxFuture<'static, Result<String, Failure>> {
        self.later("open-path", json!([path]))
    }

    fn show_item_in_folder(&self, path: &str) {
        self.fake.tell("show-item", json!([path]))
    }
}

impl ExternalLinks for Outside {
    fn open(&self, url: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.later("open-external", json!([url]))
    }
}

/// A command that was not really started.
struct FakeCommand(Option<u32>);

impl ChildHandle for FakeCommand {
    fn pid(&self) -> Option<u32> {
        self.0
    }

    fn exit_status(&self) -> ExitStatus {
        unreachable!()
    }

    fn write_stdin(&self, _: &[u8]) {
        unreachable!()
    }

    fn end_stdin(&self) {
        unreachable!()
    }

    fn kill(&self, _: Signal) -> bool {
        unreachable!()
    }

    fn is_hosted(&self) -> bool {
        true
    }

    fn stop_tree(&self, _: CliStopMode) {
        unreachable!()
    }
}

/// This computer, on which nothing may start.
struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        panic!("{command} was started outside of the host");
    }

    fn signal(&self, target: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        panic!("a signal to {target:?}");
    }
}

/// The host that starts programs, which only writes them down.
fn fake_host(platform: Platform) -> OffMain {
    let off_main = OffMain::new(Arc::new(NoProcesses), platform, None);
    // The one who is told of the events has to stay reachable.
    let senders = Mutex::new(Vec::new());
    off_main.set_cli_spawner(Some(Arc::new(move |command, args, options| {
        let said = json!({
            "cwd": options.cwd,
            "shell": options.shell,
            "detached": options.detached,
            "stdio": if options.stdio == ChildStdio::Ignore { "ignore" } else { "pipe" },
            "windowsHide": options.windows_hide,
            "outlivesApp": options.outlives_app,
            "userCommand": options.user_command,
        });
        let pid: Option<u32> = running_app().tell("spawn", json!([command, args, said]));
        let (sender, events) = mpsc::unbounded_channel();
        let event = if pid.is_some() {
            ChildEvent::Spawned
        } else {
            ChildEvent::Failed(NodeError {
                message: "spawn ENOENT".to_owned(),
                code: None,
            })
        };
        sender.send(event).unwrap();
        senders.lock().unwrap().push(sender);
        Child {
            handle: Arc::new(FakeCommand(pid)),
            events,
        }
    })));
    off_main
}

impl ProjectGit for Outside {
    fn forget_found(&self) {
        self.fake.tell("forget-git", json!([]))
    }

    fn detect(&self) -> LocalBoxFuture<'static, GitInfo> {
        let found = self.later::<GitDetectResult>("detect-git", json!([]));
        Box::pin(async move {
            let found = found.await.unwrap();
            GitInfo {
                found: found.found,
                path: found.path,
                version: found.version,
                meets_minimum: found.meets_minimum,
            }
        })
    }

    fn is_project_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let is_repo = self.known("is-project-repo", project_path).unwrap_or(true);
        Box::pin(async move { is_repo })
    }

    fn is_repo(&self, project_path: &str) -> LocalBoxFuture<'static, bool> {
        let is_repo = self.known("is-repo", project_path).unwrap_or(true);
        Box::pin(async move { is_repo })
    }

    fn is_on_host(&self, project_path: &str) -> bool {
        self.known("is-remote", project_path).unwrap_or_default()
    }

    fn branches(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<GitBranchChoice>, WorktreeError>> {
        let branches = self.later("branches", json!([project_path]));
        Box::pin(async move { branches.await.map_err(git_error) })
    }

    fn resolve_ref(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, GitResolveRefResult> {
        let resolved = self.later("resolve-ref", json!([project_path, reference]));
        Box::pin(resolved.map(Result::unwrap))
    }

    fn resolve_ref_and_fetch_tag(
        &self,
        project_path: &str,
        reference: &str,
    ) -> LocalBoxFuture<'static, Result<GitResolveRefResult, WorktreeError>> {
        let resolved = self.later("resolve-ref-with-tag", json!([project_path, reference]));
        Box::pin(async move { resolved.await.map_err(git_error) })
    }
}

/// The members that are there.
fn present<const COUNT: usize>(members: [(&str, Option<Value>); COUNT]) -> Value {
    let members = members.into_iter();
    let members = members.filter_map(|(name, value)| Some((name.to_owned(), value?)));
    Value::Object(members.collect::<Map<_, _>>())
}

impl OpenDialogs for Outside {
    fn show(&self, dialog: OpenDialog) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Chosen {
            canceled: bool,
            file_paths: Vec<String>,
        }
        let properties = match dialog.choice {
            Choice::File => json!(["openFile"]),
            Choice::Folder => json!(["openDirectory"]),
            Choice::NewOrOldFolder => json!(["openDirectory", "createDirectory"]),
        };
        assert_eq!(dialog.filter, None);
        let options = present([
            ("properties", Some(properties)),
            ("title", dialog.title.map(Value::from)),
            ("buttonLabel", dialog.button_label.map(Value::from)),
            ("message", dialog.message.map(Value::from)),
            ("defaultPath", dialog.default_path.map(Value::from)),
        ]);
        let chosen = self.later::<Chosen>("dialog", json!([options]));
        Box::pin(async move {
            let chosen = chosen.await?;
            Ok(if chosen.canceled {
                Vec::new()
            } else {
                chosen.file_paths
            })
        })
    }
}

impl DesktopNotices for Outside {
    fn is_supported(&self) -> bool {
        self.known("supported", "").unwrap_or(true)
    }

    fn show(&self, notice: DesktopNotice, heard: Rc<dyn Fn(NoticeEvent)>) {
        self.notices.borrow_mut().push(heard);
        let options = present([
            ("title", Some(json!(notice.title))),
            ("body", Some(json!(notice.body))),
            ("silent", notice.silent.map(Value::from)),
            ("id", notice.id.map(Value::from)),
            ("groupId", Some(json!(notice.group_id))),
        ]);
        self.fake.tell("notify", json!([options]))
    }
}

impl EventSounds for Outside {
    fn pick(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<CustomSoundPick, Failure>> {
        self.later("pick-sound", json!([event]))
    }

    fn read(
        &self,
        event: OrUnknown<NotificationEventKey>,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<u8>>, Failure>> {
        self.later("read-sound", json!([event]))
    }
}

struct FakePicture(Vec<u8>);

impl Picture for FakePicture {
    fn is_empty(&self) -> bool {
        self.0.first().is_none_or(|first| *first == 0)
    }

    fn size(&self) -> (f64, f64) {
        (10.0, 10.0)
    }

    fn resized(&self, _: f64, _: f64) -> Rc<dyn Picture> {
        unreachable!()
    }

    fn to_png(&self) -> Vec<u8> {
        self.0.clone()
    }
}

struct FakeEntry(IndexMap<String, Vec<u8>>);

impl ClipboardEntry for FakeEntry {
    fn types(&self) -> Vec<String> {
        self.0.keys().cloned().collect()
    }

    fn bytes<'a>(
        &'a self,
        content_type: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Vec<u8>>, Failure>> {
        Box::pin(async move { Ok(self.0.get(content_type).cloned()) })
    }
}

impl Clipboard for Outside {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>> {
        let entries = self.later::<Vec<IndexMap<String, Vec<u8>>>>("clipboard", json!([]));
        Box::pin(async move {
            let entries = entries.await?.into_iter();
            Ok(entries
                .map(|entry| Rc::new(FakeEntry(entry)) as Rc<dyn ClipboardEntry>)
                .collect())
        })
    }

    fn write_png(&self, _: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>> {
        unreachable!()
    }

    fn decode(&self, bytes: &[u8]) -> Rc<dyn Picture> {
        Rc::new(FakePicture(bytes.to_vec()))
    }
}

impl ClipboardText for Outside {
    fn write_text(&self, text: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.later("write-text", json!([text]))
    }
}

struct FakeWindow {
    fake: Rc<FakeApp>,
    name: &'static str,
    waits: RefCell<Vec<Box<dyn FnOnce()>>>,
}

impl FakeWindow {
    fn new(fake: &Rc<FakeApp>, name: &'static str) -> Rc<Self> {
        Rc::new(Self {
            fake: fake.clone(),
            name,
            waits: RefCell::default(),
        })
    }

    fn tell(&self, event: &str) {
        self.fake.tell(event, json!([self.name]))
    }

    fn is(&self, state: &str) -> bool {
        self.fake.quiet(state, self.name).unwrap_or_default()
    }
}

impl MessageTarget for FakeWindow {
    fn is_destroyed(&self) -> bool {
        MainWindow::is_destroyed(&*self.fake)
    }

    fn send(&self, channel: &str, values: &[Value]) {
        assert_eq!(self.name, "main");
        let values = std::iter::once(json!(channel)).chain(values.iter().cloned());
        self.fake.tell("send", values.collect())
    }
}

impl AppWindow for FakeWindow {
    fn minimize(&self) {
        self.tell("minimize");
    }

    fn maximize(&self) {
        self.tell("maximize");
    }

    fn unmaximize(&self) {
        self.tell("unmaximize");
    }

    fn restore(&self) {
        self.tell("restore");
    }

    fn show(&self) {
        self.tell("show");
    }

    fn focus(&self) {
        self.tell("focus");
    }

    fn close(&self) {
        self.tell("close");
    }

    fn flash(&self, flashes: bool) {
        self.fake.tell("flash", json!([self.name, flashes]))
    }

    fn is_maximized(&self) -> bool {
        self.is("maximized")
    }

    fn is_minimized(&self) -> bool {
        self.is("minimized")
    }

    fn is_focused(&self) -> bool {
        self.is("focused")
    }

    fn once_focused(&self, then: Box<dyn FnOnce()>) {
        self.waits.borrow_mut().push(then);
    }
}

struct FakePages {
    fake: Rc<FakeApp>,
    main: Rc<FakeWindow>,
    second: Rc<FakeWindow>,
}

struct Capture {
    fake: Rc<FakeApp>,
    bytes: Option<Vec<u8>>,
}

impl PagePicture for Capture {
    fn is_empty(&self) -> bool {
        self.bytes.is_none()
    }

    fn to_jpeg(&self, quality: u8) -> Vec<u8> {
        self.fake.bench.log(json!(["to-jpeg", quality]));
        self.bytes.clone().unwrap()
    }
}

/// The third page is in no window.
impl Pages for FakePages {
    fn main_window(&self) -> Rc<dyn AppWindow> {
        self.main.clone()
    }

    fn window_of(&self, page_id: u32) -> Option<Rc<dyn AppWindow>> {
        match page_id {
            1 => Some(self.main.clone()),
            2 => Some(self.second.clone()),
            _ => None,
        }
    }

    fn zoom(&self, page_id: u32) -> f64 {
        self.fake.quiet("zoom", &page_id.to_string()).unwrap_or(1.0)
    }

    fn capture(
        &self,
        page_id: u32,
        place: WindowCaptureRegionRect,
    ) -> LocalBoxFuture<'static, Result<Rc<dyn PagePicture>, Failure>> {
        let fake = self.fake.clone();
        let bytes = fake.later("capture", json!([page_id, place]));
        Box::pin(async move {
            let bytes = typed(bytes.await?);
            Ok(Rc::new(Capture { fake, bytes }) as Rc<dyn PagePicture>)
        })
    }
}

/// Every message of `system.ts`.
struct System {
    outside: Rc<Outside>,
    main: Rc<FakeWindow>,
    disk: Arc<FakeDisk>,
    settings: SettingsMessages,
    agents: AgentMessages,
    commands: AgentCommandMessages,
    shell: ShellMessages,
    git: GitMessages,
    dialogs: DialogMessages,
    windows: WindowMessages,
    notices: NotificationMessages,
    clipboard: ClipboardMessages,
    handoffs: HandoffMessages,
}

fn app(bench: &Rc<Bench>, world: SystemWorld, platform: Platform) -> System {
    let fake = FakeApp::new(bench, world.world);
    APP.set(Some(fake.clone()));
    let disk = Arc::new(FakeDisk::default());
    for (path, text) in &world.files {
        disk.put(path, text);
    }
    let outside = Rc::new(Outside {
        fake: fake.clone(),
        notices: RefCell::default(),
    });
    let main = FakeWindow::new(&fake, "main");
    let home = "/home/dev".to_owned();
    System {
        settings: SettingsMessages {
            repos: fake.repos(),
            settings: outside.clone(),
            boards: outside.clone(),
            followers: outside.clone(),
            bridge: outside.clone(),
            badge: outside.clone(),
            windows: outside.clone(),
            shortcuts: outside.clone(),
            is_dev_build: false,
            changing: Rc::default(),
        },
        agents: AgentMessages {
            repos: fake.repos(),
            settings: outside.clone(),
            catalog: outside.clone(),
            hosts: world.hosting.then(|| outside.clone() as Rc<dyn AgentHosts>),
            naming: outside.clone(),
            slots: Arc::new(SummarizeSlots::new()),
            timers: bench.timers.clone(),
            windows: outside.clone(),
            accounts: outside.clone(),
            reports: fake.clone(),
            error_facts: outside.clone(),
        },
        commands: AgentCommandMessages {
            open: fake.clone(),
            files: disk.clone(),
            platform,
            home: home.clone(),
        },
        shell: ShellMessages {
            app_version: "0.74.0".to_owned(),
            shells: outside.clone(),
            opener: PathOpener {
                shell: outside.clone(),
                timers: bench.timers.clone(),
                background: bench.clone(),
                reports: fake.clone(),
            },
            links: outside.clone(),
            files: disk.clone(),
            off_main: Arc::new(fake_host(platform)),
            find_helper: Rc::new(|| None),
            platform,
        },
        git: GitMessages {
            repos: fake.repos(),
            git: outside.clone(),
            reports: fake.clone(),
        },
        dialogs: DialogMessages {
            dialogs: outside.clone(),
            files: disk.clone(),
            platform,
            home,
            last_parent: Rc::default(),
        },
        windows: WindowMessages {
            pages: Rc::new(FakePages {
                fake: fake.clone(),
                main: main.clone(),
                second: FakeWindow::new(&fake, "second"),
            }),
        },
        notices: NotificationMessages {
            settings: outside.clone(),
            window: main.clone(),
            notices: outside.clone(),
            sounds: outside.clone(),
        },
        clipboard: ClipboardMessages {
            clipboard: outside.clone(),
            text: outside.clone(),
            pasted: Rc::new(PastedImages::new(disk.clone(), platform, "/tmp")),
            timers: bench.timers.clone(),
        },
        handoffs: HandoffMessages {
            repos: fake.repos(),
        },
        outside,
        main,
        disk,
    }
}

fn on_linux(bench: &Rc<Bench>, world: SystemWorld) -> System {
    app(bench, world, Platform::Linux)
}

/// What is sent over a channel, by a page.
struct Sent<'a> {
    page: u32,
    channel: String,
    values: &'a Values<'a>,
    first: usize,
}

impl Sent<'_> {
    fn get<T: DeserializeOwned>(&self, index: usize) -> T {
        self.values.get(self.first + index)
    }

    fn unknown(&self) -> ! {
        panic!("nothing listens to {}", self.channel)
    }
}

fn answered(result: Result<impl serde::Serialize, Failure>) -> Answer {
    Answer::Now(result.map(|answer| json!(answer)))
}

fn send_settings(messages: &SettingsMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "config:get" => {
            let project_id: Option<String> = sent.get(0);
            Answer::later(async move { Ok(json!(messages.get(project_id.as_deref()).await?)) })
        }
        "config:getGlobal" => now(messages.get_global()),
        "config:set" => {
            let changes = sent.get(0);
            Answer::later(async move { Ok(json!(messages.set(&changes).await)) })
        }
        "config:getProject" => {
            Answer::later(async move { Ok(json!(messages.get_project().await)) })
        }
        "config:getProjectByPath" => {
            let path: String = sent.get(0);
            Answer::later(async move { Ok(json!(messages.get_project_by_path(&path).await?)) })
        }
        "config:setProject" => {
            let overrides = sent.get(0);
            Answer::later(async move { Ok(json!(messages.set_project(overrides).await?)) })
        }
        "config:setProjectByPath" => {
            let (path, overrides): (String, _) = (sent.get(0), sent.get(1));
            Answer::later(async move {
                Ok(json!(messages.set_project_by_path(&path, overrides).await?))
            })
        }
        "config:syncDefaultToProjects" => {
            let defaults = sent.get(0);
            Answer::later(
                async move { Ok(json!(messages.sync_default_to_projects(&defaults).await?)) },
            )
        }
        "keybindings:probeGlobal" => now(messages.probe_global_keys(sent.get(0))),
        _ => sent.unknown(),
    }
}

fn send_agents(system: &System, sent: &Sent<'_>) -> Answer {
    let messages = system.agents.clone();
    match sent.channel.as_str() {
        "agent:list" => {
            let (force, path) = (sent.get(0), sent.get(1));
            Answer::later(async move { Ok(json!(messages.list(force, path).await?)) })
        }
        "agent:probeExecutionServer" => {
            let name: String = sent.get(0);
            Answer::later(async move { Ok(json!(messages.probe_execution_server(&name).await)) })
        }
        "agent:summarize" => {
            let input = sent.get(0);
            Answer::later(async move { Ok(json!(messages.summarize(input).await)) })
        }
        "agent:listCommands" => now(system.commands.list(sent.get(0))),
        _ => sent.unknown(),
    }
}

fn send_shell(messages: &ShellMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "app:getVersion" => now(messages.version()),
        "shell:getAvailable" => Answer::later(async move { Ok(json!(messages.available().await)) }),
        "shell:getDefault" => {
            Answer::later(async move { Ok(json!(messages.default_shell().await)) })
        }
        "shell:openPath" => {
            let path: String = sent.get(0);
            Answer::later(async move { Ok(json!(messages.open_path(&path).await)) })
        }
        "shell:openExternal" => messages
            .open_external(&sent.get::<String>(0))
            .map_or(Answer::Nothing, |opened| {
                Answer::later(async move { Ok(json!(opened.await?)) })
            }),
        "shell:showItemInFolder" => {
            messages.show_item_in_folder(&sent.get::<String>(0));
            Answer::Nothing
        }
        "shell:exec" => {
            let (command, cwd): (String, String) = (sent.get(0), sent.get(1));
            Answer::later(async move { Ok(json!(messages.exec(&command, &cwd).await?)) })
        }
        _ => sent.unknown(),
    }
}

fn send_git(messages: &GitMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "git:detect" => {
            let force = sent.get(0);
            Answer::later(async move { Ok(json!(messages.detect(force).await)) })
        }
        "git:listBranches" => {
            let project_id: Option<String> = sent.get(0);
            Answer::later(
                async move { Ok(json!(messages.list_branches(project_id.as_deref()).await?)) },
            )
        }
        "git:resolveRef" => {
            let values: [Value; 3] = [sent.get(0), sent.get(1), sent.get(2)];
            Answer::later(async move {
                let [reference, project_id, options] = &values;
                Ok(json!(
                    messages.resolve_ref(reference, project_id, options).await?
                ))
            })
        }
        _ => sent.unknown(),
    }
}

fn send_dialogs(messages: &DialogMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "dialog:selectFolder" => {
            let options = sent.get(0);
            Answer::later(async move { Ok(json!(messages.select_folder(options).await?)) })
        }
        "dialog:selectFile" => {
            let options = sent.get(0);
            Answer::later(async move { Ok(json!(messages.select_file(options).await?)) })
        }
        _ => sent.unknown(),
    }
}

fn send_window(messages: &WindowMessages, sent: &Sent<'_>) -> Answer {
    let (messages, page) = (messages.clone(), sent.page);
    match sent.channel.as_str() {
        "window:minimize" => messages.minimize(page),
        "window:maximize" => messages.maximize(page),
        "window:close" => messages.close(page),
        "window:flashFrame" => messages.flash_frame(page, sent.get(0)),
        "window:isFocused" => return now(messages.is_focused(page)),
        "window:captureRegion" => {
            let place: Value = sent.get(0);
            return Answer::later(
                async move { Ok(json!(messages.capture_region(page, &place).await)) },
            );
        }
        _ => sent.unknown(),
    }
    Answer::Nothing
}

fn send_notices(messages: &NotificationMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "notification:show" => {
            messages.show(sent.get(0));
            Answer::Nothing
        }
        "notification:pickSound" => {
            let event = sent.get(0);
            Answer::later(async move { Ok(json!(messages.pick_sound(event).await?)) })
        }
        "notification:readSound" => {
            let event = sent.get(0);
            Answer::later(async move { Ok(json!(messages.read_sound(event).await?)) })
        }
        _ => sent.unknown(),
    }
}

fn send_clipboard(messages: &ClipboardMessages, sent: &Sent<'_>) -> Answer {
    let messages = messages.clone();
    match sent.channel.as_str() {
        "clipboard:readImage" => {
            Answer::later(async move { Ok(json!(messages.read_image().await)) })
        }
        // The recording sends the bytes of a picture by another name.
        "clipboard:saveImage" => now(messages.save_image(None)),
        "clipboard:readSavedImage" => now(messages.read_saved_image(&sent.get(0))),
        "clipboard:writeText" => {
            let text: Value = sent.get(0);
            Answer::later(async move { Ok(json!(messages.write_text(&text).await?)) })
        }
        _ => sent.unknown(),
    }
}

fn notice_event(values: &Values<'_>) -> Option<NoticeEvent> {
    match values.text(1).as_str() {
        "click" => Some(NoticeEvent::Clicked),
        "failed" => Some(NoticeEvent::Failed(values.text(2))),
        _ => None,
    }
}

fn call(system: &System, method: &str, values: &Values<'_>) -> Answer {
    let sent = match method {
        "send" | "send-wrong" => Sent {
            page: 1,
            channel: values.text(0),
            values,
            first: 1,
        },
        "from" => Sent {
            page: values.get(0),
            channel: values.text(1),
            values,
            first: 2,
        },
        "save-now" => return now(system.settings.set_now(&values.get(0))),
        "agents-changed" => {
            system.agents.inventory_changed();
            return Answer::Nothing;
        }
        "save-picture" => return now(system.clipboard.save_image(Some(&values.get::<Vec<u8>>(0)))),
        "notice" => {
            let heard = system.outside.notices.borrow()[values.get::<usize>(0)].clone();
            if let Some(event) = notice_event(values) {
                heard(event);
            }
            return Answer::Nothing;
        }
        "window-focused" => {
            for then in system.main.waits.take() {
                then();
            }
            return Answer::Nothing;
        }
        "files" => return now(system.disk.files().keys().collect::<Vec<_>>()),
        other => panic!("no such step: {other}"),
    };
    match sent.channel.split(':').next().unwrap() {
        "config" | "keybindings" => send_settings(&system.settings, &sent),
        "agent" => send_agents(system, &sent),
        "app" | "shell" => send_shell(&system.shell, &sent),
        "git" => send_git(&system.git, &sent),
        "dialog" => send_dialogs(&system.dialogs, &sent),
        "window" => send_window(&system.windows, &sent),
        "notification" => send_notices(&system.notices, &sent),
        "clipboard" => send_clipboard(&system.clipboard, &sent),
        "handoff" => answered(system.handoffs.list(&sent.get::<String>(0))),
        _ => sent.unknown(),
    }
}

#[test]
fn keeps_the_settings_and_has_the_app_follow_them() {
    replay("system-settings", on_linux, call);
}

/// Answers each time with the same file. `None` is a dialog that does not open.
struct FileDialog(Option<&'static str>);

impl OpenDialogs for FileDialog {
    fn show(&self, dialog: OpenDialog) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        assert!(matches!(dialog.choice, Choice::File));
        assert!(!dialog.filter.unwrap().extensions.is_empty());
        let chosen = self.0.map(|path| vec![path.to_owned()]);
        let chosen = chosen.ok_or_else(|| Failure::from("The dialog did not open"));
        Box::pin(ready(chosen))
    }
}

/// A dialog that failed is told, and is not taken for one that the user closed.
#[tokio::test]
async fn a_sound_is_taken_from_the_chosen_file() {
    let disk = Arc::new(FakeDisk::default());
    disk.put("/music/gong.wav", "sound");
    let pick = |chosen: Option<&'static str>| {
        let sounds = AppEventSounds {
            sounds: CustomSounds {
                files: disk.clone(),
                platform: Platform::Linux,
                config_directory: "/data".to_owned(),
            },
            dialogs: Rc::new(FileDialog(chosen)),
        };
        sounds.pick(typed(json!("onAgentIdle")))
    };
    let failed = pick(None).await.unwrap_err();
    assert_eq!(failed.to_string(), "The dialog did not open");
    let picked = json!(pick(Some("/music/gong.wav")).await.unwrap());
    assert_eq!(
        picked,
        json!({ "status": "picked", "fileName": "gong.wav" })
    );
    let kept = disk.files();
    assert_eq!(kept["/data/notification-sounds/onAgentIdle.wav"], "sound");

    // The page is given the bytes of the kept sound, and none for an event without one.
    let sounds = AppEventSounds {
        sounds: CustomSounds {
            files: disk.clone(),
            platform: Platform::Linux,
            config_directory: "/data".to_owned(),
        },
        dialogs: Rc::new(FileDialog(None)),
    };
    let read = sounds.read(typed(json!("onAgentIdle"))).await.unwrap();
    assert_eq!(read, Some(b"sound".to_vec()));
    let none = sounds.read(typed(json!("onAgentCrash"))).await.unwrap();
    assert_eq!(none, None);
}

/// The original reads and saves the settings of all projects before it looks at the next message.
#[tokio::test]
async fn changes_of_the_settings_of_projects_go_one_after_the_other() {
    let bench = Bench::new();
    let world = typed(json!({ "projects": [{ "id": "q", "path": "/q" }] }));
    let messages = on_linux(&bench, world).settings;
    let [defaults, own]: [SavedValues; 2] =
        typed(json!([{ "theme": "light" }, { "theme": "moon" }]));
    let before = messages.changing.lock().await;
    let mut sync = Box::pin(messages.sync_default_to_projects(&defaults));
    let mut set = Box::pin(messages.set_project_by_path("/q", own));
    assert!((&mut sync).now_or_never().is_none());
    assert!((&mut set).now_or_never().is_none());
    drop(before);
    set.as_mut().now_or_never().ok_or(()).unwrap_err();
    sync.await.unwrap();
    set.await.unwrap();
    let mut events = bench.events();
    events.retain(|event| event[0] == "save-overrides");
    let saved = ["light", "moon"].map(|theme| json!(["save-overrides", "/q", { "theme": theme }]));
    assert_eq!(events, saved);
}

#[test]
fn lists_the_agents_and_names_a_task() {
    replay("system-agents", on_linux, call);
}

#[test]
fn finds_the_commands_and_skills_of_an_agent() {
    replay("system-commands-linux", on_linux, call);
    let on_windows = |bench: &Rc<Bench>, world| app(bench, world, Platform::Windows);
    replay("system-commands-windows", on_windows, call);
}

// runs-here: the commands are made up. Nothing is started, and no process gets a signal.
/// The recorder's disk has no links, and no file that cannot be read. What is expected follows from
/// `Dirent.isFile` and `isDirectory`, which are false for a link, and from `fs.accessSync(path, R_OK)`, which on
/// Windows only asks whether the file is there.
#[test]
fn passes_over_links_and_skills_it_may_not_read() {
    let names_on = |platform: Platform, unreadable| {
        let at = |path: &str| format!("{}{path}", if platform.is_windows() { "C:" } else { "" });
        let disk = FakeDisk::default();
        disk.put(&at("/work/.claude/commands/ship.md"), "Ship it");
        disk.put(&at("/work/.claude/skills/review/SKILL.md"), "Review it");
        disk.put(&at("/elsewhere/skill/SKILL.md"), "Another");
        disk.put(&at("/elsewhere/command.md"), "Another");
        for (link, target) in [
            ("commands/linked.md", "/elsewhere/command.md"),
            ("commands/folder", "/elsewhere"),
            ("skills/linked", "/elsewhere/skill"),
        ] {
            disk.put_link(&at(&format!("/work/.claude/{link}")), &at(target));
        }
        disk.fail(
            "read",
            &at("/work/.claude/skills/review/SKILL.md"),
            unreadable,
        );
        assert_eq!(
            disk.names_in(&at("/work/.claude/commands")).unwrap().len(),
            3
        );
        let messages = AgentCommandMessages {
            open: FakeApp::new(
                &Bench::new(),
                typed(json!({ "open": { "id": "p", "path": at("/work") } })),
            ),
            files: Arc::new(disk),
            platform,
            home: at("/home/dev"),
        };
        let commands = messages.list(None);
        commands
            .into_iter()
            .map(|command| command.name)
            .collect::<Vec<_>>()
    };
    for refusal in [ErrorKind::PermissionDenied, ErrorKind::Other] {
        assert_eq!(names_on(Platform::Linux, refusal), ["ship"]);
        assert_eq!(names_on(Platform::Windows, refusal), ["review", "ship"]);
    }
    // A folder of that name passes the question everywhere, and is then a skill that says nothing.
    assert_eq!(
        names_on(Platform::Linux, ErrorKind::IsADirectory),
        ["review", "ship"]
    );
}

#[test]
fn opens_paths_and_links_and_starts_what_the_user_wrote() {
    replay("system-shell", on_linux, call);
}

#[test]
fn opens_folders_of_windows_with_blanks_and_other_alphabets() {
    let on_windows = |bench: &Rc<Bench>, world| app(bench, world, Platform::Windows);
    replay("system-shell-windows", on_windows, call);
}

#[test]
fn answers_about_git_and_branches() {
    replay("system-git", on_linux, call);
}

/// Whether a failure is reported and whether the picker shows it are two decisions.
#[test]
fn shows_why_git_gave_no_branches() {
    replay("newer/git-branch-lists", on_linux, call);
}

#[test]
fn opens_dialogs_and_moves_the_window_of_a_page() {
    replay("system-windows", on_linux, call);
}

#[test]
fn shows_notices_with_the_sound_of_their_event() {
    replay("system-notices", on_linux, call);
}

#[test]
fn pastes_pictures_and_copies_text() {
    replay("system-clipboard", on_linux, call);
}

#[test]
fn lists_what_agents_left_for_each_other() {
    replay("system-handoffs", on_linux, call);
}
