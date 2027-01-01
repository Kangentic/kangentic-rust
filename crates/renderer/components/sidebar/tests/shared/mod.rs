//! An app with real stores and no main process behind them. The tests and the example pages both use it. Its window
//! is the one the tests of `ui-dialogs` have.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::Failure;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::input::use_keybinding::Shortcuts;
use kangentic_ui_hooks::projects::sidebar_app::{
    Elsewhere, SidebarApp, SidebarParts, use_sidebar_app_provider,
};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_settings_panel::settings::settings_card::InfoTip;
use kangentic_ui_stores_board::sessions::CommandTerminalTone;
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;
use kangentic_window_api::messages::sessions::ListSummaries;
use kangentic_window_api::messages::shell::{OpenPath, ShowItemInFolder};
use serde_json::{Value, json};

mod board;
#[path = "../../../dialogs/forms/tests/shared/mod.rs"]
pub mod dialogs;
pub mod draws;

pub use dialogs::SpawnWork;

/// The methods of `Outside` that the board manager's screens need, for a type with an `app: FakeApp`.
macro_rules! board_manager_outside {
    () => {
        fn priorities(&self) -> Vec<kangentic_shared_types::AppConfigBacklogPriority> {
            self.app.app.configs.get().config.backlog.priorities.clone()
        }

        fn label_colors(&self) -> indexmap::IndexMap<String, String> {
            self.app
                .app
                .configs
                .get()
                .config
                .backlog
                .label_colors
                .clone()
        }

        fn all_existing_labels(&self) -> Vec<String> {
            // The walks have no tasks, and a label with a color counts too.
            let mut labels: Vec<String> = self.label_colors().into_keys().collect();
            labels.sort();
            labels
        }

        fn template_variable_trigger(
            &self,
            value: &str,
            start: usize,
            end: usize,
        ) -> Option<kangentic_ui_common::outside::TemplateVariableTrigger> {
            kangentic_ui_board_manager::automation::automation_drafts::detect_template_variable_trigger(
                value, start, end,
            )
        }

        fn splice_at_range(
            &self,
            value: &str,
            start: usize,
            end: usize,
            inserted: &str,
        ) -> kangentic_ui_common::outside::SplicedText {
            kangentic_ui_board_manager::automation::automation_drafts::splice_at_range(
                value, start, end, inserted,
            )
        }

        fn split_template_segments(
            &self,
            value: &str,
        ) -> Vec<kangentic_ui_common::outside::TemplateSegment> {
            kangentic_ui_board_manager::automation::automation_drafts::split_template_segments(value)
        }

        fn info_tip(&self, label: &str, text: &str) -> Element {
            shared::info_tip(label, text)
        }
    };
}
pub(crate) use board_manager_outside;

/// `<InfoTip>` of the settings.
pub fn info_tip(label: &str, text: &str) -> Element {
    rsx! {
        InfoTip { label, text }
    }
}

/// The components of other crates, drawn as the originals draw them.
pub struct FakeElsewhere;

impl Elsewhere for FakeElsewhere {
    fn command_terminal_icon(
        &self,
        tone: CommandTerminalTone,
        size: f64,
        test_id: String,
    ) -> Element {
        let (mark, class, activity) = match tone {
            CommandTerminalTone::Rest => (ActivityMarkName::TerminalIdle, "", "rest"),
            CommandTerminalTone::Thinking => {
                (ActivityMarkName::TerminalWorking, "text-active", "thinking")
            }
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
        let window = dialogs.window.clone();
        core.answer(move |ListSummaries {}| {
            window
                .asked
                .borrow_mut()
                .push(("sessions.listSummaries", json!([])));
            match window.answers.borrow().get("sessions.listSummaries") {
                Some(Ok(summaries)) => Ok(serde_json::from_value(summaries.clone()).unwrap()),
                Some(Err(message)) => Err(Failure::new("Error", message.clone())),
                None => Err(Failure::new("NoAnswer", "Nothing answers here")),
            }
        });
        let app = SidebarApp::new(SidebarParts {
            board: dialogs.app.board.clone(),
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
        use_context_provider(|| Shortcuts {
            config: self.app.configs.store().clone(),
            rebind: Rc::new(RebindCapture::default()),
            page: Rc::new(BrowserInput),
            is_mac: false,
        });
        board::provide(self);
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
