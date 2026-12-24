//! The one place an automation is edited: its name, then a section for each part of the rule. What a type needs is
//! drawn from the manifest.

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::{language, t};
use kangentic_shared_content::automations::filter::normalize_task_filter;
use kangentic_shared_content::automations::final_line_match::StoredConditionKinds;
use kangentic_shared_content::automations::first_message::{
    is_first_message_reworded, normalize_first_message, normalize_first_message_condition,
};
use kangentic_shared_content::automations::manifest::{
    AutomationColumnFacts, AutomationField, AutomationFieldKind, AutomationRunnability, EXIT_GROUP_BUDGET_MS,
    FieldDefault, automation_field_unavailable_reason, automation_manifest, automation_trigger_label,
    can_column_offer_trigger, is_type_offered_on_trigger, stable_automation_types,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::{DEFAULT_SPAWN_PROMPT_TEMPLATE, TaskTemplateContext};
use kangentic_shared_types::{
    AutomationTaskFilter, AutomationTrigger, AutomationType, Number, Secret, Swimlane, TextMatchSource,
};
use kangentic_ui_common::column_picker::{ColumnPicker, ColumnPickerChoice, LeadingOption};
use kangentic_ui_common::dialogs::base_dialog::{BaseDialog, DialogFooterActions, DialogSaveAction};
use kangentic_ui_common::field::FIELD_CONTROL_CLASS;
use kangentic_ui_common::number_stepper::NumberStepper;
use kangentic_ui_common::optional_tag::OptionalTag;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::page::{self, WebEvent, use_element_ref};
use kangentic_ui_common::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::setting_text::{SETTING_DESCRIPTION_CLASS, SETTING_LABEL_CLASS};
use kangentic_ui_common::template_text_field::{TemplateTextField, TemplateTextFieldInsert};
use kangentic_ui_common::template_variable_picker::TemplateVariablePicker;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::{CHEVRON_DOWN, FUNNEL, REPEAT, ZAP};
use kangentic_ui_stores_board::screen::use_effect_on;
use serde_json::Value;
use wasm_bindgen::JsCast;
use web_sys::{Element as WebElement, HtmlInputElement, HtmlTextAreaElement};

use crate::app::{SelectField, ToggleSwitchField, use_sidebar_app};
use crate::board_manager::automation_drafts::{
    AutomationDraft, column_facts, config_value, draft_condition_kinds, find_name_conflict,
    format_header_lines, parse_header_lines, splice_at_range, with_config_value,
};
use crate::board_manager::automation_icons::AutomationIcon;
use crate::board_manager::automation_type_picker::AutomationTypePicker;
use crate::board_manager::condition_list::{ConditionLineKind, ConditionLines, ConditionList, insert_into};

/// How tall a field for prose grows before it scrolls.
const PROSE_MAX_ROWS: u32 = 8;

/// Whether the type can take longer than all rows of an exit may.
const fn is_slow(automation_type: AutomationType) -> bool {
    matches!(
        automation_type,
        AutomationType::RunScript | AutomationType::Webhook
    )
}

/// Whether the type runs on each trigger in this column, or why not.
fn trigger_answers(
    automation_type: AutomationType,
    column: &AutomationColumnFacts,
) -> impl Iterator<Item = (AutomationTrigger, AutomationRunnability)> {
    let answer = move |trigger: &AutomationTrigger| {
        let runnable = can_column_offer_trigger(automation_type, column, *trigger);
        (*trigger, runnable)
    };
    AutomationTrigger::ALL.iter().map(answer)
}

fn trigger_options(
    automation_type: AutomationType,
    column: &AutomationColumnFacts,
) -> Vec<SegmentedControlOption<AutomationTrigger>> {
    let option = |(trigger, runnable): (AutomationTrigger, AutomationRunnability)| {
        let reason = runnable.err().map(|reason| reason.show());
        SegmentedControlOption {
            value: trigger,
            label: automation_trigger_label(trigger).show(),
            aria_label: None,
            icon: None,
            trailing: None,
            test_id: Some(format!("edit-automation-trigger-{}", trigger.as_str())),
            tip: None,
            disabled: reason.is_some(),
            disabled_reason: reason,
        }
    };
    trigger_answers(automation_type, column).map(option).collect()
}

/// Where a row goes that gets this type: it stays, or goes to the first trigger the column runs the type on, or to
/// the first that has the type.
fn trigger_for_type(
    automation_type: AutomationType,
    current: AutomationTrigger,
    column: &AutomationColumnFacts,
) -> AutomationTrigger {
    if can_column_offer_trigger(automation_type, column, current).is_ok() {
        return current;
    }
    let mut answers = trigger_answers(automation_type, column);
    let runnable = answers.find_map(|(trigger, runnable)| runnable.is_ok().then_some(trigger));
    let offered = || {
        let mut triggers = AutomationTrigger::ALL.iter().copied();
        triggers.find(|trigger| is_type_offered_on_trigger(automation_type, *trigger))
    };
    runnable.or_else(offered).unwrap_or(current)
}

/// The types this column runs on some trigger, and the row's own.
fn type_options(current: AutomationType, column: &AutomationColumnFacts) -> Vec<AutomationType> {
    let runs =
        |automation_type| trigger_answers(automation_type, column).any(|(_, runnable)| runnable.is_ok());
    stable_automation_types()
        .filter(|automation_type| *automation_type == current || runs(*automation_type))
        .collect()
}

/// The row with the Condition the list says: `applyConditionLines`.
#[must_use]
pub fn apply_condition_lines(
    draft: &AutomationDraft,
    lines: &ConditionLines,
    is_on: bool,
) -> AutomationDraft {
    let has = |kind| is_on && lines.has_kind(kind);
    let source = if has(ConditionLineKind::Prompt) {
        Some(TextMatchSource::User)
    } else if has(ConditionLineKind::Reply) {
        Some(TextMatchSource::Agent)
    } else {
        None
    };
    AutomationDraft {
        filter: lines.filter(is_on),
        final_line: source.is_some().then(|| lines.text_match.clone()),
        text_match_source: source.unwrap_or(draft.text_match_source),
        condition: has(ConditionLineKind::Evaluation).then(|| lines.evaluation.clone()),
        ..draft.clone()
    }
}

/// The row as Done gives it back. A Text match away from a turn end goes no further.
fn finished(draft: AutomationDraft) -> AutomationDraft {
    let StoredConditionKinds {
        condition,
        final_line,
        text_match_source,
    } = draft_condition_kinds(&draft);
    AutomationDraft {
        condition,
        final_line,
        text_match_source,
        filter: normalize_task_filter(draft.filter.as_ref()),
        ..draft
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Trigger,
    Condition,
    Action,
    Frequency,
}

/// Edits a copy of the row. Done gives it back, and Cancel drops it.
#[component]
pub fn EditAutomationDialog(
    draft: AutomationDraft,
    column: Swimlane,
    /// What the column's agent reports. `None` while that is not known.
    reports_turn_end: Option<bool>,
    reports_user_messages: Option<bool>,
    /// The other columns of the board, by name.
    columns: Vec<ColumnPickerChoice>,
    automation_agent_ready: bool,
    onopenautomationsettings: EventHandler<()>,
    is_new: bool,
    /// The names of the column's other rows.
    taken_names: Vec<String>,
    ondone: EventHandler<AutomationDraft>,
    oncancel: EventHandler<()>,
) -> Element {
    let outside = use_outside();
    // A value outlives its line and its switch, so what is undone before Done is all there again.
    let mut lines = use_signal(|| ConditionLines::of_draft(&draft));
    let mut condition_on = use_signal(|| !lines.peek().entries.is_empty());
    let mut max_runs = use_signal(|| draft.max_runs.unwrap_or_else(|| Number::from(1)));
    let mut local = use_signal(move || draft);
    let mut open_section = use_signal(|| Some(Section::Action));
    let name_field = use_element_ref();

    use_effect_on((), {
        let name_field = name_field.clone();
        move |()| {
            if let Some(field) = name_field.get() {
                page::focus(&field);
                // The name of a new row is only a stand-in, so the first key replaces it.
                if let Some(field) = field.dyn_ref::<HtmlInputElement>().filter(|_| is_new) {
                    field.select();
                }
            }
        }
    });

    let facts = column_facts(&column, reports_turn_end, None);
    let row = local.read().clone();
    let entry = automation_manifest(row.r#type);
    let has_conflict = find_name_conflict(taken_names.iter().map(String::as_str), &row.name).is_some();
    let is_blocked = has_conflict || js::trim(&row.name).is_empty();
    let options = trigger_options(row.r#type, &facts);
    let types = type_options(row.r#type, &facts);

    let set_config_value = use_callback(move |(key, value): (&'static str, Value)| {
        let mut local = local.write();
        local.config = with_config_value(&local.config, key, value);
    });
    let change_type = use_callback(move |automation_type: AutomationType| {
        let mut local = local.write();
        local.trigger = trigger_for_type(automation_type, local.trigger, &facts);
        local.r#type = automation_type;
    });
    let change_lines = use_callback(move |next: ConditionLines| {
        // The first line switches the Condition on. Without its last one it stays as it is.
        let is_on = *condition_on.peek() || next.entries.len() > lines.peek().entries.len();
        let applied = apply_condition_lines(&local.peek(), &next, is_on);
        lines.set(next);
        condition_on.set(is_on);
        local.set(applied);
    });
    let switch_condition = use_callback(move |is_on: bool| {
        condition_on.set(is_on);
        let applied = apply_condition_lines(&local.peek(), &lines.peek(), is_on);
        local.set(applied);
        if is_on {
            open_section.set(Some(Section::Condition));
        }
    });
    let switch_frequency = use_callback(move |is_on: bool| {
        local.write().max_runs = is_on.then(|| *max_runs.peek());
        if is_on {
            open_section.set(Some(Section::Frequency));
        }
    });
    let done = use_callback(move |()| ondone.call(finished(local.peek().clone())));
    let mut open = move |section: Section, is_open: bool| open_section.set(is_open.then_some(section));

    let is_frequency_on = row.max_runs.is_some();
    let shown_runs = row.max_runs.and_then(Number::as_i64).unwrap_or(1);
    let shown_fields = || entry.fields.iter().filter(|field| !field.hidden);
    let pair_column = shown_fields().find(|field| field.kind == AutomationFieldKind::Column);
    let other_fields = shown_fields().filter(|field| Some(*field) != pair_column);
    let budget_seconds = EXIT_GROUP_BUDGET_MS / 1000;
    rsx! {
        BaseDialog {
            onclose: oncancel,
            test_id: "edit-automation-dialog",
            title: rsx! {
                if is_new {
                    {t!("Add automation")}
                } else {
                    {t!("Edit automation")}
                }
            },
            class: "w-[640px] max-h-[calc(100vh-2rem)]",
            body_class: "flex-1 min-h-0 overflow-y-auto",
            save: DialogSaveAction {
                onsave: done,
                disabled: is_blocked,
            },
            footer: rsx! {
                DialogFooterActions {
                    oncancel,
                    onconfirm: done,
                    confirm_label: t!("Done", context: "button"),
                    confirm_disabled: is_blocked,
                    cancel_test_id: "edit-automation-cancel",
                    confirm_test_id: "edit-automation-done",
                }
            },
            div { class: "flex flex-col gap-3",
                label { class: "flex flex-col gap-1",
                    span { class: SETTING_LABEL_CLASS, {t!("Name")} }
                    input {
                        onmounted: move |event| name_field.keep(&event),
                        "data-testid": "edit-automation-name",
                        value: row.name.clone(),
                        "aria-invalid": "{has_conflict}",
                        oninput: move |event| local.write().name = event.value(),
                        class: "{FIELD_CONTROL_CLASS}",
                        class: if has_conflict { "border-warning" },
                    }
                    if has_conflict {
                        span {
                            "data-testid": "edit-automation-name-error",
                            class: "text-[11px] text-warning",
                            {t!("Already used on this column.")}
                        }
                    }
                }
                RuleCard {
                    test_id: "edit-automation-card-trigger",
                    icon: rsx! {
                        Icon { icon: ZAP, size: 16.0 }
                    },
                    title: t!("Trigger"),
                    description: automation_trigger_label(row.trigger).show(),
                    open: open_section() == Some(Section::Trigger),
                    onopenchange: move |is_open| open(Section::Trigger, is_open),
                    SegmentedControl {
                        quiet: true,
                        full_width: true,
                        aria_label: t!("Trigger"),
                        test_id: "edit-automation-trigger",
                        options,
                        value: row.trigger,
                        onchange: move |trigger| local.write().trigger = trigger,
                    }
                    if row.trigger == AutomationTrigger::Exit && is_slow(row.r#type) {
                        p {
                            "data-testid": "edit-automation-exit-budget",
                            class: SETTING_DESCRIPTION_CLASS,
                            {
                                t!(
                                    "On exit, this column's automations share {exitBudgetSeconds, plural, one {# second} other {# seconds}} in total. Put longer work on enter.",
                                    exitBudgetSeconds = budget_seconds
                                )
                            }
                        }
                    }
                }
                RuleCard {
                    test_id: "edit-automation-card-condition",
                    icon: rsx! {
                        Icon { icon: FUNNEL, size: 16.0 }
                    },
                    title: t!("Condition"),
                    description: t!("Runs only when all match."),
                    checked: condition_on(),
                    ontoggle: switch_condition,
                    open: open_section() == Some(Section::Condition),
                    onopenchange: move |is_open| open(Section::Condition, is_open),
                    ConditionList {
                        lines: lines(),
                        onchange: change_lines,
                        lines_off: !condition_on(),
                        trigger: row.trigger,
                        reports_user_messages,
                        automation_agent_ready,
                        onopenautomationsettings,
                    }
                }
                RuleCard {
                    test_id: "edit-automation-card-action",
                    icon: rsx! {
                        AutomationIcon { name: entry.icon, size: 16.0, "data-icon": entry.icon }
                    },
                    title: t!("Action"),
                    description: entry.label.show(),
                    open: open_section() == Some(Section::Action),
                    onopenchange: move |is_open| open(Section::Action, is_open),
                    div { class: if pair_column.is_some() { "grid grid-cols-2 gap-3" } else { "flex flex-col" },
                        div { class: "flex min-w-0 flex-col gap-1.5",
                            span { class: "flex items-center gap-1.5",
                                span { class: SETTING_LABEL_CLASS, {t!("Type")} }
                                {
                                    outside
                                        .info_tip(
                                            &t!("Type"),
                                            &t!("What runs. Each type brings its own fields."),
                                        )
                                }
                            }
                            AutomationTypePicker {
                                test_id: "edit-automation-type",
                                aria_label: t!("Type"),
                                value: row.r#type,
                                options: types,
                                onchange: change_type,
                            }
                        }
                        if let Some(field) = pair_column {
                            ManifestField {
                                field: *field,
                                value: config_value(&row.config, field.key),
                                onchange: move |value| set_config_value.call((field.key, value)),
                                columns: columns.clone(),
                                trigger: row.trigger,
                            }
                        }
                    }
                    for field in other_fields {
                        ManifestField {
                            key: "{field.key}",
                            field: *field,
                            value: config_value(&row.config, field.key),
                            onchange: move |value| set_config_value.call((field.key, value)),
                            columns: columns.clone(),
                            trigger: row.trigger,
                        }
                    }
                }
                RuleCard {
                    test_id: "edit-automation-card-frequency",
                    icon: rsx! {
                        Icon { icon: REPEAT, size: 16.0 }
                    },
                    title: t!("Frequency"),
                    description: t!("How many times it can run on a task."),
                    checked: is_frequency_on,
                    ontoggle: switch_frequency,
                    open: open_section() == Some(Section::Frequency),
                    onopenchange: move |is_open| open(Section::Frequency, is_open),
                    div { class: "flex items-center gap-3",
                        span {
                            "data-testid": "edit-automation-max-runs-label",
                            "data-dimmed": "{!is_frequency_on}",
                            class: "flex min-w-0 flex-1 items-center gap-1.5",
                            class: if !is_frequency_on { "opacity-50" },
                            span { class: SETTING_LABEL_CLASS, {t!("Maximum runs")} }
                            {
                                outside
                                    .info_tip(
                                        &t!("Maximum runs"),
                                        &t!(
                                            "Starts over when you move the task or it leaves Done, not when an agent or an automation moves it elsewhere."
                                        ),
                                    )
                            }
                        }
                        NumberStepper {
                            test_id: "edit-automation-max-runs",
                            aria_label: t!("Maximum runs"),
                            value: shown_runs,
                            disabled: !is_frequency_on,
                            onchange: move |next: i64| {
                                #[expect(clippy::cast_precision_loss, reason = "the stepper stops at 999")]
                                let next = Number::new(next as f64);
                                max_runs.set(next);
                                local.write().max_runs = Some(next);
                            },
                        }
                    }
                }
            }
        }
    }
}

/// A section of the rule: a header that opens and closes it, with a switch when it has one, over its fields. The
/// body stays in the page while it is shut, so it can slide.
#[component]
fn RuleCard(
    test_id: &'static str,
    icon: Element,
    title: String,
    /// Under the title: what the section is about, or the value it has.
    description: String,
    /// Whether its switch is on. A section without one has none.
    checked: Option<bool>,
    ontoggle: Option<EventHandler<bool>>,
    open: bool,
    onopenchange: Option<EventHandler<bool>>,
    /// Nothing opens it.
    #[props(default)]
    locked: bool,
    children: Element,
) -> Element {
    let app = use_sidebar_app();
    let section = use_element_ref();
    let body = use_element_ref();
    let toggle = use_callback(move |is_on| {
        if let Some(ontoggle) = ontoggle {
            ontoggle.call(is_on);
        }
    });
    let click = {
        let (section, body) = (section.clone(), body.clone());
        move |event: MouseEvent| {
            let target = event.web().and_then(|event| page::target_node(&event));
            let Some(target) = target.and_then(|target| target.dyn_into::<WebElement>().ok()) else {
                return;
            };
            // A click in a menu of the body arrives here too, though the menu is elsewhere in the page.
            if locked || !section.contains(Some(&target)) || body.contains(Some(&target)) {
                return;
            }
            let is_own_control = target
                .closest("[role=\"switch\"], a")
                .is_ok_and(|found| found.is_some());
            if let Some(onopenchange) = onopenchange.filter(|_| !is_own_control) {
                onopenchange.call(!open);
            }
        }
    };
    let body_id = format!("{test_id}-body");
    let name = title.clone();
    let switch = checked.map(|checked| {
        app.elsewhere.toggle_switch(ToggleSwitchField {
            checked,
            onchange: toggle,
            disabled: false,
            aria_label: title.clone(),
            read_only: false,
            test_id: Some(format!("{test_id}-switch")),
            disabled_reason: None,
        })
    });
    rsx! {
        section {
            onmounted: move |event| section.keep(&event),
            "data-testid": test_id,
            "data-open": "{open}",
            "aria-label": name,
            onclick: click,
            class: "rounded-lg border border-edge transition-colors",
            class: if !open && !locked { "cursor-pointer select-none hover:bg-surface-hover/70" },
            div {
                "data-testid": "{test_id}-header-row",
                class: "px-3 py-1.5",
                class: if open && !locked { "cursor-pointer select-none rounded-t-lg transition-colors hover:bg-surface-hover/70" },
                div { class: "flex items-center gap-3 px-4 py-2",
                    span {
                        class: "flex w-4 flex-shrink-0 justify-center text-fg-muted",
                        "aria-hidden": "true",
                        {icon}
                    }
                    button {
                        r#type: "button",
                        "aria-expanded": "{open}",
                        "aria-controls": body_id.clone(),
                        "data-testid": "{test_id}-header",
                        class: "min-w-0 flex-1 text-left focus:outline-none focus-visible:underline",
                        class: if locked { "cursor-default" } else { "cursor-pointer" },
                        span { class: "block text-sm font-semibold text-fg", {title} }
                        span {
                            "data-testid": "{test_id}-description",
                            class: "mt-0.5 block truncate text-xs text-fg-tertiary",
                            {description}
                        }
                    }
                    if let Some(switch) = switch {
                        span { class: "flex flex-shrink-0", {switch} }
                    }
                    if !locked {
                        Icon {
                            icon: CHEVRON_DOWN,
                            size: 16.0,
                            class: if open { "card-group-chevron flex-shrink-0 text-fg-faint rotate-180" } else { "card-group-chevron flex-shrink-0 text-fg-faint" },
                        }
                    }
                }
            }
            div {
                onmounted: move |event| body.keep(&event),
                id: body_id.clone(),
                "data-testid": body_id,
                class: "card-group-body",
                style: if open { "grid-template-rows:1fr;visibility:visible" } else { "grid-template-rows:0fr;visibility:hidden" },
                div { class: "min-h-0 overflow-hidden",
                    div { class: "px-3 pb-3",
                        div { class: "flex flex-col gap-3 rounded-md bg-surface-hover/40 px-4 py-3",
                            {children}
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn FieldLabel(field: AutomationField) -> Element {
    let label = field.label.show();
    let info = field
        .info
        .map(|info| use_outside().info_tip(&label, &info.show()));
    rsx! {
        span { class: "flex items-center gap-1.5",
            span { class: SETTING_LABEL_CLASS, {label} }
            {info}
            if field.optional {
                OptionalTag {}
            }
        }
    }
}

/// The field's value as a text, or what it starts with.
fn text_or_default(field: &AutomationField, text: &str) -> String {
    match field.default_value {
        _ if !text.is_empty() => text.to_owned(),
        Some(FieldDefault::Text(default)) => default.to_owned(),
        Some(FieldDefault::Number(default)) => Number::new(default).to_string(),
        None => String::new(),
    }
}

/// One field of a type, as the manifest declares it.
#[component]
fn ManifestField(
    field: AutomationField,
    value: Option<Value>,
    onchange: EventHandler<Value>,
    columns: Vec<ColumnPickerChoice>,
    trigger: AutomationTrigger,
) -> Element {
    let test_id = format!("automation-config-{}", field.key);
    let label = field.label.show();
    let text = value
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let change_text = use_callback(move |text: String| onchange.call(Value::String(text)));
    let control = match field.kind {
        AutomationFieldKind::Text | AutomationFieldKind::Textarea => rsx! {
            TextFieldControl { field, text, onchange: change_text, test_id }
        },
        AutomationFieldKind::Segmented => {
            let unavailable = automation_field_unavailable_reason(&field, trigger);
            let unavailable = unavailable.map(|reason| reason.show());
            rsx! {
                div {
                    "data-testid": "{test_id}-row",
                    class: "flex items-center gap-3",
                    div { class: "min-w-0 flex-1",
                        FieldLabel { field }
                    }
                    SegmentedControl {
                        quiet: true,
                        class: "flex-shrink-0",
                        aria_label: label,
                        test_id: test_id.clone(),
                        disabled: unavailable.is_some(),
                        options: segmented_options(&field, unavailable.as_ref()),
                        value: text_or_default(&field, &text),
                        onchange: change_text,
                    }
                }
            }
        }
        AutomationFieldKind::Number => rsx! {
            NumberField { field, value: value.as_ref().and_then(Value::as_f64), onchange, test_id }
        },
        AutomationFieldKind::Select => {
            let chosen = text_or_default(&field, &text);
            use_sidebar_app().elsewhere.select(SelectField {
                disabled: false,
                onchange: change_text,
                class: "appearance-none bg-surface-control border border-edge-input rounded pl-3 pr-10 py-1.5 text-sm text-fg-tertiary w-full focus:outline-none focus:border-accent disabled:cursor-not-allowed",
                wrapper_class: "relative",
                chevron_size: 16.0,
                chevron_class: "right-3",
                attributes: vec![Attribute::new("data-testid", test_id, None, false)],
                options: rsx! {
                    for option in field.options {
                        option {
                            key: "{option.value}",
                            value: option.value,
                            selected: option.value == chosen,
                            {option.label.in_language(language())}
                        }
                    }
                },
            })
        }
        AutomationFieldKind::Column => rsx! {
            ColumnPicker {
                test_id,
                aria_label: label,
                value: text,
                columns,
                leading_option: LeadingOption {
                    value: String::new(),
                    label: t!("Next column"),
                },
                onchange: change_text,
            }
        },
        AutomationFieldKind::Headers => rsx! {
            HeadersField { value, onchange, test_id }
        },
        // The original draws a list's label and no control. No type has one.
        AutomationFieldKind::Lines => VNode::empty(),
    };
    rsx! {
        div { class: "flex min-w-0 flex-col gap-1.5",
            if field.kind != AutomationFieldKind::Segmented {
                FieldLabel { field }
            }
            {control}
            if let Some(hint) = field.hint {
                span { class: "text-[11px] text-fg-faint", {hint.show()} }
            }
        }
    }
}

/// While the field means nothing on the trigger, each option says why. The value stays as it is.
fn segmented_options(
    field: &AutomationField,
    unavailable: Option<&String>,
) -> Vec<SegmentedControlOption<String>> {
    let options = field.options.iter().map(|option| SegmentedControlOption {
        test_id: option.test_id.map(str::to_owned),
        icon: option.icon.map(|name| {
            rsx! {
                AutomationIcon { name, size: 14.0 }
            }
        }),
        disabled: unavailable.is_some(),
        disabled_reason: unavailable.cloned(),
        ..SegmentedControlOption::new(option.value.to_owned(), option.label.in_language(language()))
    });
    options.collect()
}

/// A line or a few of them. One that takes variables has their button at its right end.
#[component]
fn TextFieldControl(
    field: AutomationField,
    text: String,
    onchange: EventHandler<String>,
    test_id: String,
) -> Element {
    let input = use_element_ref();
    let place: TemplateTextFieldInsert = use_hook(|| CopyValue::new(None));
    let has_variables = field.template_variables;
    let is_area = field.kind == AutomationFieldKind::Textarea;
    let placeholder = field.placeholder.map(|text| text.in_language(language()));
    let joined = if has_variables { "rounded-r-none" } else { "" };
    let insert = {
        let (input, text) = (input.clone(), text.clone());
        move |variable: String| {
            if is_area {
                insert_into(place, variable);
                return;
            }
            let Some(node) = input
                .get()
                .and_then(|input| input.dyn_into::<HtmlInputElement>().ok())
            else {
                onchange.call(format!("{text}{variable}"));
                return;
            };
            let place = |place: Result<Option<u32>, _>| {
                place
                    .ok()
                    .flatten()
                    .map_or_else(|| js::length(&text), |place| place as usize)
            };
            let (start, end) = (place(node.selection_start()), place(node.selection_end()));
            let spliced = splice_at_range(&text, start, end, &variable);
            onchange.call(spliced.text);
            // After the field has its new text, which puts the caret at the end.
            page::next_frame(move || {
                page::focus(&node);
                let cursor = u32::try_from(spliced.cursor).unwrap_or(u32::MAX);
                // Fails only for an input with no text in it.
                let _ = node.set_selection_range(cursor, cursor);
            });
        }
    };
    let control = if is_area && has_variables {
        rsx! {
            TemplateTextField {
                value: text,
                onchange,
                context: TaskTemplateContext::Automation,
                test_id: test_id.clone(),
                rows: field.rows.unwrap_or(3),
                grow_max_rows: field.rows.is_none().then_some(PROSE_MAX_ROWS),
                placeholder,
                aria_label: field.label.show(),
                insert: place,
                joined_right: true,
            }
        }
    } else if is_area {
        rsx! {
            textarea {
                onmounted: move |event| input.keep_text_area(&event),
                "data-testid": test_id.clone(),
                value: text,
                rows: "{field.rows.unwrap_or(3)}",
                placeholder,
                oninput: move |event| onchange.call(event.value()),
                class: "w-full resize-y rounded border border-edge-input bg-surface-control px-3 py-1.5 text-sm text-fg-tertiary placeholder-fg-muted focus:border-accent focus:outline-none",
            }
        }
    } else {
        rsx! {
            input {
                onmounted: move |event| input.keep(&event),
                "data-testid": test_id.clone(),
                value: text,
                placeholder,
                oninput: move |event| onchange.call(event.value()),
                class: "{FIELD_CONTROL_CLASS} {joined}",
            }
        }
    };
    if !has_variables {
        return control;
    }
    rsx! {
        div { class: "flex items-stretch",
            div { class: "min-w-0 flex-1", {control} }
            TemplateVariablePicker {
                context: TaskTemplateContext::Automation,
                oninsert: insert,
                test_id: "{test_id}-variable",
            }
        }
    }
}

#[component]
fn NumberField(
    field: AutomationField,
    value: Option<f64>,
    onchange: EventHandler<Value>,
    test_id: String,
) -> Element {
    let shown = value.map_or_else(
        || text_or_default(&field, ""),
        |value| Number::new(value).to_string(),
    );
    rsx! {
        div { class: "flex items-center gap-2",
            div { class: "w-24",
                input {
                    r#type: "number",
                    "data-testid": test_id,
                    value: shown,
                    min: field.min.map(i64::from),
                    max: field.max.map(i64::from),
                    // The field holds a number or nothing, which JavaScript reads as 0.
                    oninput: move |event| {
                        let number = event.value().parse::<f64>().unwrap_or_default();
                        onchange.call(serde_json::to_value(Number::new(number)).unwrap_or_default());
                    },
                    class: FIELD_CONTROL_CLASS,
                }
            }
            if let Some(unit) = field.unit {
                span { class: SETTING_DESCRIPTION_CLASS, {unit.show()} }
            }
        }
    }
}

/// The headers of a request, one a line. The original draws them from what it read of them, so a line goes away
/// until it has a colon. A pasted one stays.
#[component]
fn HeadersField(value: Option<Value>, onchange: EventHandler<Value>, test_id: String) -> Element {
    let area = use_element_ref();
    let headers: Option<IndexMap<String, Secret>> =
        value.and_then(|value| serde_json::from_value(value).ok());
    let kept = area.clone();
    rsx! {
        textarea {
            onmounted: move |event| kept.keep_text_area(&event),
            "data-testid": test_id,
            rows: "2",
            value: format_header_lines(headers.as_ref()),
            oninput: move |event| {
                let headers = parse_header_lines(&event.value());
                let shown = format_header_lines(Some(&headers));
                if let Some(area) = area.get().and_then(|area| area.dyn_into::<HtmlTextAreaElement>().ok()) {
                    // React writes it back after each key, also when it is the same as before.
                    if area.value() != shown {
                        area.set_value(&shown);
                    }
                }
                onchange.call(serde_json::to_value(headers).unwrap_or_default());
            },
            class: "w-full resize-y rounded border border-edge-input bg-surface-control px-3 py-1.5 font-mono text-xs text-fg-tertiary placeholder-fg-muted focus:border-accent focus:outline-none",
        }
    }
}

/// What the dialog of the built-in row gives back.
#[derive(Debug, Clone, PartialEq)]
pub struct FirstMessageEdit {
    /// `None` for the default one.
    pub message: Option<String>,
    pub filter: Option<AutomationTaskFilter>,
    /// The Condition's Evaluation.
    pub condition: Option<String>,
}

/// The built-in "Send first message" row, opened. Only its Condition and its message can change.
#[component]
pub fn FirstMessageDialog(
    /// The column's own. `None` is the default one.
    message: Option<String>,
    filter: Option<AutomationTaskFilter>,
    condition: Option<String>,
    automation_agent_ready: bool,
    onopenautomationsettings: EventHandler<()>,
    ondone: EventHandler<FirstMessageEdit>,
    oncancel: EventHandler<()>,
) -> Element {
    let outside = use_outside();
    let mut draft = use_signal(|| message.unwrap_or_else(|| DEFAULT_SPAWN_PROMPT_TEMPLATE.to_owned()));
    let mut lines = use_signal(|| ConditionLines::of_first_message(filter.as_ref(), condition.as_deref()));
    let mut condition_on = use_signal(|| !lines.peek().entries.is_empty());
    let mut open_section = use_signal(|| Some(Section::Action));
    let place: TemplateTextFieldInsert = use_hook(|| CopyValue::new(None));

    let is_reworded = is_first_message_reworded(Some(&draft.read()), DEFAULT_SPAWN_PROMPT_TEMPLATE);
    let done = use_callback(move |()| {
        let (draft, lines, is_on) = (draft.peek(), lines.peek(), *condition_on.peek());
        let message = normalize_first_message(Some(&draft), DEFAULT_SPAWN_PROMPT_TEMPLATE);
        let evaluation = Some(lines.evaluation.as_str());
        let evaluation = evaluation.filter(|_| is_on && lines.has_kind(ConditionLineKind::Evaluation));
        ondone.call(FirstMessageEdit {
            message: message.map(str::to_owned),
            filter: lines.filter(is_on),
            condition: normalize_first_message_condition(evaluation).map(str::to_owned),
        });
    });
    let change_lines = use_callback(move |next: ConditionLines| {
        if next.entries.len() > lines.peek().entries.len() {
            condition_on.set(true);
        }
        lines.set(next);
    });
    let switch_condition = use_callback(move |is_on: bool| {
        condition_on.set(is_on);
        if is_on {
            open_section.set(Some(Section::Condition));
        }
    });
    let mut open = move |section: Section, is_open: bool| open_section.set(is_open.then_some(section));
    let send_message = automation_manifest(AutomationType::SendMessage);
    rsx! {
        BaseDialog {
            onclose: oncancel,
            test_id: "first-message-dialog",
            title: rsx! {
                span { class: "flex items-center gap-2",
                    {t!("Edit automation")}
                    span { class: "rounded-full bg-fg/10 px-2 py-px text-[11px] font-medium text-fg-tertiary",
                        {t!("Built-in")}
                    }
                }
            },
            class: "w-[640px] max-h-[calc(100vh-2rem)]",
            body_class: "flex-1 min-h-0 overflow-y-auto",
            save: DialogSaveAction {
                onsave: done,
                disabled: false,
            },
            footer: rsx! {
                DialogFooterActions {
                    oncancel,
                    onconfirm: done,
                    confirm_label: t!("Done", context: "button"),
                    cancel_test_id: "first-message-cancel",
                    confirm_test_id: "first-message-done",
                }
            },
            div { class: "flex flex-col gap-3",
                label { class: "flex flex-col gap-1",
                    span { class: SETTING_LABEL_CLASS, {t!("Name")} }
                    input {
                        readonly: true,
                        "data-testid": "first-message-name",
                        value: t!("Send first message"),
                        class: "{FIELD_CONTROL_CLASS} text-fg-muted",
                    }
                }
                RuleCard {
                    test_id: "first-message-card-trigger",
                    icon: rsx! {
                        Icon { icon: ZAP, size: 16.0 }
                    },
                    title: t!("Trigger"),
                    description: t!("On task enter, a task's first agent only"),
                    open: false,
                    locked: true,
                }
                RuleCard {
                    test_id: "first-message-card-condition",
                    icon: rsx! {
                        Icon { icon: FUNNEL, size: 16.0 }
                    },
                    title: t!("Condition"),
                    description: t!("Runs only when all match."),
                    checked: condition_on(),
                    ontoggle: switch_condition,
                    open: open_section() == Some(Section::Condition),
                    onopenchange: move |is_open| open(Section::Condition, is_open),
                    div { class: "flex flex-col gap-2",
                        ConditionList {
                            lines: lines(),
                            onchange: change_lines,
                            lines_off: !condition_on(),
                            trigger: AutomationTrigger::Enter,
                            automation_agent_ready,
                            onopenautomationsettings,
                            // It is sent on enter, where there is no reply and no prompt yet.
                            excluded_kinds: vec![ConditionLineKind::Reply, ConditionLineKind::Prompt],
                        }
                        p {
                            "data-testid": "first-message-condition-hint",
                            class: SETTING_DESCRIPTION_CLASS,
                            {t!("Other tasks open on the column's next message that matches them.")}
                        }
                    }
                }
                RuleCard {
                    test_id: "first-message-card-action",
                    icon: rsx! {
                        AutomationIcon { name: send_message.icon, size: 16.0 }
                    },
                    title: t!("Action"),
                    description: send_message.label.show(),
                    open: open_section() == Some(Section::Action),
                    onopenchange: move |is_open| open(Section::Action, is_open),
                    div { class: "flex min-w-0 flex-col gap-1.5",
                        span { class: "flex items-center gap-1.5",
                            span { class: SETTING_LABEL_CLASS, {t!("Message")} }
                            {
                                outside
                                    .info_tip(
                                        &t!("Message"),
                                        &t!(
                                            "What a task's first agent opens on; a workflow task needs the Workflow variable to run on its own."
                                        ),
                                    )
                            }
                            if is_reworded {
                                button {
                                    r#type: "button",
                                    "data-testid": "first-message-reset",
                                    onclick: move |_| draft.set(DEFAULT_SPAWN_PROMPT_TEMPLATE.to_owned()),
                                    class: "ml-auto cursor-pointer text-xs text-accent hover:underline",
                                    {t!("Reset to default")}
                                }
                            }
                        }
                        div { class: "flex items-stretch",
                            div { class: "min-w-0 flex-1",
                                TemplateTextField {
                                    value: draft(),
                                    onchange: move |text| draft.set(text),
                                    context: TaskTemplateContext::Spawn,
                                    test_id: "first-message-message",
                                    grow_max_rows: PROSE_MAX_ROWS,
                                    aria_label: t!("Message"),
                                    insert: place,
                                    joined_right: true,
                                }
                            }
                            TemplateVariablePicker {
                                context: TaskTemplateContext::Spawn,
                                oninsert: move |variable| insert_into(place, variable),
                                test_id: "first-message-message-variable",
                            }
                        }
                    }
                }
            }
        }
    }
}
