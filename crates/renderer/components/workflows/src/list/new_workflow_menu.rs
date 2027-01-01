//! The button that makes a workflow, and its list of projects.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{
    PopoverOptions, PopoverVertical, use_popover_position,
};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{INFO, PLUS};
use kangentic_ui_stores_board::screen::Screens;

use crate::app::use_workflows_app;

/// Where the button stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewWorkflowPlace {
    Toolbar,
    /// Under the drawing of a page with no workflow yet.
    Empty,
}

#[component]
pub fn NewWorkflowMenu(variant: NewWorkflowPlace) -> Element {
    let app = use_workflows_app();
    let mut open = use_signal(|| false);
    let is_open = open();
    let (trigger, menu) = (use_element_ref(), use_element_ref());
    let placement = use_popover_position(&trigger, &menu, is_open, PopoverOptions::FIXED);
    let projects = use_store(app.board.projects.store(), |state| {
        let mut projects: Vec<_> = state.projects.iter().collect();
        projects.sort_by(|left, right| right.last_opened.cmp(&left.last_opened));
        let named = projects.into_iter();
        let named = named.map(|project| (project.id.clone(), project.name.clone()));
        named.collect::<Vec<_>>()
    });
    page::use_outside_press(is_open, [&trigger, &menu], move || open.set(false));
    page::use_escape(is_open, {
        let trigger = trigger.clone();
        move |event| {
            event.stop_propagation();
            open.set(false);
            if let Some(trigger) = trigger.get() {
                page::focus(&trigger);
            }
        }
    });
    let create = use_callback(move |project_id: String| {
        open.set(false);
        let created = app.board.workflows.create_workflow(&project_id, None);
        let workflows_page = app.board.workflows_page.clone();
        // It goes on when the menu is gone, as in the original.
        Screens::here().spawn(async move {
            if let Some(created) = created.await {
                workflows_page.open_workflow(&project_id, &created.id, None, None);
            }
        });
    });
    let (class, test_id, icon_size) = match variant {
        NewWorkflowPlace::Toolbar => (
            "inline-flex h-8 shrink-0 items-center gap-1.5 rounded px-3 text-sm font-medium whitespace-nowrap bg-accent-emphasis text-accent-on hover:bg-accent",
            "workflows-new",
            14.0,
        ),
        NewWorkflowPlace::Empty => (
            "mt-[18px] inline-flex h-9 items-center gap-1.5 rounded px-4 text-sm font-medium bg-accent-emphasis text-accent-on hover:bg-accent",
            "workflows-create-first",
            15.0,
        ),
    };
    let origin = match placement.vertical {
        PopoverVertical::Above => "bottom right",
        PopoverVertical::Below => "top right",
    };
    let pick = t!("Pick a project");
    rsx! {
        button {
            onmounted: move |event| trigger.keep(&event),
            r#type: "button",
            onclick: move |_| open.toggle(),
            "aria-haspopup": "menu",
            "aria-expanded": "{is_open}",
            class,
            "data-testid": test_id,
            Icon { icon: PLUS, size: icon_size, class: "shrink-0" }
            if variant == NewWorkflowPlace::Toolbar {
                {t!("New workflow")}
            } else {
                {t!("Create your first workflow")}
            }
        }
        OverlayPopover {
            open: is_open,
            popover: menu,
            portal: true,
            transform_origin: origin,
            class: "fixed z-[2147483646] flex w-64 max-h-[min(24rem,var(--popover-available-height,24rem))] flex-col overflow-hidden rounded-md border border-edge-input bg-surface-raised py-1 shadow-xl",
            "data-testid": "workflows-new-menu",
            div { class: "flex items-center gap-1.5 px-3 pb-1.5 pt-1 text-xs font-semibold text-fg-muted",
                span { {pick.clone()} }
                Tooltip {
                    label: t!(
                        "The workflow agent starts in this project. Tasks it creates can span multiple projects."
                    ),
                    draw: move |tip: Vec<Attribute>| rsx! {
                        span {
                            tabindex: "0",
                            "aria-label": t!("About the project"),
                            class: "inline-flex text-fg-faint outline-none focus-visible:text-fg",
                            "data-testid": "workflows-new-menu-info",
                            ..tip,
                            Icon { icon: INFO, size: 12.0 }
                        }
                    },
                }
            }
            div {
                role: "menu",
                "aria-label": pick,
                class: "min-h-0 flex-1 overflow-y-auto",
                for (id , name) in projects {
                    button {
                        key: "{id}",
                        r#type: "button",
                        role: "menuitem",
                        onclick: {
                            let id = id.clone();
                            move |_| create.call(id.clone())
                        },
                        class: "flex w-full items-center px-3 py-1.5 text-left text-sm text-fg hover:bg-surface-hover focus:bg-surface-hover focus:outline-none",
                        "data-testid": "workflows-new-menu-project",
                        "data-project-id": id,
                        span { class: "min-w-0 truncate", {name} }
                    }
                }
            }
        }
    }
}
