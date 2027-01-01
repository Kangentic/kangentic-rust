//! The chevron beside the Command Terminal button, which opens the prompts.

use dioxus::core::current_scope_id;
use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::CHEVRON_DOWN;

use crate::board_page::use_board_page;
use crate::toolbar::prompts_menu::PromptsPopover;

/// A prompt somebody picked, and the project it was picked in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptLaunch {
    pub project_id: String,
    pub prompt_id: String,
}

#[component]
pub fn PromptsButton(
    collapse_class: &'static str,
    onlaunch: EventHandler<PromptLaunch>,
) -> Element {
    let page = use_board_page();
    let project = use_store(page.projects.store(), |state| {
        let project = state.current_project.as_ref();
        project.map(|project| (project.id.clone(), project.path.clone()))
    });
    let (project_id, project_path) = project.unzip();
    let mut open = use_signal(|| false);
    let trigger = use_element_ref();
    let menu_id = use_hook(|| format!("prompts-{}", current_scope_id().0));
    let button_label = t!("Prompts");
    let is_open = open();
    let close = use_callback({
        let trigger = trigger.clone();
        move |refocus_trigger: bool| {
            open.set(false);
            if refocus_trigger && let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    let launch = move |prompt_id: String| {
        if let Some(project_id) = project_id.clone() {
            close.call(true);
            onlaunch.call(PromptLaunch {
                project_id,
                prompt_id,
            });
        }
    };
    let (button, controls) = (trigger.clone(), menu_id.clone());
    rsx! {
        Tooltip {
            label: button_label.clone(),
            enabled: !is_open,
            draw: move |tip: Vec<Attribute>| {
                let button = button.clone();
                rsx! {
                    button {
                        onmounted: move |event| button.keep(&event),
                        r#type: "button",
                        "aria-label": button_label.clone(),
                        "aria-haspopup": "menu",
                        "aria-expanded": "{is_open}",
                        "aria-controls": is_open.then(|| controls.clone()),
                        class: "flex items-center justify-center rounded-r-[3px] border-l border-edge/50 text-fg-muted hover:text-fg hover:bg-surface-hover/40 aria-expanded:text-fg aria-expanded:bg-surface-hover/40 transition-colors {collapse_class}",
                        "data-testid": "board-prompts-picker",
                        onclick: move |_| open.set(!is_open),
                        onkeydown: move |event: KeyboardEvent| {
                            if event.key() == Key::ArrowDown {
                                event.prevent_default();
                                open.set(true);
                            }
                        },
                        ..tip,
                        Icon { icon: CHEVRON_DOWN, size: 12.0, class: "shrink-0" }
                    }
                }
            },
        }
        PromptsPopover {
            open: is_open,
            onclose: close,
            trigger,
            menu_id,
            project_path,
            show_heading: true,
            onpick: launch,
            test_id: "board-prompts-menu",
            option_test_id_prefix: "board-prompt-option",
        }
    }
}
