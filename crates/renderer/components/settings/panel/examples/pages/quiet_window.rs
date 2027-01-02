//! A window whose main process knows nothing but what a page gives it. The tests use it too.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::{pending, poll_fn, ready};
use std::rc::Rc;
use std::task::{Poll, Waker};

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_settings_panel::app::{
    NoOpenParts, OpenParts, SettingsWindow, StatsAccountsApp, StatsAccountsParts,
};
use kangentic_ui_settings_panel::settings::accounts::login_terminal::{
    HearLoginOutput, LoginWindow,
};
use kangentic_ui_stores::accounts::{Accounts, AccountsWindow};
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::features::FeatureWindow;
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::projects::{ProjectWindow, Projects, ProjectsState};
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::usage_dashboard::{UsageDashboard, UsageDashboardWindow};
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, ToastVariant, Window};
use kangentic_ui_stores::{Store, Subscription};
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_text::terminal::terminal_clipboard::Clipboard;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// A sign-in without a program behind it.
#[derive(Clone, Default)]
pub struct LoginTalk {
    /// What it printed so far. `None` when nobody can read it.
    pub backlog: Option<String>,
    pub clipboard: Option<String>,
    /// Hears what is typed.
    pub typed: Option<fn(&str)>,
    /// The terminal, while it listens for what is printed.
    pub terminal: Rc<RefCell<Option<HearLoginOutput>>>,
}

/// An answer of a walk, so many milliseconds after it was asked for.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Given {
    #[serde(default)]
    after: i32,
    #[serde(flatten)]
    says: Says,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Says {
    Ok { ok: Value },
    Error { error: String },
}

/// What a walk makes the main process say, by the names of `ElectronAPI`, and what that was asked.
#[derive(Default)]
pub struct Talk {
    pub says: RefCell<HashMap<String, Given>>,
    pub asked: RefCell<Vec<(&'static str, Value)>>,
    /// Takes the keyboard from the field of the settings that has it. Without it nothing has the keyboard.
    pub leave_field: RefCell<Option<Rc<dyn Fn()>>>,
}

/// What the main process of a page answers.
#[derive(Clone, Default)]
pub struct Answers {
    pub stats: Option<UsageDashboardStats>,
    pub config: AppConfig,
    pub agents: Vec<AgentDetectionInfo>,
    pub login: LoginTalk,
    /// With it, what a walk can answer comes from here.
    pub talk: Option<Rc<Talk>>,
    /// The clock, which stands without it.
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

pub struct QuietWindow {
    screens: Screens,
    projects: Store<ProjectsState>,
    answers: Answers,
    ids: Cell<u32>,
}

fn failed<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: "nothing answers here".to_owned(),
        ..CaughtError::default()
    };
    Box::pin(ready(Err(error)))
}

fn answered<T: 'static>(answer: T) -> Answer<T> {
    Box::pin(ready(Ok(answer)))
}

/// Answers so many milliseconds later, when the page has drawn without it, as a real main process does. Where there
/// is no page it answers at once.
fn answered_later<T: 'static>(milliseconds: i32, answer: Result<T, CaughtError>) -> Answer<T> {
    let waiting = Rc::new(RefCell::new(None::<Waker>));
    let is_due = Rc::new(Cell::new(false));
    let timeout = Timeout::new(milliseconds, {
        let (waiting, is_due) = (waiting.clone(), is_due.clone());
        move || {
            is_due.set(true);
            if let Some(waker) = waiting.take() {
                waker.wake();
            }
        }
    });
    Box::pin(async move {
        poll_fn(|context| {
            if is_due.get() || timeout.is_none() {
                return Poll::Ready(());
            }
            waiting.replace(Some(context.waker().clone()));
            Poll::Pending
        })
        .await;
        answer
    })
}

/// Functions that do nothing, and ones that fail.
macro_rules! quiet {
    ($(fn $name:ident($($argument:ty),*) $(-> Answer<$answer:ty>)?;)*) => {
        $(quiet!(@ $name($($argument),*) $($answer)?);)*
    };
    (@ $name:ident($($argument:ty),*)) => {
        fn $name(&self, $(_: $argument),*) {}
    };
    (@ $name:ident($($argument:ty),*) $answer:ty) => {
        fn $name(&self, $(_: $argument),*) -> Answer<$answer> { failed() }
    };
}

impl QuietWindow {
    fn note(&self, name: &'static str, told: Value) {
        if let Some(talk) = &self.answers.talk {
            talk.asked.borrow_mut().push((name, told));
        }
    }

    /// Asks what a walk says, where a walk plays. What it has no answer for waits for good.
    fn ask<T: DeserializeOwned + 'static>(
        &self,
        name: &'static str,
        asked: Value,
    ) -> Option<Answer<T>> {
        let talk = self.answers.talk.as_ref()?;
        talk.asked.borrow_mut().push((name, asked));
        let Some(given) = talk.says.borrow().get(name).cloned() else {
            return Some(Box::pin(pending()));
        };
        let answer = match given.says {
            Says::Ok { ok } => serde_json::from_value(ok).map_err(|error| error.to_string()),
            Says::Error { error } => Err(error),
        };
        let answer = answer.map_err(|message| CaughtError {
            name: Some("Error".to_owned()),
            message,
            ..CaughtError::default()
        });
        Some(answered_later(given.after, answer))
    }
}

impl Window for QuietWindow {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        self.answers.now.as_ref().map_or(0, |now| now())
    }

    fn current_project(&self) -> Option<OpenProject> {
        let project = self.projects.get().current_project.clone()?;
        Some(OpenProject {
            id: project.id.clone(),
            path: project.path.clone(),
        })
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        error.message.clone()
    }

    fn failure_text(&self, error: &CaughtError, _: Option<&str>) -> FailureText {
        FailureText {
            message: error.message.clone(),
            reported: false,
        }
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        self.note("report", json!([area, operation]));
    }

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }

    quiet! {
        fn add_toast(Toast);
    }
}

impl IdWindow for QuietWindow {
    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("id-{}", self.ids.get())
    }
}

impl FeatureWindow for QuietWindow {
    fn track_feature_used(&self, feature: &'static str) {
        self.note("analytics.trackFeatureUsed", json!([feature]));
    }
}

impl ConfigWindow for QuietWindow {
    fn config(&self) -> Answer<AppConfig> {
        answered(self.answers.config.clone())
    }

    fn global_config(&self) -> Answer<AppConfig> {
        answered(self.answers.config.clone())
    }

    fn agents(&self, _: Option<bool>) -> Answer<Vec<AgentDetectionInfo>> {
        self.note("agents.list", json!([]));
        answered(self.answers.agents.clone())
    }

    fn set_project_overrides(
        &self,
        path: &str,
        overrides: &ConfigPatch,
    ) -> Answer<ConfigSetResult> {
        let asked = json!([path, overrides]);
        let answer = self.ask("config.setProjectOverridesByPath", asked);
        answer.unwrap_or_else(failed)
    }

    fn leave_settings_field(&self) {
        let talk = self.answers.talk.as_ref();
        let leave = talk.and_then(|talk| talk.leave_field.borrow().clone());
        if let Some(leave) = leave {
            leave();
        }
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.ask("config.set", json!([patch]))
            .unwrap_or_else(failed)
    }

    fn save_design_guide(&self, edit: &DesignGuideEdit) -> Answer<ConfigSetResult> {
        let answer = self.ask("localArtifacts.saveDesignGuide", json!([edit]));
        answer.unwrap_or_else(failed)
    }

    quiet! {
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> Answer<Option<ConfigPatch>>;
        fn app_version() -> Answer<String>;
        fn detect_git(Option<bool>) -> Answer<GitDetectResult>;
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

impl UsageDashboardWindow for QuietWindow {
    /// The same numbers for every range and scope, or what a walk says.
    fn dashboard_stats(
        &self,
        scope: &UsageStatsScope,
        period: &OrUnknown<UsageTimePeriod>,
        drill: Option<UsageDayDrill>,
        custom_window: Option<UsageCustomWindow>,
    ) -> Answer<UsageDashboardStats> {
        let asked = json!([scope, period, drill, custom_window]);
        if let Some(answer) = self.ask("usage.getDashboardStats", asked) {
            return answer;
        }
        let stats = self.answers.stats.clone();
        stats.map_or_else(failed, |stats| answered_later(20, Ok(stats)))
    }
}

impl ProjectWindow for QuietWindow {
    quiet! {
        fn list_projects() -> Answer<Vec<Project>>;
        fn create_project(&ProjectCreateInput) -> Answer<Project>;
        fn delete_project(&str) -> Answer<ProjectDeleteResult>;
        fn open_project(&str) -> Answer<()>;
        fn open_project_row() -> Answer<Option<Project>>;
        fn open_project_by_path(&str, Option<&ProjectOpenByPathOverrides>) -> Answer<Project>;
        fn probe_project_path(&str) -> Answer<ProjectPathProbe>;
        fn ensure_git(&str) -> Answer<ProjectEnsureGitResult>;
        fn reorder_projects(&[String]) -> Answer<()>;
        fn rename_project(&str, &str) -> Answer<Project>;
        fn relocate_project(&str, &str, Option<ProjectRelocateOptions>) -> Answer<ProjectRelocateResult>;
        fn set_project_group(&str, Option<&str>) -> Answer<()>;
        fn set_project_agent(&str, &str) -> Answer<Option<Project>>;
        fn set_project_model(&str, Option<&str>) -> Answer<Option<Project>>;
        fn set_project_effort(&str, Option<&str>) -> Answer<Option<Project>>;
        fn paused_tasks() -> Answer<PausedTasksByProject>;
        fn list_boards() -> Answer<BoardsByProject>;
        fn create_board(&str, &ProjectBoardCreateInput) -> Answer<CreatedProjectBoard>;
        fn rename_board(&str, &str, &str) -> Answer<RenamedProjectBoard>;
        fn reorder_boards(&str, &[String]) -> Answer<ReorderedProjectBoards>;
        fn delete_board(&str, &str) -> Answer<ProjectBoardDeleteResult>;
        fn list_groups() -> Answer<Vec<ProjectGroup>>;
        fn create_group(&ProjectGroupCreateInput) -> Answer<ProjectGroup>;
        fn update_group(&str, &str) -> Answer<ProjectGroup>;
        fn delete_group(&str) -> Answer<()>;
        fn reorder_groups(&[String]) -> Answer<()>;
        fn set_group_collapsed(&str, bool) -> Answer<()>;
    }
}

impl AccountsWindow for QuietWindow {
    fn accounts(&self) -> Answer<AgentAccountsList> {
        failed()
    }

    fn account_switch_toast(&self, _: &AgentAccountSwitchResult) -> Toast {
        Toast::new(ToastVariant::Info, String::new(), String::new())
    }

    fn plan_still_refused_toast(&self, _: &AgentAccountPlanCheckResult) -> Toast {
        Toast::new(ToastVariant::Warning, String::new(), String::new())
    }

    fn cancel_account_login(&self, login_id: &str) -> Answer<()> {
        let answer = self.ask("accounts.cancelLogin", json!([login_id]));
        answer.unwrap_or_else(failed)
    }

    quiet! {
        fn refresh_account_usage() -> Answer<()>;
        fn start_account_login(&AgentAccountLoginRequest) -> Answer<AgentAccountLoginStart>;
        fn reorder_accounts(&str, &[String]) -> Answer<()>;
        fn switch_account(&str) -> Answer<AgentAccountSwitchResult>;
        fn remove_account(&str) -> Answer<()>;
        fn check_account_plan(&str) -> Answer<AgentAccountPlanCheckResult>;
    }
}

/// A clipboard that forgets what it is given.
struct FixedClipboard(Option<String>);

impl Clipboard for FixedClipboard {
    fn write_text(&self, _: &str) {}

    fn read_text(&self) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(ready(self.0.clone()))
    }

    fn read_image(&self) -> LocalBoxFuture<'static, Option<String>> {
        Box::pin(ready(None))
    }
}

impl LoginWindow for QuietWindow {
    fn platform(&self) -> String {
        "win32".to_owned()
    }

    fn login_backlog(&self, login_id: &str) -> Answer<String> {
        let answer = self.ask("accounts.loginBacklog", json!([login_id]));
        // As the core does, which says in the output what the backlog has.
        if let Some(hear) = &*self.answers.login.terminal.borrow() {
            hear(login_id, "");
        }
        let backlog = || {
            self.answers
                .login
                .backlog
                .clone()
                .map_or_else(failed, answered)
        };
        answer.unwrap_or_else(backlog)
    }

    fn login_input(&self, _: &str, data: &str) {
        if let Some(typed) = self.answers.login.typed {
            typed(data);
        }
    }

    fn on_login_output(&self, hear: HearLoginOutput) -> Subscription {
        let terminal = self.answers.login.terminal.clone();
        terminal.replace(Some(hear));
        Subscription::new(move || {
            terminal.replace(None);
        })
    }

    fn clipboard(&self) -> Rc<dyn Clipboard> {
        Rc::new(FixedClipboard(self.answers.login.clipboard.clone()))
    }

    quiet! {
        fn login_resize(&str, usize, usize);
    }
}

impl SettingsWindow for QuietWindow {
    /// Another program has one combo, and every other one is free.
    fn probe_global(
        &self,
        combos: &[String],
    ) -> Answer<IndexMap<String, KeybindingsProbeGlobalResultValue>> {
        let probe = |combo: &String| {
            let status = if combo == "Mod+Shift+K" {
                KeybindingsProbeGlobalResultValue::Taken
            } else {
                KeybindingsProbeGlobalResultValue::Available
            };
            (combo.clone(), status)
        };
        answered(combos.iter().map(probe).collect())
    }

    fn track_feature_used(&self, feature: &'static str) {
        self.note("analytics.trackFeatureUsed", json!([feature]));
    }

    fn apply_prompt_change(
        &self,
        project_path: &str,
        change: &BoardPromptChange,
    ) -> Answer<BoardPromptChangeResult> {
        let asked = json!([project_path, change]);
        let answer = self.ask("boardConfig.applyPromptChange", asked);
        answer.unwrap_or_else(failed)
    }

    quiet! {
        fn available_shells() -> Answer<Vec<ShellGetAvailableResultItem>>;
        fn available_fonts() -> Answer<Vec<String>>;
    }
}

/// An app with empty stores over these answers.
pub fn quiet_app(answers: Answers) -> StatsAccountsApp {
    quiet_app_with(answers, Rc::new(NoOpenParts))
}

pub fn quiet_app_with(answers: Answers, open: Rc<dyn OpenParts>) -> StatsAccountsApp {
    let projects = Store::<ProjectsState>::default();
    let window = Rc::new(QuietWindow {
        screens: Screens::here(),
        projects: projects.clone(),
        answers,
        ids: Cell::default(),
    });
    let configs = Configs::new(Store::default(), window.clone());
    StatsAccountsApp::new(StatsAccountsParts {
        dashboard: UsageDashboard::new(Store::default(), window.clone(), configs.clone()),
        projects: Projects::new(projects, window.clone(), configs.clone()),
        sessions: Store::default(),
        accounts: Accounts::new(Store::default(), window.clone()),
        toasts: Toasts::new(Store::default(), window.clone(), configs.clone()),
        configs,
        window,
        open,
    })
}
