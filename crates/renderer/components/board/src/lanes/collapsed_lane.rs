//! A column drawn as a narrow strip.

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_types::{Swimlane, SwimlaneRole};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::count_badge::{CountBadge, CountBadgeSize, CountBadgeVariant};
use kangentic_ui_common::marks::swimlane_icons::SwimlaneIcon;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::{DragItemOptions, use_drag_item};
use kangentic_ui_kit::icon::CHEVRONS_RIGHT;
use kangentic_ui_stores_board::Shared;

use crate::board_page::{lane_role, use_board_page};
use crate::lanes::lane_widths::COLLAPSED_LANE_WIDTH_PX;

#[component]
pub fn CollapsedLane(swimlane: Shared<Swimlane>, count: usize) -> Element {
    let page = use_board_page();
    let project_id = use_store(page.projects.store(), |state| {
        state.current_id().map(str::to_owned)
    });
    let mut options = DragItemOptions::target(swimlane.id.as_str());
    options.kind = Some("swimlane");
    let target = use_drag_item(options);

    let is_done = lane_role(&swimlane) == Some(SwimlaneRole::Done);
    let is_system = swimlane.role.is_some();
    let expand_label = t!(
        "{count, plural, one {Expand {columnName} column, # task} other {Expand {columnName} column, # tasks}}",
        count = count,
        columnName = swimlane.name.as_str()
    );
    let ghost = if swimlane.is_ghost {
        "opacity-50 border-2 border-dashed border-fg-disabled"
    } else {
        ""
    };
    let look = if is_system {
        "ring-1 ring-edge/50 bg-surface-raised/70"
    } else {
        "bg-surface-raised/50"
    };
    let highlight = if is_done && target.is_over() {
        "drop-highlight"
    } else {
        ""
    };
    let name_tone = if is_system {
        "text-fg"
    } else {
        "text-fg-secondary"
    };
    let drop_color =
        (!swimlane.color.is_empty()).then(|| format!("--drop-color: {};", swimlane.color));
    rsx! {
        Tooltip {
            label: swimlane.description.clone().unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| {
                let (page, project_id, swimlane_id) = (page.clone(), project_id.clone(), swimlane.id.clone());
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| {
                            if let Some(project_id) = &project_id {
                                page.configs.set_column_collapsed(project_id, &swimlane_id, false);
                            }
                        },
                        "aria-label": expand_label.clone(),
                        "data-testid": "swimlane",
                        "data-swimlane-name": swimlane.name.clone(),
                        "data-collapsed": "true",
                        "data-done-drop-zone": is_done.then_some("true"),
                        "data-swimlane-id": (!is_done).then(|| swimlane.id.clone()),
                        class: "h-full w-full flex flex-col items-start rounded-lg overflow-clip text-left cursor-pointer hover:bg-surface-hover/30 transition-[background-color] duration-150 {ghost} {look} {highlight}",
                        style: drop_color.clone(),
                        ..target.node(),
                        ..tip,
                        span {
                            class: "block h-0.5 w-full flex-shrink-0 rounded-t-lg",
                            background_color: swimlane.color.clone(),
                        }
                        span {
                            class: "flex min-h-0 flex-1 flex-col items-center gap-2 pt-2 pb-2",
                            width: "{COLLAPSED_LANE_WIDTH_PX}px",
                            Icon { icon: CHEVRONS_RIGHT, size: 14.0, class: "flex-shrink-0 text-fg-faint" }
                            SwimlaneIcon {
                                swimlane: Swimlane::clone(&swimlane),
                                size: 16.0,
                                dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0",
                            }
                            span {
                                class: "min-h-0 overflow-hidden text-ellipsis whitespace-nowrap text-sm font-medium [writing-mode:vertical-rl] {name_tone}",
                                {swimlane.name.clone()}
                            }
                            CountBadge {
                                count,
                                variant: CountBadgeVariant::Tinted,
                                size: CountBadgeSize::Pill,
                                class: "shrink-0 text-fg-muted",
                                test_id: "swimlane-task-count",
                            }
                        }
                    }
                }
            },
        }
    }
}
