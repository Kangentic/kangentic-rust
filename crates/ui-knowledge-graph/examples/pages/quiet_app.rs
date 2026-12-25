//! An app in which only the graph is there. The tests use it too.

use std::cell::Cell;
use std::future::ready;
use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::*;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_helpers_board::terminal_grid_registry::TerminalTrace;
use kangentic_ui_helpers_text::page::{TimerId, Timers};
use kangentic_ui_helpers_text::terminal_webgl::WebglAttachments;
use kangentic_ui_knowledge_graph::app::{KnowledgeGraphApp, KnowledgeGraphParts};
use kangentic_ui_stores::Store;
use kangentic_ui_stores::config::{ConfigWindow, Configs};
use kangentic_ui_stores::ids::IdWindow;
use kangentic_ui_stores::window::{Answer, FailureText, OpenProject, Toast, Window};
use kangentic_ui_stores_board::screen::Screens;

struct Quiet {
    screens: Screens,
    ids: Cell<u32>,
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

impl Window for Quiet {
    fn spawn(&self, work: LocalBoxFuture<'static, ()>) {
        self.screens.spawn(work);
    }

    fn now(&self) -> i64 {
        0
    }

    fn current_project(&self) -> Option<OpenProject> {
        None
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

    fn as_sentence(&self, reason: &str) -> String {
        reason.to_owned()
    }

    quiet! {
        fn report_failure(&'static str, &'static str, &CaughtError);
        fn add_toast(Toast);
    }
}

impl IdWindow for Quiet {
    fn new_id(&self) -> String {
        self.ids.set(self.ids.get() + 1);
        format!("id-{}", self.ids.get())
    }
}

impl ConfigWindow for Quiet {
    quiet! {
        fn config() -> Answer<AppConfig>;
        fn global_config() -> Answer<AppConfig>;
        fn agents(Option<bool>) -> Answer<Vec<AgentDetectionInfo>>;
        fn set_project_overrides(&str, &ConfigPatch) -> Answer<ConfigSetResult>;
        fn leave_settings_field();
        fn set_config(&ConfigPatch) -> Answer<ConfigSetResult>;
        fn save_design_guide(&DesignGuideEdit) -> Answer<ConfigSetResult>;
        fn set_config_now(&ConfigPatch);
        fn project_overrides(&str) -> Answer<Option<ConfigPatch>>;
        fn app_version() -> Answer<String>;
        fn detect_git(Option<bool>) -> Answer<GitDetectResult>;
        fn remember_theme(&OrUnknown<ThemeMode>);
        fn paint_theme(&OrUnknown<ThemeMode>);
        fn turn_motion(bool);
    }
}

/// Only the leaks of the drawing contexts are looked for later, and here nothing is.
impl Timers for Quiet {
    fn now(&self) -> f64 {
        0.0
    }

    fn set_timeout(&self, _: f64, _: Box<dyn FnOnce()>) -> TimerId {
        0
    }

    fn clear_timeout(&self, _: TimerId) {}
}

pub fn quiet_app() -> KnowledgeGraphApp {
    let quiet = Rc::new(Quiet {
        screens: Screens::here(),
        ids: Cell::default(),
    });
    let trace = Rc::new(TerminalTrace::new(false, Rc::new(StoppedClock)));
    let failures = Rc::new(RendererFailures::new(String::new));
    KnowledgeGraphApp::new(KnowledgeGraphParts {
        configs: Configs::new(Store::default(), quiet.clone()),
        webgl: WebglAttachments::new(quiet, trace, failures),
    })
}

struct StoppedClock;

impl kangentic_ui_helpers_board::page::Clock for StoppedClock {
    fn now(&self) -> i64 {
        0
    }
}
