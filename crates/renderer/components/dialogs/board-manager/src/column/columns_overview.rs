//! Every column with its settings in one table. A click on a row opens the column.
//!
//! A cell always has the real value. One that somebody set stands in a chip, one that is as it came is faint, and one
//! the column does not have is a dash that says why.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{OrUnknown, SwimlaneRole};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::badges::isolated_badge::IsolatedIcon;
use kangentic_ui_common::badges::pill::{Pill, PillSize};
use kangentic_ui_common::layout::data_table::{
    DataTable, DataTableColumn, DataTableColumnGroup, TableFn,
};
use kangentic_ui_common::marks::swimlane_icons::ColumnIcon;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{BOT, CIRCLE_ARROW_UP, COLUMNS_3_COG, IconData, MESSAGE_SQUARE};
use kangentic_ui_settings_panel::settings::shared::ToggleSwitch;

use crate::column::column_mark::ColumnMark;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OverviewValue {
    pub label: String,
    /// Somebody set it.
    pub changed: bool,
    /// The column has this setting.
    pub applicable: bool,
    /// Why it has not.
    pub reason: Option<String>,
    /// What the tip says in place of the label.
    pub tip: Option<String>,
    /// A newer version of the value.
    pub newer: Option<String>,
    /// The chip starts with the sign of a session of its own.
    pub is_isolated: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct OverviewFlag {
    pub on: bool,
    pub applicable: bool,
    pub reason: Option<String>,
    pub aria_label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OverviewRow {
    pub id: String,
    pub name: String,
    pub color: String,
    pub icon: Option<String>,
    pub role: Option<OrUnknown<SwimlaneRole>>,
    pub dirty: bool,
    pub auto_spawn: OverviewFlag,
    pub agent: OverviewValue,
    pub model: OverviewValue,
    pub effort: OverviewValue,
    pub permission: OverviewValue,
    pub handoff: OverviewFlag,
    pub session: OverviewValue,
    pub one_at_a_time: OverviewFlag,
    pub on_enter: OverviewValue,
    pub on_turn_end: OverviewValue,
    pub on_exit: OverviewValue,
}

/// A column of the table with values in it.
fn value_column(
    key: &'static str,
    label: String,
    width: &'static str,
    value: fn(&OverviewRow) -> &OverviewValue,
) -> DataTableColumn<OverviewRow> {
    let mut column = DataTableColumn::new(key, label, move |row| {
        let value = value(row).clone();
        rsx! {
            OverviewCell { value }
        }
    });
    column.width = width;
    column
}

/// A column of the table with switches in it.
fn flag_column(
    key: &'static str,
    label: String,
    width: &'static str,
    flag: fn(&OverviewRow) -> &OverviewFlag,
) -> DataTableColumn<OverviewRow> {
    let mut column = DataTableColumn::new(key, label, move |row| {
        let flag = flag(row).clone();
        rsx! {
            OverviewToggle { flag }
        }
    });
    column.width = width;
    column
}

/// The role of a column whose own name does not say it. Beside a name that does, the narrow cell would cut that name to one
/// letter.
fn role_to_show(name: &str, role: Option<&OrUnknown<SwimlaneRole>>) -> Option<String> {
    // A role this version does not know counts as Done.
    let is_to_do = *role? == SwimlaneRole::Todo;
    // The names a new board gives its two fixed columns. They are stored, so they stay English.
    let named_for_it = if is_to_do { "to do" } else { "done" };
    if js::trim(name).to_lowercase() == named_for_it {
        return None;
    }
    Some(if is_to_do {
        t!("To Do", context: "column role")
    } else {
        t!("Done", context: "column role")
    })
}

fn name_cell(row: &OverviewRow) -> Element {
    let row = row.clone();
    let name = if row.name.is_empty() {
        t!("Untitled")
    } else {
        row.name
    };
    let role = role_to_show(&name, row.role.as_ref());
    rsx! {
        span { class: "flex items-center gap-2 min-w-0",
            ColumnMark {
                column: ColumnIcon { icon: row.icon, role: row.role },
                color: row.color,
                size: 14.0,
                dot_class: "w-2.5 h-2.5 rounded-full flex-shrink-0",
                shows_unknown: true,
            }
            span { class: "truncate text-fg", {name} }
            if let Some(role) = role {
                Pill { size: PillSize::Sm, class: "bg-surface-hover/60 text-fg-faint flex-shrink-0", {role} }
            }
            if row.dirty {
                span {
                    "aria-label": t!("unsaved changes"),
                    class: "w-1.5 h-1.5 rounded-full bg-accent flex-shrink-0",
                }
            }
        }
    }
}

fn table_columns() -> Vec<DataTableColumn<OverviewRow>> {
    let mut name = DataTableColumn::new(
        "name",
        t!("Column", context: "board overview column header"),
        name_cell,
    );
    name.width = "w-[11%]";
    let mut on_enter = DataTableColumn::new("onEnter", t!("On enter"), |row: &OverviewRow| {
        let value = row.on_enter.clone();
        let count = value.label.clone();
        rsx! {
            span { "data-enter": count, OverviewCell { value } }
        }
    });
    on_enter.width = "w-[7%]";
    let mut on_turn_end =
        DataTableColumn::new("onTurnEnd", t!("On turn end"), |row: &OverviewRow| {
            let value = row.on_turn_end.clone();
            let count = value.label.clone();
            rsx! {
                span { "data-turn-end": count, OverviewCell { value } }
            }
        });
    on_turn_end.width = "w-[8%]";
    let mut on_exit = DataTableColumn::new("onExit", t!("On exit"), |row: &OverviewRow| {
        let value = row.on_exit.clone();
        let count = value.label.clone();
        rsx! {
            span { "data-exit": count, OverviewCell { value } }
        }
    });
    on_exit.width = "w-[6%]";
    vec![
        name,
        flag_column(
            "autoSpawn",
            t!("Start", context: "board overview column header"),
            "w-[5%]",
            |row| &row.auto_spawn,
        ),
        value_column(
            "agent",
            t!("Agent", context: "board overview column header"),
            "w-[13%]",
            |row| &row.agent,
        ),
        value_column(
            "model",
            t!("Model", context: "board overview column header"),
            "w-[9%]",
            |row| &row.model,
        ),
        value_column(
            "effort",
            t!("Effort", context: "board overview column header"),
            "w-[6%]",
            |row| &row.effort,
        ),
        value_column(
            "permission",
            t!("Permissions", context: "board overview column header"),
            "w-[12%]",
            |row| &row.permission,
        ),
        flag_column(
            "handoff",
            t!("Handoff", context: "board overview column header"),
            "w-[6%]",
            |row| &row.handoff,
        ),
        value_column(
            "session",
            t!("Conversation", context: "board overview column header"),
            "w-[10%]",
            |row| &row.session,
        ),
        flag_column(
            "oneAtATime",
            t!("One at a time", context: "board overview column header"),
            "w-[7%]",
            |row| &row.one_at_a_time,
        ),
        on_enter,
        on_turn_end,
        on_exit,
    ]
}

fn table_groups() -> Vec<DataTableColumnGroup> {
    let group = |label: String, span: usize, icon: IconData| DataTableColumnGroup {
        label,
        span,
        icon: Some(rsx! {
            Icon { icon, size: 12.0, stroke_width: 1.75 }
        }),
    };
    vec![
        DataTableColumnGroup {
            label: String::new(),
            span: 1,
            icon: None,
        },
        group(t!("Agent", context: "board overview group"), 5, BOT),
        group(t!("Sessions"), 3, MESSAGE_SQUARE),
        group(t!("Automations"), 3, COLUMNS_3_COG),
    ]
}

#[component]
pub fn ColumnsOverview(rows: Vec<OverviewRow>, onselect: EventHandler<String>) -> Element {
    let row_key = use_hook(|| TableFn::new(|row: &OverviewRow| row.id.clone()));
    rsx! {
        div { class: "flex-1 min-w-0 flex flex-col",
            DataTable {
                columns: table_columns(),
                column_groups: table_groups(),
                data: rows,
                row_key,
                onrowclick: move |row: OverviewRow| onselect.call(row.id),
                row_test_id: "board-manager-overview-row",
            }
        }
    }
}

/// What a cell shows for a setting the column does not have.
#[component]
fn NotApplicable(reason: Option<String>) -> Element {
    rsx! {
        Tooltip {
            label: reason.unwrap_or_default(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { "data-state": "not-applicable", class: "text-fg-disabled", ..tip, "-" }
            },
        }
    }
}

// The counts of automations give their names as the `reason`, for a tip. The original's tip never reads the reason of
// a setting the column has, so it says the number again. So does this one.
#[component]
fn OverviewCell(value: OverviewValue) -> Element {
    if !value.applicable {
        return rsx! {
            NotApplicable { reason: value.reason }
        };
    }
    let tip_label = value.tip.clone().unwrap_or_else(|| value.label.clone());
    let value = Rc::new(value);
    if value.changed {
        let gap = if value.is_isolated { " gap-1" } else { "" };
        return rsx! {
            Tooltip {
                label: tip_label,
                draw: move |tip: Vec<Attribute>| rsx! {
                    span {
                        "data-state": "changed",
                        class: "-ml-2 inline-flex h-[22px] max-w-full min-w-0 items-center whitespace-nowrap rounded bg-surface-hover/50 px-2 font-medium text-fg{gap}",
                        ..tip,
                        if value.is_isolated {
                            IsolatedIcon { size: 14.0 }
                        }
                        span { class: "truncate", {value.label.clone()} }
                        NewerMark { newer: value.newer.clone() }
                    }
                },
            }
        };
    }
    rsx! {
        Tooltip {
            label: tip_label,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-state": "unchanged",
                    class: "inline-block max-w-full truncate align-middle text-fg-faint",
                    ..tip,
                    {value.label.clone()}
                    NewerMark { newer: value.newer.clone() }
                }
            },
        }
    }
}

/// Says that there is a newer version. It is no button: the column's own field picks the newer one.
#[component]
fn NewerMark(newer: Option<String>) -> Element {
    let Some(newer) = newer.filter(|newer| !newer.is_empty()) else {
        return VNode::empty();
    };
    let label = t!("{newer} available", newer = newer);
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-overview-newer": "true",
                    role: "img",
                    "aria-label": label.clone(),
                    class: "ml-1 inline-flex flex-shrink-0 align-middle text-fg-faint",
                    ..tip,
                    Icon { icon: CIRCLE_ARROW_UP, size: 12.0 }
                }
            },
        }
    }
}

/// The switch of the column's page, which cannot be pressed here.
#[component]
fn OverviewToggle(flag: OverviewFlag) -> Element {
    if !flag.applicable {
        return rsx! {
            NotApplicable { reason: flag.reason }
        };
    }
    rsx! {
        span { "data-state": if flag.on { "changed" } else { "unchanged" },
            ToggleSwitch {
                checked: flag.on,
                onchange: |_: bool| {},
                disabled: true,
                read_only: true,
                aria_label: flag.aria_label,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_column_named_for_its_role_shows_that_name_once() {
        let shown = |name, role: SwimlaneRole| role_to_show(name, Some(&role.into()));
        assert_eq!(shown("To Do", SwimlaneRole::Todo), None);
        assert_eq!(shown(" DONE ", SwimlaneRole::Done), None);
        assert_eq!(
            shown("Shipped", SwimlaneRole::Done).as_deref(),
            Some("Done")
        );
        assert_eq!(shown("Done", SwimlaneRole::Todo).as_deref(), Some("To Do"));
        assert_eq!(role_to_show("Done", None), None);
    }
}
