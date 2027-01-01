//! The path above a workflow, back to where the person came from: `WorkflowBreadcrumb.tsx`. What is in it is
//! decided in [`crate::detail::workflow_breadcrumb`].

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::marks::activity_mark::{ActivityMark, ActivityMarkName};
use kangentic_ui_common::page::use_element_ref;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_RIGHT, FOLDER, SQUARE_ACTIVITY};

use crate::detail::use_breadcrumb_collapse::{BreadcrumbCollapse, use_breadcrumb_collapse};
use crate::detail::workflow_breadcrumb::{FirstCrumb, breadcrumb_step_attributes};

const CRUMB_BUTTON: &str = "flex h-8 shrink-0 items-center gap-2 rounded-md px-2 text-[15px] font-medium text-fg-muted transition-colors hover:bg-surface-hover hover:text-fg";

#[component]
fn Separator() -> Element {
    rsx! {
        Icon { icon: CHEVRON_RIGHT, size: 14.0, class: "shrink-0 text-fg-faint", "aria-hidden": "true" }
    }
}

#[component]
fn OriginCrumb(
    crumb: FirstCrumb,
    collapse: BreadcrumbCollapse,
    onclick: EventHandler<()>,
) -> Element {
    let (kind, word, icon) = match crumb {
        FirstCrumb::Monitor => ("monitor", t!("Agent Monitor"), SQUARE_ACTIVITY),
        FirstCrumb::Project { name, .. } => ("project", name, FOLDER),
    };
    let is_word_hidden = collapse.step >= 1 || collapse.is_origin_cut;
    rsx! {
        li { class: "flex shrink-0 items-center gap-1",
            Tooltip {
                label: if is_word_hidden { word.clone() } else { String::new() },
                draw: move |tip: Vec<Attribute>| rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onclick.call(()),
                        "aria-label": word.clone(),
                        class: "-ml-1 {CRUMB_BUTTON}",
                        "data-testid": "workflow-crumb-origin",
                        "data-crumb-kind": kind,
                        ..tip,
                        Icon { icon: icon.clone(), size: 16.0, class: "mx-px shrink-0", "aria-hidden": "true" }
                        span {
                            class: "min-w-0 max-w-[220px] truncate group-data-[collapse-origin]/crumbs:hidden",
                            "data-crumb-origin-word": "",
                            {word.clone()}
                        }
                    }
                },
            }
            Separator {}
        }
    }
}

/// `children` is the name of the workflow, the last part of the path.
#[component]
pub fn WorkflowBreadcrumb(
    first_crumb: Option<FirstCrumb>,
    on_first_crumb: EventHandler<()>,
    on_workflows: EventHandler<()>,
    children: Option<Element>,
) -> Element {
    let nav = use_element_ref();
    let collapse = use_breadcrumb_collapse(&nav);
    let workflows_word = t!("Workflows");
    let workflows_hidden = collapse.step >= 2;
    let indent = if first_crumb.is_some() { "" } else { "-ml-1 " };
    let [step, collapse_origin, collapse_workflows] = breadcrumb_step_attributes(collapse.step);
    let has_name = children.is_some();
    rsx! {
        nav {
            onmounted: move |event| nav.keep(&event),
            "aria-label": t!("Breadcrumb"),
            class: "group/crumbs min-w-0",
            "data-testid": "workflow-breadcrumb",
            "data-crumb-step": step.1,
            "data-collapse-origin": collapse_origin.1,
            "data-collapse-workflows": collapse_workflows.1,
            ol { class: "flex min-w-0 items-center gap-1",
                if let Some(crumb) = first_crumb {
                    OriginCrumb { crumb, collapse, onclick: on_first_crumb }
                }
                li { class: "flex shrink-0 items-center gap-1",
                    Tooltip {
                        label: if workflows_hidden { workflows_word.clone() } else { String::new() },
                        draw: move |tip: Vec<Attribute>| rsx! {
                            button {
                                r#type: "button",
                                onclick: move |_| on_workflows.call(()),
                                "aria-label": workflows_word.clone(),
                                class: "{indent}{CRUMB_BUTTON}",
                                "data-testid": "workflows-back",
                                ..tip,
                                ActivityMark {
                                    mark: ActivityMarkName::WorkflowIdle,
                                    size: 16.0,
                                    class: "mx-px shrink-0",
                                }
                                span { class: "group-data-[collapse-workflows]/crumbs:hidden",
                                    {workflows_word.clone()}
                                }
                            }
                        },
                    }
                    if has_name {
                        Separator {}
                    }
                }
                if let Some(name) = children {
                    li { class: "flex min-w-0 items-center", "data-crumb-name": "", {name} }
                }
            }
        }
    }
}
