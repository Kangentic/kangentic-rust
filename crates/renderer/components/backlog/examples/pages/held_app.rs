//! The stores of an app whose core answers nothing by itself. What the backlog and the sign-ins ask goes to
//! [`HeldCore`], where a walk answers it. The rest of the app does nothing.

use std::cell::RefCell;
use std::future::{pending, ready};
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_core_link::Request;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_backlog::stores::BacklogStores;
use kangentic_ui_hooks::ipc_error::{as_sentence, describe_ipc_error, ipc_failure_toast_fields_or};
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores::backlog::{Backlog, BacklogWindow};
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::pr_sign_in::{PrSignInWindow, PrSignIns};
use kangentic_ui_stores::projects::ProjectsState;
use kangentic_ui_stores::toasts::Toasts;
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores::{Board, Shared, Store, Subscription};
use kangentic_ui_stores_board::board::BoardWindow;
use kangentic_ui_stores_board::screen::{Screens, ask};
use kangentic_ui_utils_board::renderer_failure::RendererFailures;
use kangentic_window_api::messages::{backlog, git};
use serde_json::json;

use super::HeldCore;

/// The project that is open.
pub const PROJECT: &str = "p";
const PROJECT_PATH: &str = "/mock/project";

struct HeldApp {
    screens: Screens,
    core: Core,
    heard: HeldCore,
}

impl HeldApp {
    fn ask<Message: Request>(&self, message: Message) -> Answer<Message::Answer> {
        Box::pin(ask(&self.core, |rest| self.screens.spawn(rest), message))
    }
}

fn failed<T: 'static>() -> Answer<T> {
    let error = CaughtError {
        message: "nothing answers here".to_owned(),
        ..CaughtError::default()
    };
    Box::pin(ready(Err(error)))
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

impl Window for HeldApp {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
        if cfg!(target_family = "wasm") {
            js_sys::Date::now() as i64
        } else {
            0
        }
    }

    fn current_project(&self) -> Option<OpenProject> {
        Some(OpenProject {
            id: PROJECT.to_owned(),
            path: PROJECT_PATH.to_owned(),
        })
    }

    fn add_toast(&self, toast: Toast) {
        self.heard.hear(json!(["toast", toast]));
    }

    fn report_failure(&self, area: &'static str, operation: &'static str, _: &CaughtError) {
        // The board's own load is not what a walk is about: `list_tasks` tells of it, and what else it asks fails.
        if area != "board" {
            self.heard.hear(json!(["reported", area, operation]));
        }
    }

    fn describe_error(&self, error: &CaughtError) -> String {
        describe_ipc_error(error, None)
    }

    fn failure_text(&self, error: &CaughtError, reason_fallback: Option<&str>) -> FailureText {
        let fields = ipc_failure_toast_fields_or(error, reason_fallback, None);
        FailureText {
            message: fields.message,
            reported: fields.reported,
        }
    }

    fn as_sentence(&self, reason: &str) -> String {
        as_sentence(reason)
    }
}

impl IdWindow for HeldApp {
    fn new_id(&self) -> String {
        "an id".to_owned()
    }
}

impl BacklogWindow for HeldApp {
    fn list_backlog(&self) -> Answer<Vec<BacklogTask>> {
        self.ask(backlog::List {})
    }

    fn create_backlog_task(&self, input: &BacklogTaskCreateInput) -> Answer<BacklogTask> {
        let input = input.clone();
        self.ask(backlog::Create { input })
    }

    fn update_backlog_task(&self, input: &BacklogTaskUpdateInput) -> Answer<BacklogTask> {
        let input = input.clone();
        self.ask(backlog::Update { input })
    }

    fn delete_backlog_task(&self, id: &str) -> Answer<()> {
        self.ask(backlog::Delete { id: id.to_owned() })
    }

    fn reorder_backlog(&self, ids: &[String], moved_id: Option<&str>) -> Answer<()> {
        self.ask(backlog::Reorder {
            ids: ids.to_vec(),
            moved_id: moved_id.map(str::to_owned),
        })
    }

    fn delete_backlog_tasks(&self, ids: &[String]) -> Answer<()> {
        self.ask(backlog::BulkDelete { ids: ids.to_vec() })
    }

    fn promote_backlog_tasks(&self, input: &BacklogPromoteInput) -> Answer<Vec<Task>> {
        let input = input.clone();
        self.ask(backlog::Promote { input })
    }

    fn demote_task(
        &self,
        input: &BacklogDemoteInput,
        project_id: Option<&str>,
    ) -> Answer<BacklogTask> {
        self.ask(backlog::Demote {
            input: input.clone(),
            project_id: project_id.map(str::to_owned),
        })
    }

    fn rename_label(&self, old_name: &str, new_name: &str) -> Answer<Number> {
        self.ask(backlog::RenameLabel {
            old_name: old_name.to_owned(),
            new_name: new_name.to_owned(),
        })
    }

    fn delete_label(&self, name: &str) -> Answer<Number> {
        self.ask(backlog::DeleteLabel {
            name: name.to_owned(),
        })
    }
}

impl PrSignInWindow for HeldApp {
    fn missing_pr_sign_ins(&self, pr_urls: &[String]) -> Answer<IndexMap<String, Option<String>>> {
        let pr_urls = pr_urls.to_vec();
        let answer = self.ask(git::PrSignInsMissing { pr_urls });
        Box::pin(async move {
            let missing = answer.await?;
            Ok(missing
                .into_iter()
                .map(|(url, name)| (url, Some(name)))
                .collect())
        })
    }
}

/// The settings main keeps, which take a change at once.
#[derive(Clone, Default)]
pub struct KeptConfig(Rc<RefCell<AppConfig>>);

impl KeptConfig {
    pub fn get(&self) -> AppConfig {
        self.0.borrow().clone()
    }

    pub fn set(&self, config: AppConfig) {
        self.0.replace(config);
    }
}

impl ConfigWindow for HeldApp {
    fn config(&self) -> Answer<AppConfig> {
        Box::pin(ready(Ok(self.heard.config.get())))
    }

    fn global_config(&self) -> Answer<AppConfig> {
        self.config()
    }

    fn set_config(&self, patch: &ConfigPatch) -> Answer<ConfigSetResult> {
        self.heard
            .hear(json!(["asked", "config:set", { "config": patch }]));
        let mut config = json!(self.heard.config.get());
        if let Some(config) = config.as_object_mut() {
            config.extend(patch.0.clone());
        }
        match serde_json::from_value(config) {
            Ok(config) => self.heard.config.set(config),
            Err(error) => self.heard.hear(json!(["not a config", error.to_string()])),
        }
        Box::pin(ready(Ok(ConfigSetResult { persisted: true })))
    }

    quiet! {
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> Answer<Option<ConfigPatch>>;
        fn set_project_overrides(&str, &ConfigPatch) -> Answer<ConfigSetResult>;
        fn save_design_guide(&DesignGuideEdit) -> Answer<ConfigSetResult>;
        fn app_version() -> Answer<String>;
        fn detect_git(Option<bool>) -> Answer<GitDetectResult>;
        fn agents(Option<bool>) -> Answer<Vec<AgentDetectionInfo>>;
        fn leave_settings_field();
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

impl BoardWindow for HeldApp {
    fn on_bulk_delete_progress(&self, _: Box<dyn Fn(TaskBulkDeleteProgress)>) -> Subscription {
        Subscription::new(|| {})
    }

    fn open_project(&self, _: &str) -> LocalBoxFuture<'static, bool> {
        Box::pin(ready(false))
    }

    fn is_first_run_over(&self) -> bool {
        true
    }

    fn saved_open_board(&self, _: &str) -> Option<String> {
        None
    }

    fn save_open_board(&self, _: &str, _: &str) {}

    fn ensure_icons(&self, _: &[Option<String>]) -> Option<LocalBoxFuture<'static, ()>> {
        None
    }

    fn sync_sessions(&self) -> LocalBoxFuture<'static, ()> {
        Box::pin(ready(()))
    }

    fn refused_board_move(&self, _: &Task, _: &str, _: &[Shared<Swimlane>]) -> Option<String> {
        None
    }

    fn refuse_restore_if_locked(&self, _: &Task, _: Option<&Swimlane>) -> bool {
        false
    }

    fn is_workflow_lock_message(&self, _: &str, _: &Task) -> bool {
        false
    }

    fn list_tasks(&self) -> Answer<Vec<Task>> {
        self.heard.hear(json!(["told", "load-board"]));
        Box::pin(pending())
    }

    quiet! {
        fn list_archived_tasks() -> Answer<Vec<Task>>;
        fn list_archived_preview(u32) -> Answer<BoardArchivedPreview>;
        fn create_task(&TaskCreateInput, Option<&str>) -> Answer<Task>;
        fn update_task(&TaskUpdateInput, Option<&str>) -> Answer<Task>;
        fn delete_task(&str, Option<&str>) -> Answer<()>;
        fn move_task(&TaskMoveInput, Option<&str>) -> Answer<()>;
        fn set_runtime_override(&TaskSetRuntimeOverrideInput, Option<&str>) -> Answer<TaskSetRuntimeOverrideResult>;
        fn unarchive_task(&TaskUnarchiveInput, Option<&str>) -> Answer<Task>;
        fn bulk_delete_tasks(&[String], Option<&str>) -> Answer<TaskBulkDeleteResult>;
        fn bulk_unarchive_tasks(&[String], &str, Option<&str>) -> Answer<()>;
        fn list_swimlanes() -> Answer<Vec<Swimlane>>;
        fn create_swimlane(&SwimlaneCreateInput, Option<&str>) -> Answer<Swimlane>;
        fn update_swimlane(&SwimlaneUpdateInput, Option<&str>) -> Answer<Swimlane>;
        fn delete_swimlane(&str, Option<&str>) -> Answer<()>;
        fn reorder_swimlanes(&[String], Option<&str>) -> Answer<()>;
        fn list_automations(Option<&str>) -> Answer<Vec<ColumnAutomation>>;
        fn replace_automations_for_column(&str, &[AutomationWriteInput], Option<&str>) -> Answer<()>;
        fn run_automation_again(&str, &str, Option<&str>) -> Answer<AutomationRunAgainResult>;
        fn board_profiles(Option<&str>) -> Answer<Vec<BoardProfile>>;
        fn set_board_profiles(&[BoardProfile], Option<&str>) -> Answer<()>;
        fn shortcuts() -> Answer<Vec<BoardConfigGetShortcutsResultItem>>;
        fn last_config_warnings(&str) -> Answer<Vec<String>>;
        fn apply_board_config(&str) -> Answer<Vec<String>>;
        fn check_pending_changes(&GitPendingChangesInput) -> Answer<GitPendingChangesResult>;
        fn track_feature_used(&'static str);
        fn invalidate_project(&str);
        fn end_first_run();
        fn set_spawn_progress(&str, Option<&str>);
        fn set_pending_command_label(&str, &str);
        fn clear_pending_command_label(&str);
        fn show_workflow_refusal(&Task, &str);
    }
}

/// Tells `heard` of each failure that is not an expected one.
pub fn heard_failures(heard: HeldCore) -> RendererFailures {
    let failures = RendererFailures::new(String::new);
    failures.set_sink(Some(Rc::new(move |failure| {
        heard.hear(json!(["reported", failure.tags.area, failure.tags.op]));
    })));
    failures
}

/// Stores with nothing in them. Call it where the screens run.
pub fn held_stores(core: Core, heard: HeldCore) -> BacklogStores {
    let failures = Rc::new(heard_failures(heard.clone()));
    let app = Rc::new(HeldApp {
        screens: Screens::here(),
        core,
        heard: heard.clone(),
    });
    let board = Board::new(Store::default(), Store::default(), app.clone());
    let configs = Configs::new(Store::default(), app.clone());
    let toasts = Toasts::new(Store::default(), app.clone(), configs.clone());
    // What the original's `addToast` is told. The stage goes with these stores, so it listens to the end.
    std::mem::forget(toasts.store().subscribe(move |state, _| {
        let Some(toast) = state.toasts.last() else {
            return;
        };
        let (title, message, variant) = (&toast.title, &toast.message, toast.variant);
        heard.hear(json!(["toast", { "title": title, "message": message, "variant": variant }]));
    }));
    let projects = Store::<ProjectsState>::default();
    projects.set(|state| {
        let project = json!({
            "id": PROJECT, "name": "", "path": PROJECT_PATH, "github_url": null, "default_agent": "", "default_model": null,
            "default_effort": null, "group_id": null, "position": 0, "last_opened": "", "created_at": "",
        });
        state.current_project = serde_json::from_value(project).ok();
    });
    BacklogStores {
        backlog: Backlog::new(Store::default(), app.clone(), board.clone()),
        configs,
        pr_sign_ins: PrSignIns::new(Store::default(), app),
        projects,
        sessions: Store::default(),
        toasts,
        board,
        failures,
        open_task: Rc::new(|_, _| {}),
    }
}
