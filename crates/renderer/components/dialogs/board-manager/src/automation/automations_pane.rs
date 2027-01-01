//! The automations of a column, in a group for each trigger. A row is dragged within its own group.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::{language, t};
use kangentic_shared_content::automations::describe::{
    describe_automation_sentence, describe_first_message_condition_mark,
};
use kangentic_shared_content::automations::first_message::{
    FirstMessageGuard, is_first_message_reworded,
};
use kangentic_shared_content::automations::manifest::{
    AutomationStatus, automation_manifest, automation_trigger_label, can_trigger_run,
};
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutomationConfig, AutomationTaskFilter, AutomationTrigger, AutomationType, Swimlane,
};
use kangentic_ui_common::Tooltip;
use kangentic_ui_common::fields::field::CONTROL_HOVER_LIFT_CLASS;
use kangentic_ui_common::fields::setting_text::SETTING_LABEL_CLASS;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{ElementRef, use_element_ref};
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::drag::collision::closest_center;
use kangentic_ui_kit::drag::{
    CollisionInput, Direction, DragArea, DragEvent, DragId, DragItemOptions, ModifierInput, Point,
    Rect, SortableList, use_drag_item,
};
use kangentic_ui_kit::icon::{COLUMNS_3_COG, IconData, PENCIL, PLUS, ROTATE_CCW, TRASH_2};
use kangentic_ui_settings_panel::settings::shared::ToggleSwitch;
use serde_json::Value;

use crate::automation::automation_drafts::{
    AutomationDraft, TRIGGERS, can_run_row, column_facts, drop_index_for, rows_for,
    with_config_value,
};
use crate::automation::automation_icons::{AutomationIcon, AutomationMarks, draft_marks};
use crate::form_layout::{DisabledSectionNotice, GroupHeading, SectionCard};

const ROW_PRESS_DISTANCE_PX: f64 = 4.0;
const POSITION_CLASS: &str = "flex h-5 w-5 shrink-0 items-center justify-center rounded-full bg-fg/10 text-[11px] font-medium tabular-nums text-fg-tertiary";
const DIVIDER_CLASS: &str = "-my-[7px] w-px shrink-0 self-stretch bg-fg/[0.06]";
const TILE_CLASS: &str =
    "flex h-8 w-8 shrink-0 items-center justify-center rounded-md bg-fg/[0.06] text-fg-muted";

/// The built-in "Send first message" row. The column has its values.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstMessageRowState {
    pub enabled: bool,
    /// `None` for the default one.
    pub message: Option<String>,
    pub filter: Option<AutomationTaskFilter>,
    /// The Condition's Evaluation.
    pub condition: Option<String>,
    pub dirty: bool,
    pub onedit: EventHandler<()>,
    pub ontoggle: EventHandler<bool>,
    pub onreset: EventHandler<()>,
}

/// Where a row goes: its id, its group, and its place in that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationMove {
    pub id: String,
    pub trigger: AutomationTrigger,
    pub index: usize,
}

/// What every group and row of the pane needs.
#[derive(Clone, PartialEq)]
struct Pane {
    column: Swimlane,
    reports_turn_end: Option<bool>,
    reports_user_messages: Option<bool>,
    read_only: bool,
    dirty_ids: Vec<String>,
    onadd: EventHandler<(AutomationTrigger, ElementRef)>,
    onedit: EventHandler<AutomationDraft>,
    ondelete: EventHandler<AutomationDraft>,
    ontoggle: EventHandler<(AutomationDraft, bool)>,
}

/// How far up or down a row can go so it stays between these edges.
fn clamped(by: f64, row: &Rect, top: f64, bottom: f64) -> f64 {
    if row.top + by <= top {
        top - row.top
    } else if row.bottom() + by >= bottom {
        bottom - row.bottom()
    } else {
        by
    }
}

/// The edges a row stays between: those of its group, and of what it scrolls with. `None` when it has neither, or
/// when they do not meet.
fn edges(group: Option<(f64, f64)>, scroller: Option<(f64, f64)>) -> Option<(f64, f64)> {
    let (Some(group), Some(scroller)) = (group, scroller) else {
        return group.or(scroller);
    };
    let (top, bottom) = (group.0.max(scroller.0), group.1.min(scroller.1));
    (bottom > top).then_some((top, bottom))
}

#[component]
pub fn AutomationsPane(
    column: Swimlane,
    /// What the column's agent reports. `None` while that is not known.
    reports_turn_end: Option<bool>,
    reports_user_messages: Option<bool>,
    drafts: Vec<AutomationDraft>,
    /// Another profile than Default is shown. The automations are the column's, whatever the profile.
    read_only: bool,
    /// The rows with changes that are not saved.
    dirty_ids: Vec<String>,
    /// Told with the button that was pressed.
    onadd: EventHandler<(AutomationTrigger, ElementRef)>,
    onedit: EventHandler<AutomationDraft>,
    ondelete: EventHandler<AutomationDraft>,
    ontoggle: EventHandler<(AutomationDraft, bool)>,
    onreorder: EventHandler<AutomationMove>,
    /// For a column that starts agents.
    first_message: Option<FirstMessageRowState>,
) -> Element {
    let lists: Rc<[ElementRef]> =
        use_hook(|| TRIGGERS.iter().map(|_| ElementRef::default()).collect());
    let drafts = Rc::new(drafts);
    let trigger_of = {
        let drafts = Rc::clone(&drafts);
        move |id: &str| {
            let row = drafts.iter().find(|draft| draft.id == id);
            row.map(|row| row.trigger)
        }
    };
    let hold = use_callback({
        let (lists, trigger_of) = (Rc::clone(&lists), trigger_of.clone());
        move |input: ModifierInput| {
            let index = trigger_of(&input.active)
                .and_then(|trigger| TRIGGERS.iter().position(|other| *other == trigger));
            let list = index
                .and_then(|index| lists.get(index))
                .and_then(ElementRef::get);
            let group = list.map(|list| {
                let rect = list.get_bounding_client_rect();
                (rect.top(), rect.bottom())
            });
            let scroller = input
                .scrollers
                .first()
                .map(|rect| (rect.top, rect.bottom()));
            // Sideways means nothing in a list that goes down.
            let down = edges(group, scroller).map_or(input.by.y, |(top, bottom)| {
                clamped(input.by.y, &input.dragged, top, bottom)
            });
            Point::new(0.0, down)
        }
    });
    let collision = use_callback({
        let trigger_of = trigger_of.clone();
        move |input: CollisionInput| match trigger_of(&input.active) {
            Some(trigger) => closest_center(&input.only(|id| trigger_of(id) == Some(trigger))),
            None => closest_center(&input),
        }
    });
    let drop = use_callback({
        let drafts = Rc::clone(&drafts);
        move |event: DragEvent| {
            let Some(over) = event.over.filter(|over| over.id != event.active.id) else {
                return;
            };
            let trigger = trigger_of(&event.active.id);
            if let Some(trigger) = trigger.filter(|_| trigger == trigger_of(&over.id)) {
                onreorder.call(AutomationMove {
                    id: event.active.id.to_string(),
                    trigger,
                    index: drop_index_for(&drafts, trigger, Some(&over.id)),
                });
            }
        }
    });
    let pane = Pane {
        column,
        reports_turn_end,
        reports_user_messages,
        read_only,
        dirty_ids,
        onadd,
        onedit,
        ondelete,
        ontoggle,
    };
    rsx! {
        SectionCard {
            id: "automations",
            label: t!("Automations"),
            icon: COLUMNS_3_COG,
            info: t!(
                "What happens when a task enters this column, each time its agent finishes a turn here, and when it leaves, in this order."
            ),
            class: "flex flex-col min-h-0",
            if read_only {
                DisabledSectionNotice { reason: t!("Automations are shared by every profile. Switch to Default to edit them.") }
            }
            DragArea {
                collision,
                press_distance: ROW_PRESS_DISTANCE_PX,
                modifier: hold,
                on_end: drop,
                div {
                    "data-testid": "column-automations-scroller",
                    class: "min-h-0 overflow-y-auto",
                    for (trigger , list) in TRIGGERS.iter().copied().zip(lists.iter().cloned()) {
                        AutomationGroup {
                            key: "{trigger.as_str()}",
                            pane: pane.clone(),
                            trigger,
                            list,
                            rows: rows_for(&drafts, trigger).cloned().collect::<Vec<_>>(),
                            // Always first in its group, and never dragged.
                            built_in: first_message.clone().filter(|_| trigger == AutomationTrigger::Enter),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AutomationGroup(
    pane: Pane,
    trigger: AutomationTrigger,
    list: ElementRef,
    rows: Vec<AutomationDraft>,
    built_in: Option<FirstMessageRowState>,
) -> Element {
    // Rows of a group the column cannot run stay listed, with the reason under them.
    let facts = column_facts(&pane.column, pane.reports_turn_end, None);
    let blocked = can_trigger_run(&facts, trigger).err().map(|reason| {
        rsx! {
            p {
                "data-testid": "column-automation-group-blocked",
                class: "text-xs text-fg-faint py-1",
                {reason.show()}
            }
        }
    });
    let offset = usize::from(built_in.is_some());
    let is_reorderable = rows.len() > 1;
    let has_list = blocked.is_none() || !rows.is_empty();
    let (read_only, onadd) = (pane.read_only, pane.onadd);
    rsx! {
        section {
            "data-testid": "column-automation-group",
            "data-trigger": trigger.as_str(),
            GroupHeading { label: automation_trigger_label(trigger).show() }
            if has_list {
                SortableList {
                    items: rows.iter().map(|row| DragId::from(row.id.as_str())).collect::<Vec<_>>(),
                    direction: Direction::Vertical,
                    if let Some(state) = built_in {
                        FirstMessageRow { state, read_only }
                    }
                    ul {
                        onmounted: move |event| list.keep(&event),
                        class: "flex flex-col gap-1",
                        for (index , draft) in rows.into_iter().enumerate() {
                            AutomationRow {
                                key: "{draft.id}",
                                pane: pane.clone(),
                                draft,
                                index,
                                offset,
                                is_reorderable,
                            }
                        }
                    }
                    if blocked.is_none() && !read_only {
                        AddAutomationButton { trigger, onadd }
                    }
                    {blocked}
                }
            } else {
                {blocked}
            }
        }
    }
}

#[component]
fn AddAutomationButton(
    trigger: AutomationTrigger,
    onadd: EventHandler<(AutomationTrigger, ElementRef)>,
) -> Element {
    let button = use_element_ref();
    let pressed = button.clone();
    rsx! {
        button {
            onmounted: move |event| button.keep(&event),
            r#type: "button",
            "data-testid": "column-automation-add",
            "data-trigger": trigger.as_str(),
            onclick: move |_| onadd.call((trigger, pressed.clone())),
            class: "mt-1 flex w-full cursor-pointer items-center justify-center gap-1.5 rounded border border-dashed border-edge/70 py-1.5 text-xs text-fg-muted transition-colors hover:border-edge hover:text-fg-tertiary",
            Icon { icon: PLUS, size: 13.0 }
            {t!("Add automation")}
        }
    }
}

#[component]
fn AutomationRow(
    pane: Pane,
    draft: AutomationDraft,
    /// Its place in the group. The first is 0.
    index: usize,
    /// How many rows stand before the group's own.
    offset: usize,
    is_reorderable: bool,
) -> Element {
    let levels = use_outside().priorities();
    let item = use_drag_item(DragItemOptions::sortable(draft.id.as_str()));
    // A lone row has nothing to be sorted against. The others have controls in them, so they are no buttons.
    let mut dragged = if is_reorderable {
        item.whole()
    } else {
        item.node()
    };
    dragged.retain(|attribute| attribute.name != "role");
    let read_only = pane.read_only;
    let facts = column_facts(
        &pane.column,
        pane.reports_turn_end,
        pane.reports_user_messages,
    );
    let refusal = can_run_row(&draft, &facts)
        .err()
        .map(|reason| reason.show());
    let can_run = refusal.is_none();
    let entry = automation_manifest(draft.r#type);
    let sentence = describe_automation_sentence(draft.r#type, &draft.config, language());
    let is_dirty = pane.dirty_ids.contains(&draft.id);
    let edit = use_callback({
        let (draft, onedit) = (draft.clone(), pane.onedit);
        move |()| onedit.call(draft.clone())
    });
    let delete = use_callback({
        let (draft, ondelete) = (draft.clone(), pane.ondelete);
        move |()| ondelete.call(draft.clone())
    });
    let toggle = use_callback({
        let (draft, ontoggle) = (draft.clone(), pane.ontoggle);
        move |is_on| ontoggle.call((draft.clone(), is_on))
    });
    let switch = rsx! {
        ToggleSwitch {
            // One that cannot run shows as off, and keeps what it was for when it can.
            checked: draft.enabled && can_run,
            onchange: toggle,
            disabled: read_only || !can_run,
            aria_label: t!("{name} enabled", name = &draft.name),
            test_id: "column-automation-enabled",
            disabled_reason: refusal,
        }
    };
    rsx! {
        li {
            "data-testid": "column-automation-row",
            "data-name": draft.name.clone(),
            "data-index": "{index}",
            "data-trigger": draft.trigger.as_str(),
            "data-enabled": "{draft.enabled}",
            "data-can-run": "{can_run}",
            onclick: move |_| {
                if !read_only {
                    edit.call(());
                }
            },
            "data-no-dismiss": is_reorderable.then_some("true"),
            class: "group flex select-none items-center gap-3 rounded border border-edge-input bg-surface-control px-3 py-[7px]",
            class: if !read_only { "{CONTROL_HOVER_LIFT_CLASS}" },
            class: if !read_only && is_reorderable { "cursor-grab active:cursor-grabbing" },
            class: if !read_only && !is_reorderable { "cursor-pointer" },
            class: if item.is_dragging() { "z-10 shadow-lg" },
            ..dragged,
            span {
                "data-testid": "column-automation-row-position",
                class: POSITION_CLASS,
                "{index + 1 + offset}"
            }
            span { "aria-hidden": "true", class: DIVIDER_CLASS }
            span { class: TILE_CLASS,
                AutomationIcon { name: entry.icon, size: 16.0 }
            }
            span {
                "data-testid": "column-automation-row-label",
                class: "min-w-0 flex-1",
                span {
                    "data-testid": "column-automation-row-title",
                    class: "flex items-center gap-1.5",
                    span { class: "truncate {SETTING_LABEL_CLASS}", {draft.name.clone()} }
                    AutomationMarks { marks: draft_marks(&draft, &levels) }
                    if is_dirty {
                        UnsavedDot {}
                    }
                }
                Sentence {
                    test_id: "column-automation-row-sentence",
                    text: sentence.text,
                    tip: sentence.tooltip,
                    is_code: sentence.code,
                }
                if entry.status == AutomationStatus::Legacy {
                    span {
                        "data-testid": "column-automation-lint",
                        class: "block truncate text-xs text-warning",
                        {t!("This is handled by the column's settings now. Remove it to use them.")}
                    }
                }
            }
            if !read_only {
                RowButton {
                    test_id: "column-automation-edit",
                    label: t!("Edit {name}", name = &draft.name),
                    icon: PENCIL,
                    onclick: edit,
                }
                RowButton {
                    test_id: "column-automation-delete",
                    label: t!("Delete {name}", name = &draft.name),
                    icon: TRASH_2,
                    onclick: delete,
                }
            }
            span {
                onclick: move |event| event.stop_propagation(),
                class: "flex",
                {switch}
            }
        }
    }
}

/// What a task's first agent in the column opens on. It looks like the other rows, and has a reset where they have
/// a trash.
#[component]
fn FirstMessageRow(state: FirstMessageRowState, read_only: bool) -> Element {
    let levels = use_outside().priorities();
    let name = t!("Send first message");
    let is_reworded =
        is_first_message_reworded(state.message.as_deref(), DEFAULT_SPAWN_PROMPT_TEMPLATE);
    let (text, tip) = if is_reworded {
        let message = Value::String(state.message.clone().unwrap_or_default());
        let config = with_config_value(&AutomationConfig::default(), "message", message);
        let sentence =
            describe_automation_sentence(AutomationType::SendMessage, &config, language());
        (sentence.text, sentence.tooltip)
    } else {
        let text = t!("Sends the task's title, description and attachments");
        (text, String::new())
    };
    let guard = FirstMessageGuard {
        filter: state.filter.clone(),
        condition: state.condition.clone(),
    };
    let mark = describe_first_message_condition_mark(&guard, language(), &levels);
    let onedit = state.onedit;
    let switch = rsx! {
        ToggleSwitch {
            checked: state.enabled,
            onchange: state.ontoggle,
            disabled: read_only,
            aria_label: t!("{name} enabled", name = &name),
            test_id: "column-first-message-enabled",
        }
    };
    rsx! {
        div {
            "data-testid": "column-first-message-row",
            "data-enabled": "{state.enabled}",
            "data-reworded": "{is_reworded}",
            onclick: move |_| {
                if !read_only {
                    onedit.call(());
                }
            },
            class: "mb-1 flex select-none items-center gap-3 rounded border border-edge-input bg-surface-control px-3 py-[7px]",
            class: if !read_only { "{CONTROL_HOVER_LIFT_CLASS}" },
            class: if !read_only { "cursor-pointer" },
            span { class: POSITION_CLASS, "1" }
            span { "aria-hidden": "true", class: DIVIDER_CLASS }
            span { class: TILE_CLASS,
                AutomationIcon {
                    name: automation_manifest(AutomationType::SendMessage).icon,
                    size: 16.0,
                }
            }
            span { class: "min-w-0 flex-1",
                span { class: "flex items-center gap-1.5",
                    span { class: "truncate {SETTING_LABEL_CLASS}", {name.clone()} }
                    AutomationMarks { marks: mark.into_iter().collect::<Vec<_>>() }
                    Tooltip {
                        label: t!(
                            "Always first and never deleted; turn it off or set a Condition to let the column's own message go first."
                        ),
                        draw: move |tip: Vec<Attribute>| rsx! {
                            span {
                                "data-testid": "column-first-message-builtin",
                                class: "shrink-0 rounded-full bg-fg/10 px-2 py-px text-[11px] font-medium text-fg-tertiary",
                                ..tip,
                                {t!("Built-in")}
                            }
                        },
                    }
                    if state.dirty {
                        UnsavedDot {}
                    }
                }
                Sentence {
                    test_id: "column-first-message-sentence",
                    text,
                    tip,
                    is_code: false,
                }
            }
            if !read_only {
                RowButton {
                    test_id: "column-first-message-edit",
                    label: t!("Edit {name}", name = &name),
                    icon: PENCIL,
                    onclick: onedit,
                }
                if is_reworded {
                    RowButton {
                        test_id: "column-first-message-reset",
                        label: t!("Reset to default message"),
                        icon: ROTATE_CCW,
                        onclick: state.onreset,
                    }
                } else {
                    // As wide as the trash, so the pencils stand under each other.
                    span { "aria-hidden": "true", class: "w-[21px] shrink-0" }
                }
            }
            span {
                onclick: move |event| event.stop_propagation(),
                class: "flex",
                {switch}
            }
        }
    }
}

#[component]
fn UnsavedDot() -> Element {
    rsx! {
        Tooltip {
            label: t!("Unsaved"),
            draw: move |tip: Vec<Attribute>| rsx! {
                span { class: "h-1.5 w-1.5 shrink-0 rounded-full bg-accent", ..tip }
            },
        }
    }
}

/// What a row does, on one line. The tip has all of it.
#[component]
fn Sentence(test_id: &'static str, text: String, tip: String, is_code: bool) -> Element {
    rsx! {
        Tooltip {
            label: tip,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-testid": test_id,
                    class: "block truncate mt-[3px] text-xs text-fg-muted",
                    class: if is_code { "font-mono" },
                    ..tip,
                    {text.clone()}
                }
            },
        }
    }
}

#[component]
fn RowButton(
    test_id: &'static str,
    label: String,
    icon: IconData,
    onclick: EventHandler<()>,
) -> Element {
    rsx! {
        Tooltip {
            label: label.clone(),
            draw: move |tip: Vec<Attribute>| rsx! {
                button {
                    r#type: "button",
                    "data-testid": test_id,
                    "aria-label": label.clone(),
                    onclick: move |event| {
                        // The row opens the editor on a click.
                        event.stop_propagation();
                        onclick.call(());
                    },
                    class: "cursor-pointer rounded p-1 text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg-tertiary",
                    ..tip,
                    Icon { icon: icon.clone(), size: 13.0 }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: Rect = Rect {
        left: 0.0,
        top: 100.0,
        width: 200.0,
        height: 40.0,
    };

    #[test]
    fn a_row_stays_in_its_group_and_in_what_can_be_seen() {
        assert_eq!(
            edges(Some((80.0, 300.0)), Some((90.0, 200.0))),
            Some((90.0, 200.0))
        );
        assert_eq!(edges(Some((80.0, 300.0)), None), Some((80.0, 300.0)));
        assert_eq!(edges(Some((80.0, 90.0)), Some((90.0, 200.0))), None);
        assert!((clamped(-50.0, &ROW, 80.0, 300.0) + 20.0).abs() < f64::EPSILON);
        assert!((clamped(500.0, &ROW, 80.0, 300.0) - 160.0).abs() < f64::EPSILON);
        assert!((clamped(30.0, &ROW, 80.0, 300.0) - 30.0).abs() < f64::EPSILON);
    }
}
