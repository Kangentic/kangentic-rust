//! An app with real stores and a main process that says what a walk or a test makes it say. The tests use it too.
//! `../original/main.tsx` holds the main process of the original the same way.
#![allow(dead_code, reason = "each test and the pages use a part of it")]

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::future::{poll_fn, ready};
use std::rc::Rc;
use std::task::{Poll, Waker};

use dioxus::prelude::Callback;
use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::config::{DeepMergeOptions, deep_merge, deep_merge_config};
use kangentic_shared_types::*;
use kangentic_ui_hooks::format::datetime::LocalTime;
use kangentic_ui_hooks::git::use_base_ref_kind::BaseRefWindow;
use kangentic_ui_hooks::ipc_error;
use kangentic_ui_hooks::window::HooksWindow;
use kangentic_ui_pop_out::app::Pushes;
use kangentic_ui_settings_panel::app::SettingsWindow;
use kangentic_ui_settings_panel::settings::accounts::login_terminal::{
    HearLoginOutput, LoginWindow,
};
use kangentic_ui_settings_tabs::wait::after;
use kangentic_ui_stores::accounts::AccountsWindow;
use kangentic_ui_stores::config::ConfigWindow;
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::mobile::MobileWindow;
use kangentic_ui_stores::projects::{ProjectWindow, ProjectsState};
use kangentic_ui_stores::ssh::SshWindow;
use kangentic_ui_stores::toasts::{NewToast, Toasts};
use kangentic_ui_stores::usage_dashboard::UsageDashboardWindow;
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, ToastVariant, Window};
use kangentic_ui_stores::{Shared, Store, Subscription};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_board::git_branches::{BranchSource, BranchesAnswer};
use kangentic_ui_utils_board::page::Spawn;
use kangentic_ui_utils_text::projects::project_probe::ProjectPaths;
use kangentic_ui_utils_text::terminal::terminal_clipboard::Clipboard;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::board_desk::BoardFiles;

/// An answer, so many milliseconds after it was asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    #[serde(default)]
    pub after: i32,
    #[serde(flatten)]
    pub says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
pub enum Says {
    Ok { ok: Value },
    Error { error: String },
}

pub type Answers = HashMap<String, Given>;

/// `value` with `change` over it, as a settings file goes over the defaults.
pub fn merged<T: Serialize + DeserializeOwned + Clone>(
    value: &T,
    change: &Map<String, Value>,
) -> T {
    let Ok(Value::Object(base)) = serde_json::to_value(value) else {
        return value.clone();
    };
    let merged = deep_merge_config(base, change);
    serde_json::from_value(merged.into()).unwrap_or_else(|error| {
        tracing::error!(%error, "a change could not be read");
        value.clone()
    })
}

/// The maps the tabs save that main replaces whole: a part of `CONFIG_DICTIONARY_PATHS` of `config-manager.ts`.
const REPLACED_WHOLE: [&str; 6] = [
    "agent.cliPaths",
    "agent.executionServers",
    "agent.execution",
    "agent.launchOptions",
    "hotkeyOverrides",
    "terminal.colors",
];

fn saved_over(settings: &AppConfig, change: &Map<String, Value>) -> AppConfig {
    let options = DeepMergeOptions {
        replace_flat_maps: false,
        dictionary_paths: &REPLACED_WHOLE,
    };
    let Ok(Value::Object(base)) = serde_json::to_value(settings) else {
        return settings.clone();
    };
    let next = deep_merge(base, change, options);
    serde_json::from_value(next.into()).unwrap_or_else(|error| {
        tracing::error!(%error, "a saved change could not be read");
        settings.clone()
    })
}

/// The main process. It keeps the settings, and says to everything else what `answers` holds by the name of the
/// method in `window.electronAPI`. What has no answer there waits for [`MainProcess::release`].
#[derive(Default)]
pub struct MainProcess {
    pub answers: RefCell<Answers>,
    pub asked: RefCell<Vec<(&'static str, Value)>>,
    pub global: RefCell<AppConfig>,
    /// By the path of the project.
    pub overrides: RefCell<HashMap<String, ConfigPatch>>,
    pub files: RefCell<BoardFiles>,
    /// Reads of the files that wait for [`MainProcess::release`].
    pub held: RefCell<HashSet<&'static str>>,
    /// What the General tab does once a project was moved.
    pub relocated: RefCell<Option<Callback<Shared<Project>>>>,
    /// The failures that were reported. The same one is reported once.
    reported: RefCell<HashSet<String>>,
    late: Rc<Late>,
    listeners: Rc<RefCell<Vec<Listener>>>,
}

/// Who hears a push, by its channel.
struct Listener {
    id: u64,
    channel: &'static str,
    hear: Rc<dyn Fn(Value)>,
}

impl Pushes for MainProcess {
    fn hear(&self, channel: &'static str, listener: Box<dyn Fn(Value)>) -> Subscription {
        let mut listeners = self.listeners.borrow_mut();
        let id = listeners.last().map_or(0, |last| last.id + 1);
        listeners.push(Listener {
            id,
            channel,
            hear: Rc::from(listener),
        });
        let all = Rc::downgrade(&self.listeners);
        Subscription::new(move || {
            if let Some(all) = all.upgrade() {
                all.borrow_mut().retain(|listener| listener.id != id);
            }
        })
    }
}

/// Answers that a test gives after the question.
#[derive(Default)]
struct Late {
    answers: RefCell<HashMap<&'static str, Result<Value, CaughtError>>>,
    waiting: RefCell<Vec<Waker>>,
}

fn plain(message: String) -> CaughtError {
    CaughtError {
        name: Some("Error".to_owned()),
        message,
        ..CaughtError::default()
    }
}

impl MainProcess {
    pub fn tell(&self, name: &'static str, told: Value) {
        self.asked.borrow_mut().push((name, told));
    }

    /// Tells the window something by itself.
    pub fn push(&self, channel: &str, told: &Value) {
        let listeners = self.listeners.borrow();
        let hears: Vec<_> = listeners
            .iter()
            .filter(|listener| listener.channel == channel)
            .map(|listener| listener.hear.clone())
            .collect();
        drop(listeners);
        for hear in hears {
            hear(told.clone());
        }
    }

    /// Reports a failure, as `reportRendererFailure` does.
    pub fn report(&self, area: &str, operation: &str, error: &CaughtError) {
        let failure = format!(
            "{area}:{operation}:{}",
            error.name.as_deref().unwrap_or_default()
        );
        if self.reported.borrow_mut().insert(failure) {
            self.tell("report", json!([area, operation]));
        }
    }

    /// Answers a question, and writes it down.
    pub fn ask(&self, name: &'static str, given: Value) -> Answer<Value> {
        self.tell(name, given.clone());
        if let Some(answer) = self.say(name) {
            return answer;
        }
        if self.held.borrow().contains(name) {
            return self.wait(name);
        }
        match self.change_files(name, &given) {
            Some(answer) => Box::pin(ready(Ok(answer))),
            None => self.wait(name),
        }
    }

    /// Answers a question that every tab asks by itself, which is not written down.
    pub fn read(&self, name: &'static str, answer: Value) -> Answer<Value> {
        if let Some(answer) = self.say(name) {
            answer
        } else if self.held.borrow().contains(name) {
            self.wait(name)
        } else {
            Box::pin(ready(Ok(answer)))
        }
    }

    fn wait(&self, name: &'static str) -> Answer<Value> {
        let late = self.late.clone();
        Box::pin(poll_fn(move |context| {
            if let Some(answer) = late.answers.borrow_mut().remove(name) {
                return Poll::Ready(answer);
            }
            late.waiting.borrow_mut().push(context.waker().clone());
            Poll::Pending
        }))
    }

    /// Answers one question that is still waiting.
    pub fn release(&self, name: &'static str, answer: Value) {
        self.settle(name, Ok(answer));
    }

    /// One question that is still waiting fails.
    pub fn refuse(&self, name: &'static str, error: &str) {
        self.settle(name, Err(plain(error.to_owned())));
    }

    fn settle(&self, name: &'static str, answer: Result<Value, CaughtError>) {
        self.late.answers.borrow_mut().insert(name, answer);
        for waiting in self.late.waiting.take() {
            waiting.wake();
        }
    }

    fn say(&self, name: &str) -> Option<Answer<Value>> {
        let Given { after: delay, says } = self.answers.borrow().get(name)?.clone();
        Some(Box::pin(async move {
            if delay > 0 {
                after(delay).await;
            }
            match says {
                Says::Ok { ok } => Ok(ok),
                Says::Error { error } => Err(plain(error)),
            }
        }))
    }

    fn call<T: DeserializeOwned + 'static>(&self, name: &'static str, given: Value) -> Answer<T> {
        typed(self.ask(name, given))
    }

    /// Writes a change of the settings, unless a walk says how that goes.
    fn save(
        &self,
        name: &'static str,
        given: Value,
        keep: impl FnOnce(&Self),
    ) -> Answer<ConfigSetResult> {
        self.tell(name, given);
        if let Some(answer) = self.say(name) {
            return typed(answer);
        }
        keep(self);
        Box::pin(ready(Ok(ConfigSetResult { persisted: true })))
    }

    /// The methods that were asked for since the last call.
    pub fn heard(&self) -> Vec<Value> {
        let asked = self.asked.take().into_iter();
        asked.map(|(name, given)| json!([name, given])).collect()
    }
}

fn typed<T: DeserializeOwned + 'static>(answer: Answer<Value>) -> Answer<T> {
    Box::pin(async move {
        serde_json::from_value(answer.await?).map_err(|error| plain(error.to_string()))
    })
}

fn page_classes() -> Option<web_sys::DomTokenList> {
    let document = kangentic_ui_common::page::window()?.document()?;
    Some(document.document_element()?.class_list())
}

pub struct Desk {
    pub main: Rc<MainProcess>,
    screens: Screens,
    projects: Store<ProjectsState>,
    pub toasts: RefCell<Option<Toasts>>,
    ids: Cell<u32>,
    now: Rc<dyn Fn() -> i64>,
}

impl Desk {
    pub fn new(
        main: Rc<MainProcess>,
        projects: Store<ProjectsState>,
        now: Rc<dyn Fn() -> i64>,
    ) -> Self {
        Self {
            main,
            screens: Screens::here(),
            projects,
            toasts: RefCell::default(),
            ids: Cell::default(),
            now,
        }
    }
}

/// Methods that ask the main process with what they are given.
macro_rules! asks {
    ($(fn $name:ident($($argument:ident: $type:ty),*) -> $answer:ty = $method:literal;)*) => {
        $(fn $name(&self, $($argument: $type),*) -> Answer<$answer> {
            self.main.call($method, json!([$($argument),*]))
        })*
    };
}

impl Window for Desk {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        (self.now)()
    }

    fn current_project(&self) -> Option<OpenProject> {
        let project = self.projects.get().current_project.clone()?;
        Some(OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        if let Some(toasts) = &*self.toasts.borrow() {
            toasts.add_toast(NewToast {
                reported: toast.reported == Some(true),
                ..NewToast::timed(toast.variant, toast.title, toast.message)
            });
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        ipc_error::describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_error::ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, error: &CaughtError) {
        self.main.report(area, operation, error);
    }

    fn as_sentence(&self, reason: &str) -> String {
        ipc_error::as_sentence(reason)
    }
}

impl Spawn for Desk {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }
}

impl HooksWindow for Desk {
    fn current_project_id(&self) -> Option<String> {
        self.current_project().map(|project| project.id)
    }

    fn add_toast(&self, toast: NewToast) {
        if let Some(toasts) = &*self.toasts.borrow() {
            toasts.add_toast(toast);
        }
    }

    /// In UTC, as the recordings are.
    fn local_time(&self) -> LocalTime {
        LocalTime {
            zone: TimeZone::UTC,
            ..LocalTime::at((self.now)() as f64)
        }
    }

    fn open_task(&self, project_id: &str, task_id: &str) {
        self.main.tell("openTask", json!([project_id, task_id]));
    }
}

impl BranchSource for Desk {
    fn current_project_id(&self) -> Option<String> {
        HooksWindow::current_project_id(self)
    }

    fn list_branches(&self, project_id: Option<&str>) -> LocalBoxFuture<'static, BranchesAnswer> {
        let given = project_id.map_or_else(|| json!([]), |id| json!([id]));
        self.main.call("git.listBranches", given)
    }
}

impl BaseRefWindow for Desk {
    asks! {
        fn resolve_ref(reference: &str, project_id: Option<&str>, fetch_tag: bool) -> GitResolveRefResult = "git.resolveRef";
    }
}

impl ProjectPaths for Desk {
    fn probe_path(
        &self,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<ProjectPathProbe, CaughtError>> {
        self.main.call("projects.probePath", json!([project_path]))
    }
}

impl IdWindow for Desk {
    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("id-{}", self.ids.get())
    }
}

impl FeatureWindow for Desk {
    fn track_feature_used(&self, feature: &'static str) {
        self.main
            .tell("analytics.trackFeatureUsed", json!([feature]));
    }
}

impl ConfigWindow for Desk {
    /// The original asks for the settings of the open project, whose overrides these are.
    fn config(&self) -> Answer<AppConfig> {
        let global = self.main.global.borrow().clone();
        let path = self.current_project().map(|project| project.path);
        let overrides = self.main.overrides.borrow();
        let own = path.and_then(|path| overrides.get(&path));
        let config = own.map_or_else(|| global.clone(), |own| merged(&global, &own.0));
        Box::pin(ready(Ok(config)))
    }

    fn global_config(&self) -> Answer<AppConfig> {
        Box::pin(ready(Ok(self.main.global.borrow().clone())))
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.main.save("config.set", json!([patch]), |main| {
            let next = saved_over(&main.global.borrow(), &patch.0);
            main.global.replace(next);
        })
    }

    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult> {
        self.main
            .save("localArtifacts.saveDesignGuide", json!([edit]), |main| {
                let mut next = main.global.borrow().clone();
                let artifacts = next.artifacts.get_or_insert_default();
                artifacts.design_guide_changes = Some(edit.changes.clone());
                main.global.replace(next);
            })
    }

    fn project_overrides(&self, path: &str) -> Answer<Option<ConfigPatch>> {
        Box::pin(ready(Ok(self.main.overrides.borrow().get(path).cloned())))
    }

    fn set_project_overrides(
        &self,
        path: &str,
        overrides: &ConfigPatch,
    ) -> Answer<ConfigSetResult> {
        let given = json!([path, overrides]);
        self.main
            .save("config.setProjectOverridesByPath", given, |main| {
                let kept = (path.to_owned(), overrides.clone());
                main.overrides.borrow_mut().extend([kept]);
            })
    }

    asks! {
        fn app_version() -> String = "app.getVersion";
        fn detect_git(force_refresh: Option<bool>) -> GitDetectResult = "git.detect";
        fn agents(force_refresh: Option<bool>) -> Vec<AgentDetectionInfo> = "agents.list";
    }

    fn set_config_now(&self, _: &ConfigPatch) {}
    fn leave_settings_field(&self) {}
    fn remember_theme(&self, _: &OrUnknown<ThemeMode>) {}

    fn paint_theme(&self, theme: &OrUnknown<ThemeMode>) {
        let Some(classes) = page_classes() else {
            return;
        };
        let names = classes.value();
        let kept = names.split(' ').filter(|name| !name.starts_with("theme-"));
        let mut next: Vec<&str> = kept.collect();
        let theme = theme.known().map_or("dark", ThemeMode::as_str);
        let class = format!("theme-{theme}");
        if theme != "dark" {
            next.push(&class);
        }
        classes.set_value(&next.join(" "));
    }

    fn turn_motion(&self, on: bool) {
        if let Some(classes) = page_classes() {
            // Fails only for a class that is empty or has a space.
            let _ = classes.toggle_with_force("no-motion", !on);
        }
    }
}

impl UsageDashboardWindow for Desk {
    asks! {
        fn dashboard_stats(scope: &UsageStatsScope, period: &OrUnknown<UsageTimePeriod>, drill: Option<UsageDayDrill>, custom_window: Option<UsageCustomWindow>) -> UsageDashboardStats = "usage.getDashboardStats";
    }
}

impl ProjectWindow for Desk {
    asks! {
        fn list_projects() -> Vec<Project> = "projects.list";
        fn create_project(input: &ProjectCreateInput) -> Project = "projects.create";
        fn delete_project(id: &str) -> ProjectDeleteResult = "projects.delete";
        fn open_project(id: &str) -> () = "projects.open";
        fn open_project_row() -> Option<Project> = "projects.getCurrent";
        fn open_project_by_path(path: &str, overrides: Option<&ProjectOpenByPathOverrides>) -> Project = "projects.openByPath";
        fn probe_project_path(path: &str) -> ProjectPathProbe = "projects.probePath";
        fn ensure_git(path: &str) -> ProjectEnsureGitResult = "projects.ensureGit";
        fn reorder_projects(ids: &[String]) -> () = "projects.reorder";
        fn rename_project(id: &str, name: &str) -> Project = "projects.rename";
        fn relocate_project(id: &str, path: &str, options: Option<ProjectRelocateOptions>) -> ProjectRelocateResult = "projects.relocate";
        fn set_project_group(id: &str, group_id: Option<&str>) -> () = "projects.setGroup";
        fn set_project_agent(id: &str, agent: &str) -> Option<Project> = "projects.setDefaultAgent";
        fn set_project_model(id: &str, model: Option<&str>) -> Option<Project> = "projects.setDefaultModel";
        fn set_project_effort(id: &str, effort: Option<&str>) -> Option<Project> = "projects.setDefaultEffort";
        fn paused_tasks() -> PausedTasksByProject = "projects.pausedTasks";
        fn list_boards() -> BoardsByProject = "projectBoards.list";
        fn create_board(project_id: &str, input: &ProjectBoardCreateInput) -> CreatedProjectBoard = "projectBoards.create";
        fn rename_board(project_id: &str, board_id: &str, name: &str) -> RenamedProjectBoard = "projectBoards.rename";
        fn reorder_boards(project_id: &str, ids: &[String]) -> ReorderedProjectBoards = "projectBoards.reorder";
        fn delete_board(project_id: &str, board_id: &str) -> ProjectBoardDeleteResult = "projectBoards.delete";
        fn list_groups() -> Vec<ProjectGroup> = "projectGroups.list";
        fn create_group(input: &ProjectGroupCreateInput) -> ProjectGroup = "projectGroups.create";
        fn update_group(id: &str, name: &str) -> ProjectGroup = "projectGroups.update";
        fn delete_group(id: &str) -> () = "projectGroups.delete";
        fn reorder_groups(ids: &[String]) -> () = "projectGroups.reorder";
        fn set_group_collapsed(id: &str, collapsed: bool) -> () = "projectGroups.setCollapsed";
    }
}

impl MobileWindow for Desk {
    asks! {
        fn mobile_status() -> MobileBridgeStatus = "mobile.getStatus";
        fn mobile_devices() -> Vec<MobilePairedDevice> = "mobile.listDevices";
        fn start_mobile_pairing() -> MobileStartPairingResult = "mobile.startPairing";
        fn cancel_mobile_pairing() -> () = "mobile.cancelPairing";
        fn revoke_mobile_device(device_id: &str) -> () = "mobile.revokeDevice";
        fn rename_mobile_device(device_id: &str, display_name: &str) -> () = "mobile.renameDevice";
        fn set_mobile_device_capabilities(device_id: &str, capabilities: &[MobileCapabilityVerb]) -> () = "mobile.setDeviceCapabilities";
    }
}

impl SshWindow for Desk {
    asks! {
        fn detect_ssh_client(options: Option<SshDetectClientOptions>) -> SshClientStatus = "ssh.detectClient";
        fn list_ssh_hosts() -> Vec<SshHostStatus> = "ssh.listHosts";
        fn probe_host_key(destination: &str) -> SshHostKeyProbe = "ssh.probeHostKey";
        fn list_ssh_config_hosts() -> Vec<SshConfigHost> = "ssh.listConfigHosts";
        fn add_ssh_host(input: &SshHostAddInput) -> SshHostStatus = "ssh.addHost";
        fn remove_ssh_host(host_id: &str) -> () = "ssh.removeHost";
        fn clear_ssh_host_data(host_id: &str) -> SshClearHostDataResult = "ssh.clearHostData";
        fn update_ssh_host(host_id: &str, input: &SshHostUpdateInput) -> SshHostStatus = "ssh.updateHost";
        fn reconnect_ssh_host(host_id: &str) -> SshHostStatus = "ssh.reconnectHost";
        fn ssh_host_program(host_id: &str) -> SshHostProgram = "ssh.hostProgram";
        fn check_key_file(path: &str) -> () = "ssh.checkKeyFile";
        fn probe_changed_key(host_id: &str) -> SshHostKeyProbe = "ssh.probeChangedKey";
        fn trust_new_key(host_id: &str, shown_fingerprint: &str) -> SshHostStatus = "ssh.trustNewKey";
        fn probe_remote_folder(host_id: &str, path: &str) -> SshRemoteFolderProbe = "ssh.probeRemoteFolder";
        fn list_remote_directories(host_id: &str, path: &str) -> SshDirectoryListing = "ssh.listDirectories";
    }
}

impl AccountsWindow for Desk {
    asks! {
        fn accounts() -> AgentAccountsList = "accounts.list";
        fn refresh_account_usage() -> () = "accounts.refreshUsage";
        fn start_account_login(request: &AgentAccountLoginRequest) -> AgentAccountLoginStart = "accounts.startLogin";
        fn cancel_account_login(login_id: &str) -> () = "accounts.cancelLogin";
        fn reorder_accounts(agent: &str, ordered_ids: &[String]) -> () = "accounts.reorder";
        fn switch_account(account_id: &str) -> AgentAccountSwitchResult = "accounts.switchTo";
        fn remove_account(account_id: &str) -> () = "accounts.remove";
        fn check_account_plan(account_id: &str) -> AgentAccountPlanCheckResult = "accounts.checkPlan";
    }

    /// The texts of these two belong to the crate that has the accounts of a session.
    fn account_switch_toast(&self, _: &AgentAccountSwitchResult) -> Toast {
        Toast::new(ToastVariant::Info, String::new(), String::new())
    }

    fn plan_still_refused_toast(&self, _: &AgentAccountPlanCheckResult) -> Toast {
        Toast::new(ToastVariant::Warning, String::new(), String::new())
    }
}

/// A clipboard that forgets what it is given.
struct NoClipboard;

impl Clipboard for NoClipboard {
    fn write_text(&self, _: &str) {}

    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(ready(None))
    }

    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(ready(None))
    }
}

impl LoginWindow for Desk {
    fn platform(&self) -> String {
        "win32".to_owned()
    }

    fn login_input(&self, _: &str, _: &str) {}
    fn login_resize(&self, _: &str, _: usize, _: usize) {}

    fn on_login_output(&self, _: HearLoginOutput) -> Subscription {
        Subscription::new(|| {})
    }

    fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::new(NoClipboard)
    }

    asks! {
        fn login_backlog(login_id: &str) -> String = "accounts.loginBacklog";
    }
}

impl SettingsWindow for Desk {
    fn track_feature_used(&self, feature: &'static str) {
        FeatureWindow::track_feature_used(self, feature);
    }

    asks! {
        fn available_shells() -> Vec<ShellGetAvailableResultItem> = "shell.getAvailable";
        fn available_fonts() -> Vec<String> = "font.getAvailable";
        fn apply_prompt_change(project_path: &str, change: &BoardPromptChange) -> BoardPromptChangeResult = "boardConfig.applyPromptChange";
        fn probe_global(combos: &[String]) -> IndexMap<String, KeybindingsProbeGlobalResultValue> = "keybindings.probeGlobal";
    }
}
