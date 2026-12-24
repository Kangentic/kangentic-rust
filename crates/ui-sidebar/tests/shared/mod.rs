//! An app with real stores and no main process behind them. The tests and the example pages both use it. Its window
//! is the one the tests of `ui-dialogs` have.
#![allow(dead_code, reason = "each test and the example pages use a part of it")]

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_artifact_viewer::bridge::messages::shell::{OpenPath, ShowItemInFolder};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_helpers_text::rebind_state::RebindCapture;
use kangentic_ui_helpers_text::tooltip::tip_label;
use kangentic_ui_hooks::input::BrowserInput;
use kangentic_ui_hooks::use_keybinding::Shortcuts;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, INFO};
use kangentic_ui_kit::link::{Core, FakeCore, use_core_provider};
use kangentic_ui_sidebar::app::{
    Elsewhere, SelectField, SidebarApp, SidebarParts, ToggleSwitchField, use_sidebar_app_provider,
};
use kangentic_ui_stores_board::sessions::CommandTerminalTone;
use serde_json::{Value, json};

#[path = "../../../ui-dialogs/tests/shared/mod.rs"]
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
            kangentic_ui_sidebar::board_manager::automation_drafts::detect_template_variable_trigger(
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
            kangentic_ui_sidebar::board_manager::automation_drafts::splice_at_range(
                value, start, end, inserted,
            )
        }

        fn split_template_segments(&self, value: &str) -> Vec<kangentic_ui_common::outside::TemplateSegment> {
            kangentic_ui_sidebar::board_manager::automation_drafts::split_template_segments(value)
        }

        fn info_tip(&self, label: &str, text: &str) -> Element {
            shared::info_tip(label, text)
        }
    };
}
pub(crate) use board_manager_outside;

/// `<InfoTip>` of the settings.
pub fn info_tip(label: &str, text: &str) -> Element {
    let name = format!("About {label}");
    rsx! {
        Tooltip {
            label: text,
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    "aria-label": name.clone(),
                    class: "flex flex-shrink-0 rounded text-fg-faint hover:text-fg-tertiary focus:outline-none focus-visible:ring-1 focus-visible:ring-accent cursor-help",
                    ..tip,
                    Icon { icon: INFO, size: 13.0 }
                }
            },
        }
    }
}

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

    fn toggle_switch(&self, field: ToggleSwitchField) -> Element {
        rsx! {
            FakeToggleSwitch {
                checked: field.checked,
                onchange: field.onchange,
                disabled: field.disabled,
                read_only: field.read_only,
                aria_label: field.aria_label,
                test_id: field.test_id,
                disabled_reason: field.disabled_reason,
            }
        }
    }
}

#[component]
fn FakeToggleSwitch(
    checked: bool,
    onchange: EventHandler<bool>,
    disabled: bool,
    read_only: bool,
    aria_label: String,
    test_id: Option<String>,
    disabled_reason: Option<String>,
) -> Element {
    let track = if checked { "bg-accent" } else { "bg-edge-input" };
    let faded = if disabled {
        "opacity-60 cursor-not-allowed"
    } else {
        ""
    };
    let thumb = if checked {
        "translate-x-[18px]"
    } else {
        "translate-x-[3px]"
    };
    rsx! {
        Tooltip {
            label: tip_label(disabled, disabled_reason.as_deref(), None).to_owned(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    role: "switch",
                    "aria-checked": "{checked}",
                    "aria-label": aria_label.clone(),
                    "aria-readonly": read_only.then_some("true"),
                    "data-testid": test_id.clone(),
                    disabled,
                    onclick: move |_| {
                        if !disabled {
                            onchange.call(!checked);
                        }
                    },
                    class: "relative inline-flex h-5 w-9 items-center rounded-full transition-colors {track} {faded}",
                    ..tip,
                    span { class: "inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform {thumb}" }
                }
            },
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
