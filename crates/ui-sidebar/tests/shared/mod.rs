//! An app with real stores and no main process behind them. The tests and the example pages both use it. Its window
//! is the one the tests of `ui-dialogs` have.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::shell::{OpenPath, ShowItemInFolder};
use kangentic_ui_common::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_DOWN;
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_sidebar::app::{Elsewhere, SelectField, SidebarApp, SidebarParts, use_sidebar_app_provider};
use kangentic_ui_stores_board::sessions::CommandTerminalTone;
use serde_json::{Value, json};

#[path = "../../../ui-dialogs/tests/shared/mod.rs"]
pub mod dialogs;
pub mod draws;

pub use dialogs::SpawnWork;

/// The components of other crates, drawn as the originals draw them.
pub struct FakeElsewhere;

impl Elsewhere for FakeElsewhere {
    fn command_terminal_icon(&self, tone: CommandTerminalTone, size: f64, test_id: String) -> Element {
        let (mark, class, activity) = match tone {
            CommandTerminalTone::Rest => (ActivityMarkName::TerminalIdle, "", "rest"),
            CommandTerminalTone::Thinking => (ActivityMarkName::TerminalWorking, "text-active", "thinking"),
            CommandTerminalTone::Idle => (ActivityMarkName::TerminalIdle, "text-attention", "idle"),
        };
        rsx! {
            ActivityMark {
                mark,
                size,
                class,
                "data-activity": activity,
                "data-plus": "false",
                "data-testid": test_id,
            }
        }
    }

    fn select(&self, field: SelectField) -> Element {
        let faded = if field.disabled { " opacity-60" } else { "" };
        rsx! {
            div { class: "{field.wrapper_class}{faded}",
                select {
                    disabled: field.disabled,
                    onchange: move |event| field.onchange.call(event.value()),
                    class: field.class,
                    ..field.attributes,
                    {field.options}
                }
                Icon {
                    icon: CHEVRON_DOWN,
                    size: field.chevron_size,
                    class: "absolute {field.chevron_class} top-1/2 -translate-y-1/2 text-fg-muted pointer-events-none",
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct FakeApp {
    pub dialogs: dialogs::FakeApp,
    pub core: FakeCore,
    pub app: SidebarApp,
}

impl FakeApp {
    pub fn new(spawn_work: SpawnWork) -> Self {
        let dialogs = dialogs::FakeApp::new(spawn_work);
        let core = FakeCore::default();
        let window = dialogs.window.clone();
        core.answer(move |OpenPath { dir_path }| {
            let asked = ("shell.openPath", json!([dir_path]));
            window.asked.borrow_mut().push(asked);
            Ok(String::new())
        });
        let window = dialogs.window.clone();
        core.answer(move |ShowItemInFolder { full_path }| {
            let asked = ("shell.showItemInFolder", json!([full_path]));
            window.asked.borrow_mut().push(asked);
            Ok(())
        });
        let app = SidebarApp::new(SidebarParts {
            projects: dialogs.app.projects.clone(),
            configs: dialogs.app.configs.clone(),
            hosts: dialogs.app.hosts.clone(),
            toasts: dialogs.toasts.clone(),
            sessions: dialogs.app.sessions.clone(),
            elsewhere: Rc::new(FakeElsewhere),
        });
        Self { dialogs, core, app }
    }

    /// Gives a page all it asks for.
    pub fn provide(&self) {
        self.dialogs.provide();
        use_core_provider(|| Core::new(self.core.clone()));
        use_sidebar_app_provider(|| self.app.clone());
    }

    /// The titles and bodies of the toasts, by variant.
    pub fn shown_toasts(&self) -> Vec<Value> {
        self.dialogs.shown_toasts()
    }

    /// The methods that were asked for since the last call.
    pub fn asked(&self) -> Vec<Value> {
        self.dialogs.asked()
    }
}
