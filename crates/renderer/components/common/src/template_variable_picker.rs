use dioxus::prelude::*;
use kangentic_i18n::{Message, t};
use kangentic_shared_domain::templates::{
    TaskTemplateContext, TaskTemplateVarInfo, template_vars_for,
};
use kangentic_shared_types::StringEnum;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::BRACES;
use kangentic_ui_utils_text::template_vars::TemplateVariableOption;

use crate::Tooltip;
use crate::list_keys::unique_keys;
use crate::overlay_popover::OverlayPopover;
use crate::page::{self, use_element_ref};
use crate::popover_position::{PopoverOptions, use_popover_position};

/// A variable as the picker lists it: one of a task's, or one of a shortcut's.
#[derive(Debug, Clone, PartialEq)]
pub struct TemplateVariable {
    pub name: String,
    /// How it is written in the text.
    pub chip: String,
    pub description: Message,
    pub availability: Option<Message>,
}

impl From<TaskTemplateVarInfo> for TemplateVariable {
    fn from(info: TaskTemplateVarInfo) -> Self {
        Self {
            name: info.name.as_str().to_owned(),
            chip: info.name.chip(),
            description: info.description,
            availability: info.availability,
        }
    }
}

impl From<TemplateVariableOption> for TemplateVariable {
    fn from(option: TemplateVariableOption) -> Self {
        Self {
            name: option.name.to_owned(),
            chip: option.chip.to_owned(),
            description: option.description,
            availability: option.availability,
        }
    }
}

/// The button at the right end of a text field that inserts a variable.
#[component]
pub fn TemplateVariablePicker(
    oninsert: EventHandler<String>,
    /// Lists the variables of this kind of template, unless there are `variables`.
    context: Option<TaskTemplateContext>,
    variables: Option<Vec<TemplateVariable>>,
    #[props(default = "template-variable".to_owned())] test_id: String,
    /// The names of those to leave out.
    #[props(default)]
    exclude: Vec<String>,
    #[props(default)] disabled: bool,
) -> Element {
    let mut open = use_signal(|| false);
    let button = use_element_ref();
    let menu = use_element_ref();
    let mut variables = variables.unwrap_or_else(|| {
        let of_context =
            context.map(|context| template_vars_for(context).map(Into::into).collect());
        of_context.unwrap_or_default()
    });
    variables.retain(|variable| !exclude.contains(&variable.name));
    use_popover_position(&button, &menu, open(), PopoverOptions::FIXED);
    page::use_outside_press(open(), [&button, &menu], move || open.set(false));
    page::use_escape(open(), {
        let button = button.clone();
        move |event| {
            event.stop_propagation();
            open.set(false);
            if let Some(button) = button.get() {
                page::focus(&button);
            }
        }
    });
    let is_open = open();
    let trigger_test_id = format!("{test_id}-trigger");
    let keys = unique_keys(variables.iter().map(|variable| variable.name.as_str()));
    rsx! {
        Tooltip {
            label: t!("Template variable"),
            draw: move |tip: Vec<Attribute>| {
                let button = button.clone();
                rsx! {
                    button {
                        onmounted: move |event| button.keep(&event),
                        r#type: "button",
                        disabled,
                        onclick: move |_| open.toggle(),
                        "aria-expanded": "{is_open}",
                        "aria-label": t!("Template variable"),
                        "data-testid": trigger_test_id.clone(),
                        class: "flex w-[34px] flex-shrink-0 cursor-pointer items-center justify-center self-stretch rounded-r border border-l-0 border-edge-input bg-surface-control text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg focus:outline-none focus-visible:border-accent disabled:cursor-not-allowed disabled:opacity-50",
                        ..tip,
                        Icon { icon: BRACES, size: 15.0 }
                    }
                }
            },
        }
        OverlayPopover {
            open: is_open,
            popover: menu,
            portal: true,
            class: "fixed z-[2147483646] w-80 overflow-hidden rounded-lg border border-edge bg-surface shadow-xl",
            "data-testid": "{test_id}-menu",
            div { class: "max-h-72 overflow-y-auto py-1",
                {
                    variables.into_iter().zip(keys).map(|(variable, key)| {
                        let chip = variable.chip.clone();
                        rsx! {
                            button {
                                key: "{key}",
                                r#type: "button",
                                onclick: move |_| {
                                    oninsert.call(chip.clone());
                                    open.set(false);
                                },
                                class: "flex w-full cursor-pointer flex-col gap-0.5 px-3 py-1.5 text-left transition-colors hover:bg-surface-hover focus:outline-none focus-visible:bg-surface-hover",
                                span { class: "font-mono text-xs text-fg", {variable.chip} }
                                Tooltip {
                                    label: variable.description.show(),
                                    draw: move |tip: Vec<Attribute>| rsx! {
                                        span { class: "line-clamp-1 text-[11px] text-fg-faint", ..tip,
                                            {variable.description.show()}
                                        }
                                    },
                                }
                                if let Some(availability) = variable.availability {
                                    span { class: "text-[11px] text-fg-muted", {availability.show()} }
                                }
                            }
                        }
                    })
                }
            }
        }
    }
}
