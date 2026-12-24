use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::overlay_popover::OverlayPopover;
use kangentic_ui_common::page;
use kangentic_ui_common::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHECK, CHEVRON_DOWN};

/// A project to pick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopePickerProject {
    pub id: String,
    pub name: String,
}

/// Picks one project, or all of them.
#[component]
pub fn StatsScopePicker(
    projects: Vec<ScopePickerProject>,
    /// The picked project. `None` is all of them.
    #[props(!optional)]
    active_project_id: Option<String>,
    onselectall: EventHandler<()>,
    /// Gets the id of the picked project.
    onselectproject: EventHandler<String>,
    /// What stands for all of them, "All Projects" unless it is given.
    #[props(into)]
    all_label: Option<String>,
    #[props(default = "stats-scope-trigger")] test_id: &'static str,
) -> Element {
    let all_label = all_label.unwrap_or_else(|| t!("All Projects"));
    let mut open = use_signal(|| false);
    let trigger = page::use_element_ref();
    let popover = page::use_element_ref();
    use_popover_position(&trigger, &popover, open(), PopoverOptions::FIXED);
    page::use_outside_press(open(), [&popover, &trigger], move || open.set(false));
    page::use_escape(open(), move |event| {
        event.stop_propagation();
        open.set(false);
    });

    let active = active_project_id.as_ref().filter(|id| !id.is_empty());
    let label = match active {
        Some(id) => projects
            .iter()
            .find(|project| project.id == *id)
            .map_or_else(|| t!("Project"), |project| project.name.clone()),
        None => all_label.clone(),
    };
    let options = projects.into_iter().map(|project| {
        let ScopePickerProject { id, name } = project;
        let is_active = active_project_id.as_ref() == Some(&id);
        rsx! {
            button {
                key: "{id}",
                r#type: "button",
                onclick: move |_| {
                    onselectproject.call(id.clone());
                    open.set(false);
                },
                class: "w-full px-3 py-1.5 text-xs text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center justify-between gap-3",
                "data-testid": "stats-scope-option-project",
                span { class: "truncate", {name} }
                if is_active {
                    Icon { icon: CHECK, size: 12.0, class: "text-accent flex-shrink-0" }
                }
            }
        }
    });
    rsx! {
        div { class: "relative",
            button {
                onmounted: {
                    let trigger = trigger.clone();
                    move |event| trigger.keep(&event)
                },
                r#type: "button",
                onclick: move |_| open.toggle(),
                class: "flex items-center gap-1.5 bg-accent/15 border border-accent/40 rounded-full pl-3 pr-2.5 py-1 text-sm font-semibold text-fg cursor-pointer hover:bg-accent/25 focus:outline-none focus:border-accent transition-colors",
                aria_label: t!("Project scope"),
                "data-testid": test_id,
                {label}
                Icon { icon: CHEVRON_DOWN, size: 14.0, class: "text-fg-muted" }
            }
            OverlayPopover {
                open: open(),
                popover,
                portal: true,
                class: "fixed z-[2147483646] bg-surface-raised border border-edge rounded-lg shadow-xl py-1 min-w-[180px]",
                button {
                    r#type: "button",
                    onclick: move |_| {
                        onselectall.call(());
                        open.set(false);
                    },
                    class: "w-full px-3 py-1.5 text-xs text-fg-secondary text-left hover:bg-surface-hover/40 flex items-center justify-between gap-3",
                    "data-testid": "stats-scope-option-all",
                    {all_label}
                    if active_project_id.is_none() {
                        Icon { icon: CHECK, size: 12.0, class: "text-accent flex-shrink-0" }
                    }
                }
                div { class: "h-px bg-edge/60 my-1", aria_hidden: "true" }
                {options}
            }
        }
    }
}
