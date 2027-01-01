//! The Condition of an automation: a list of lines that all have to hold. One of priorities or of labels says With or
//! Without, so either can be on the list twice.

use dioxus::prelude::*;
use indexmap::IndexMap;
use kangentic_i18n::{Message, msg, t};
use kangentic_shared_content::automations::filter::{
    TaskFilterMode, empty_filter_list, normalize_task_filter,
};
use kangentic_shared_content::automations::final_line_match::{
    TEXT_MATCH_PLACEHOLDER, TEXT_MATCH_USER_PLACEHOLDER,
};
use kangentic_shared_domain::templates::TaskTemplateContext;
use kangentic_shared_types::{
    AutomationTaskFilter, AutomationTrigger, Number, TaskFilterList, TextMatchSource,
};
use kangentic_ui_common::backlog::priority_labels::display_priority_label;
use kangentic_ui_common::backlog::priority_meter::PriorityMeter;
use kangentic_ui_common::controls::segmented_control::{SegmentedControl, SegmentedControlOption};
use kangentic_ui_common::fields::label_input::LabelInput;
use kangentic_ui_common::fields::template_text_field::{
    TemplateTextField, TemplateTextFieldInsert,
};
use kangentic_ui_common::fields::template_variable_picker::TemplateVariablePicker;
use kangentic_ui_common::outside::use_outside;
use kangentic_ui_common::overlays::overlay_popover::OverlayPopover;
use kangentic_ui_common::overlays::popover_position::{PopoverOptions, use_popover_position};
use kangentic_ui_common::page::{self, use_element_ref};
use kangentic_ui_common::{Draw, Tooltip};
use kangentic_ui_kit::icon::{
    BOT, INFO, IconData, MESSAGE_SQUARE_TEXT, PLUS, SETTINGS, SIGNAL_HIGH, TAG, TEXT_SEARCH, X,
};
use kangentic_ui_kit::{INERT, Icon};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::automation::automation_drafts::AutomationDraft;
use crate::automation::pattern_lines_field::PatternLinesField;
use crate::automation::text_match_patterns_tip::TextMatchPatternsTip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConditionLineKind {
    Priority,
    Labels,
    Reply,
    Prompt,
    Evaluation,
}

impl ConditionLineKind {
    /// In the order the lines of a saved row are listed.
    pub const ALL: [Self; 5] = [
        Self::Priority,
        Self::Labels,
        Self::Reply,
        Self::Prompt,
        Self::Evaluation,
    ];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Priority => "priority",
            Self::Labels => "labels",
            Self::Reply => "reply",
            Self::Prompt => "prompt",
            Self::Evaluation => "evaluation",
        }
    }

    /// Whether a line of it says With or Without.
    #[must_use]
    pub const fn has_modes(self) -> bool {
        matches!(self, Self::Priority | Self::Labels)
    }

    /// Reply and Prompt are one field of the row, so a list has at most one of them.
    const fn is_text(self) -> bool {
        matches!(self, Self::Reply | Self::Prompt)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConditionLineEntry {
    /// Stays the same when the line's mode changes.
    pub key: String,
    pub kind: ConditionLineKind,
    /// Which of the kind's lists the line has. With for a kind that has no modes.
    pub mode: TaskFilterMode,
}

impl ConditionLineEntry {
    /// The line in test ids: its kind, and whether it is a Without line.
    #[must_use]
    pub fn line_id(&self) -> String {
        condition_line_id(self.kind, self.mode)
    }
}

/// `conditionLineId`
#[must_use]
pub fn condition_line_id(kind: ConditionLineKind, mode: TaskFilterMode) -> String {
    match mode {
        TaskFilterMode::With => kind.as_str().to_owned(),
        TaskFilterMode::Without => format!("{}-without", kind.as_str()),
    }
}

/// The list as a dialog holds it. A value outlives its line, so a line that comes back has it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionLines {
    /// In the order they were added.
    pub entries: Vec<ConditionLineEntry>,
    pub priorities: TaskFilterList<Number>,
    pub labels: TaskFilterList<String>,
    /// The patterns of Reply or Prompt, one a line.
    pub text_match: String,
    pub evaluation: String,
}

impl ConditionLines {
    /// Those of a saved row: `linesFromDraft`.
    #[must_use]
    pub fn of_draft(draft: &AutomationDraft) -> Self {
        let text_kind = match draft.text_match_source {
            TextMatchSource::Agent => ConditionLineKind::Reply,
            TextMatchSource::User => ConditionLineKind::Prompt,
        };
        let text = draft.final_line.as_deref().map(|text| (text_kind, text));
        Self::new(draft.filter.as_ref(), text, draft.condition.as_deref())
    }

    /// Those of a column's first message, which has no Text match.
    #[must_use]
    pub fn of_first_message(
        filter: Option<&AutomationTaskFilter>,
        condition: Option<&str>,
    ) -> Self {
        Self::new(filter, None, condition)
    }

    fn new(
        filter: Option<&AutomationTaskFilter>,
        text: Option<(ConditionLineKind, &str)>,
        condition: Option<&str>,
    ) -> Self {
        let AutomationTaskFilter { priorities, labels } = normalize_task_filter(filter)
            .unwrap_or_else(|| AutomationTaskFilter {
                priorities: empty_filter_list(),
                labels: empty_filter_list(),
            });
        let mut entries = Vec::new();
        for kind in ConditionLineKind::ALL {
            for mode in TaskFilterMode::ALL.iter().copied() {
                let is_listed = match (kind, mode) {
                    (ConditionLineKind::Priority, TaskFilterMode::With) => {
                        !priorities.with.is_empty()
                    }
                    (ConditionLineKind::Priority, TaskFilterMode::Without) => {
                        !priorities.without.is_empty()
                    }
                    (ConditionLineKind::Labels, TaskFilterMode::With) => !labels.with.is_empty(),
                    (ConditionLineKind::Labels, TaskFilterMode::Without) => {
                        !labels.without.is_empty()
                    }
                    (_, TaskFilterMode::Without) => false,
                    (ConditionLineKind::Evaluation, TaskFilterMode::With) => condition.is_some(),
                    (kind, TaskFilterMode::With) => {
                        text.is_some_and(|(text_kind, _)| text_kind == kind)
                    }
                };
                if is_listed {
                    entries.push(ConditionLineEntry {
                        key: condition_line_id(kind, mode),
                        kind,
                        mode,
                    });
                }
            }
        }
        Self {
            entries,
            priorities,
            labels,
            text_match: text.map(|(_, text)| text).unwrap_or_default().to_owned(),
            evaluation: condition.unwrap_or_default().to_owned(),
        }
    }

    /// Whether such a line is on the list: `hasConditionLine`.
    #[must_use]
    pub fn has(&self, kind: ConditionLineKind, mode: TaskFilterMode) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.kind == kind && entry.mode == mode)
    }

    /// Whether a line of this kind is on the list, whatever its mode.
    #[must_use]
    pub fn has_kind(&self, kind: ConditionLineKind) -> bool {
        self.entries.iter().any(|entry| entry.kind == kind)
    }

    /// What the lines of priorities and labels ask for: `filterFromLines`. The list of a line that is gone is not in
    /// it, and nothing is while the Condition is off.
    #[must_use]
    pub fn filter(&self, is_on: bool) -> Option<AutomationTaskFilter> {
        fn kept<Entry: Clone>(list: &[Entry], is_kept: bool) -> Vec<Entry> {
            if is_kept { list.to_vec() } else { Vec::new() }
        }
        let has = |kind, mode| is_on && self.has(kind, mode);
        let (priority, labels) = (ConditionLineKind::Priority, ConditionLineKind::Labels);
        let (with, without) = (TaskFilterMode::With, TaskFilterMode::Without);
        normalize_task_filter(Some(&AutomationTaskFilter {
            priorities: TaskFilterList {
                with: kept(&self.priorities.with, has(priority, with)),
                without: kept(&self.priorities.without, has(priority, without)),
            },
            labels: TaskFilterList {
                with: kept(&self.labels.with, has(labels, with)),
                without: kept(&self.labels.without, has(labels, without)),
            },
        }))
    }

    /// The mode a new line of this kind starts in: With while no other line has it.
    fn free_mode(&self, kind: ConditionLineKind) -> TaskFilterMode {
        if kind.has_modes() && self.has(kind, TaskFilterMode::With) {
            TaskFilterMode::Without
        } else {
            TaskFilterMode::With
        }
    }

    /// The line in the other mode, with its values. Another line of the kind gets those this mode had.
    fn with_mode(&self, key: &str, mode: TaskFilterMode) -> Option<Self> {
        let index = self.entries.iter().position(|entry| entry.key == key)?;
        let mut next = self.clone();
        let entry = next.entries.get_mut(index)?;
        if entry.mode == mode {
            return None;
        }
        entry.mode = mode;
        match entry.kind {
            ConditionLineKind::Priority => {
                std::mem::swap(&mut next.priorities.with, &mut next.priorities.without);
            }
            ConditionLineKind::Labels => {
                std::mem::swap(&mut next.labels.with, &mut next.labels.without)
            }
            _ => return None,
        }
        Some(next)
    }
}

/// Why a line of this kind does nothing on this trigger: `conditionKindUnavailable`.
#[must_use]
pub fn condition_kind_unavailable(
    kind: ConditionLineKind,
    trigger: AutomationTrigger,
) -> Option<Message> {
    (kind.is_text() && trigger != AutomationTrigger::TurnEnd).then(|| msg!("Turn end only"))
}

/// The kinds that can still be added: `addableConditionKinds`. `excluded` are those this list never has.
#[must_use]
pub fn addable_condition_kinds(
    entries: &[ConditionLineEntry],
    trigger: AutomationTrigger,
    reports_user_messages: Option<bool>,
    excluded: &[ConditionLineKind],
) -> Vec<ConditionLineKind> {
    let has_text = entries.iter().any(|entry| entry.kind.is_text());
    let is_addable = |kind: &ConditionLineKind| {
        let count = entries.iter().filter(|entry| entry.kind == *kind).count();
        let most = if kind.has_modes() {
            TaskFilterMode::ALL.len()
        } else {
            1
        };
        !excluded.contains(kind)
            && count < most
            && !(kind.is_text() && (has_text || trigger != AutomationTrigger::TurnEnd))
            && !(*kind == ConditionLineKind::Prompt && reports_user_messages == Some(false))
    };
    ConditionLineKind::ALL
        .into_iter()
        .filter(is_addable)
        .collect()
}

/// How a kind reads, in the menu and on its line.
struct KindInfo {
    icon: IconData,
    name: Message,
    description: Message,
}

const fn kind_info(kind: ConditionLineKind) -> KindInfo {
    match kind {
        ConditionLineKind::Priority => KindInfo {
            icon: SIGNAL_HIGH,
            name: msg!("Priority", context: "condition kind"),
            description: msg!("The task's priority level"),
        },
        ConditionLineKind::Labels => KindInfo {
            icon: TAG,
            name: msg!("Labels", context: "condition kind"),
            description: msg!("The task's labels"),
        },
        ConditionLineKind::Reply => KindInfo {
            icon: TEXT_SEARCH,
            name: msg!("Reply", context: "condition kind"),
            description: msg!("The agent's last line"),
        },
        ConditionLineKind::Prompt => KindInfo {
            icon: MESSAGE_SQUARE_TEXT,
            name: msg!("Prompt", context: "condition kind"),
            description: msg!("What you sent this turn"),
        },
        ConditionLineKind::Evaluation => KindInfo {
            icon: BOT,
            name: msg!("Evaluation", context: "condition kind"),
            description: msg!("An agent checks your statement"),
        },
    }
}

/// A group of the menu.
struct KindGroup {
    id: &'static str,
    heading: Message,
    kinds: &'static [ConditionLineKind],
}

/// What costs nothing to check comes first.
const KIND_GROUPS: [KindGroup; 3] = [
    KindGroup {
        id: "task",
        heading: msg!("Task", context: "condition group"),
        kinds: &[ConditionLineKind::Priority, ConditionLineKind::Labels],
    },
    KindGroup {
        id: "text",
        heading: msg!("Text match", context: "condition group"),
        kinds: &[ConditionLineKind::Reply, ConditionLineKind::Prompt],
    },
    KindGroup {
        id: "agent",
        heading: msg!("Agent", context: "condition group"),
        kinds: &[ConditionLineKind::Evaluation],
    },
];

#[component]
pub fn ConditionList(
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    /// The Condition is switched off, so its lines take no input. A line can still be added.
    #[props(default)]
    lines_off: bool,
    trigger: AutomationTrigger,
    reports_user_messages: Option<bool>,
    automation_agent_ready: bool,
    onopenautomationsettings: EventHandler<()>,
    /// Kinds the menu never has here.
    #[props(default)]
    excluded_kinds: Vec<ConditionLineKind>,
) -> Element {
    let list = use_element_ref();
    let addable = addable_condition_kinds(
        &lines.entries,
        trigger,
        reports_user_messages,
        &excluded_kinds,
    );
    let add_line = use_callback({
        let (lines, list) = (lines.clone(), list.clone());
        move |kind: ConditionLineKind| {
            let mode = lines.free_mode(kind);
            let line_id = condition_line_id(kind, mode);
            let mut next = lines.clone();
            next.entries.push(ConditionLineEntry {
                key: format!("{line_id}-{}", Uuid::new_v4()),
                kind,
                mode,
            });
            onchange.call(next);
            let list = list.clone();
            page::next_frame(move || {
                let field = format!("[data-condition-field=\"{line_id}\"]");
                let inputs = format!("{field} input, {field} textarea");
                if let Some(input) = list
                    .get()
                    .and_then(|list| page::all_in(&list, &inputs).into_iter().next())
                {
                    page::focus(&input);
                }
            });
        }
    });
    let remove_line = use_callback({
        let lines = lines.clone();
        move |key: String| {
            let mut next = lines.clone();
            next.entries.retain(|entry| entry.key != key);
            onchange.call(next);
        }
    });
    let change_mode = use_callback({
        let lines = lines.clone();
        move |(key, mode): (String, TaskFilterMode)| {
            if let Some(next) = lines.with_mode(&key, mode) {
                onchange.call(next);
            }
        }
    });
    rsx! {
        div {
            onmounted: move |event| list.keep(&event),
            class: "flex flex-col gap-2",
            "data-testid": "edit-automation-condition-list",
            if lines.entries.is_empty() {
                p {
                    "data-testid": "edit-automation-condition-empty",
                    class: "text-xs text-fg-tertiary",
                    {t!("Runs for every task.")}
                }
            } else {
                // The first column is as wide as the longest name in it.
                div {
                    "data-testid": "edit-automation-condition-lines",
                    "inert": lines_off.then_some(INERT),
                    class: "grid grid-cols-[auto_auto_minmax(0,1fr)_auto] items-start gap-x-3 gap-y-2",
                    class: if lines_off { "opacity-50" },
                    for entry in lines.entries.iter().cloned() {
                        ConditionLine {
                            key: "{entry.key}",
                            entry,
                            lines: lines.clone(),
                            onchange,
                            trigger,
                            automation_agent_ready,
                            onopenautomationsettings,
                            onremove: remove_line,
                            onmodechange: change_mode,
                        }
                    }
                }
            }
            if !addable.is_empty() {
                AddConditionButton { addable, onadd: add_line }
            }
        }
    }
}

#[component]
fn ConditionLine(
    entry: ConditionLineEntry,
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    trigger: AutomationTrigger,
    automation_agent_ready: bool,
    onopenautomationsettings: EventHandler<()>,
    onremove: EventHandler<String>,
    onmodechange: EventHandler<(String, TaskFilterMode)>,
) -> Element {
    let ConditionLineEntry { key, kind, mode } = entry;
    let line_id = condition_line_id(kind, mode);
    let info = kind_info(kind);
    let name = info.name.show();
    let unavailable = condition_kind_unavailable(kind, trigger);
    let faded = if unavailable.is_some() {
        "opacity-50"
    } else {
        ""
    };
    let is_other = |other: &ConditionLineEntry| other.key != key && other.kind == kind;
    let other_line_has_mode = lines.entries.iter().any(is_other);
    let field = match kind {
        ConditionLineKind::Priority => rsx! {
            PriorityLineField { lines, onchange, name: name.clone(), mode }
        },
        ConditionLineKind::Labels => rsx! {
            LabelsLineField { lines, onchange, name: name.clone(), mode }
        },
        ConditionLineKind::Reply | ConditionLineKind::Prompt => rsx! {
            TextMatchLineField {
                lines,
                onchange,
                name: name.clone(),
                is_prompt: kind == ConditionLineKind::Prompt,
            }
        },
        // It can be added before there is an agent for it. Then the line says so.
        ConditionLineKind::Evaluation if !automation_agent_ready => rsx! {
            EvaluationSetup { onopenautomationsettings }
        },
        ConditionLineKind::Evaluation => rsx! {
            EvaluationLineField { lines, onchange, name: name.clone() }
        },
    };
    let remove_label = t!("Remove condition");
    let remove_test_id = format!("edit-automation-condition-line-{line_id}-remove");
    let name_test_id = format!("edit-automation-condition-line-{line_id}");
    let shown_name = name.clone();
    let removed = key.clone();
    rsx! {
        Tooltip {
            label: info.description.show(),
            describe: false,
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    "data-testid": name_test_id.clone(),
                    class: "flex h-[34px] select-none items-center gap-2 text-[13px] text-fg-secondary {faded}",
                    ..tip,
                    Icon {
                        icon: info.icon.clone(),
                        size: 16.0,
                        class: "flex-shrink-0 text-fg-muted",
                    }
                    {shown_name.clone()}
                }
            },
        }
        if kind.has_modes() {
            ConditionModeControl {
                line_id: line_id.clone(),
                mode,
                name,
                other_line_has_mode,
                onchange: move |mode| onmodechange.call((key.clone(), mode)),
            }
        } else {
            // Keeps every field at the same edge.
            span { "aria-hidden": "true" }
        }
        div {
            "data-condition-field": line_id.clone(),
            class: "flex min-w-0 flex-col gap-1 {faded}",
            {field}
            if let Some(unavailable) = unavailable {
                span {
                    "data-testid": "edit-automation-condition-line-{line_id}-unavailable",
                    class: "text-[11px] text-fg-faint",
                    {unavailable.show()}
                }
            }
        }
        Tooltip {
            label: remove_label.clone(),
            draw: move |tip: Vec<Attribute>| {
                let removed = removed.clone();
                rsx! {
                    button {
                        r#type: "button",
                        onclick: move |_| onremove.call(removed.clone()),
                        "aria-label": remove_label.clone(),
                        "data-testid": remove_test_id.clone(),
                        class: "flex h-[34px] w-7 cursor-pointer items-center justify-center rounded text-fg-faint transition-colors hover:bg-surface-hover hover:text-fg",
                        ..tip,
                        Icon { icon: X, size: 14.0 }
                    }
                }
            },
        }
    }
}

/// With or Without. The one another line of the kind has cannot be chosen.
#[component]
fn ConditionModeControl(
    line_id: String,
    mode: TaskFilterMode,
    name: String,
    other_line_has_mode: bool,
    onchange: EventHandler<TaskFilterMode>,
) -> Element {
    let taken_reason = t!("Used by the other {name} line", context: "condition mode", name = &name);
    let options = TaskFilterMode::ALL.iter().map(|option| {
        let is_taken = other_line_has_mode && *option != mode;
        SegmentedControlOption {
            value: *option,
            label: match option {
                TaskFilterMode::With => t!("With", context: "condition mode"),
                TaskFilterMode::Without => t!("Without", context: "condition mode"),
            },
            aria_label: None,
            icon: None,
            trailing: None,
            test_id: Some(format!(
                "edit-automation-condition-line-{line_id}-mode-{}",
                option.as_str()
            )),
            tip: None,
            disabled: is_taken,
            disabled_reason: is_taken.then(|| taken_reason.clone()),
        }
    });
    rsx! {
        div { class: "flex h-[34px] items-center",
            SegmentedControl {
                options: options.collect::<Vec<_>>(),
                value: mode,
                onchange,
                quiet: true,
                tight: true,
                aria_label: t!("{name} match", context: "condition mode", name = &name),
                test_id: "edit-automation-condition-line-{line_id}-mode",
            }
        }
    }
}

/// The list a line of this mode has.
fn list_of<Entry>(lists: &TaskFilterList<Entry>, mode: TaskFilterMode) -> &Vec<Entry> {
    match mode {
        TaskFilterMode::With => &lists.with,
        TaskFilterMode::Without => &lists.without,
    }
}

fn set_list<Entry>(lists: &mut TaskFilterList<Entry>, mode: TaskFilterMode, list: Vec<Entry>) {
    match mode {
        TaskFilterMode::With => lists.with = list,
        TaskFilterMode::Without => lists.without = list,
    }
}

#[component]
fn PriorityLineField(
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    name: String,
    mode: TaskFilterMode,
) -> Element {
    let levels = use_outside().priorities();
    let level_count = levels.len();
    let colors: IndexMap<String, String> = levels
        .iter()
        .enumerate()
        .map(|(index, level)| (index.to_string(), level.color.clone()))
        .collect();
    let level_colors = colors.clone();
    let picked: Vec<String> = list_of(&lines.priorities, mode)
        .iter()
        .map(ToString::to_string)
        .collect();
    let level_name = move |value: String| {
        let level = value
            .parse()
            .ok()
            .and_then(|index: usize| levels.get(index));
        level.map_or_else(
            || value.clone(),
            |level| display_priority_label(&level.label),
        )
    };
    rsx! {
        LabelInput {
            labels: picked,
            onchange: move |values: Vec<String>| {
                let levels = values.iter().filter_map(|value| value.parse::<f64>().ok());
                let levels = levels.filter(|level| level.fract() == 0.0).map(Number::from);
                let mut next = lines.clone();
                set_list(&mut next.priorities, mode, levels.collect());
                onchange.call(next);
            },
            label_colors: colors,
            all_existing_labels: (0..level_count).map(|index| index.to_string()).collect::<Vec<_>>(),
            display_value: Draw::from(level_name),
            render_leading: Draw::from(move |value: String| {
                let color = level_colors.get(&value).cloned();
                Some(rsx! {
                    PriorityMeter {
                        level: value.parse::<i64>().unwrap_or_default(),
                        level_count,
                        color: color.unwrap_or_else(|| "#6b7280".to_owned()),
                    }
                })
            }),
            allow_custom: false,
            placeholder: t!("Pick levels..."),
            aria_label: name,
            test_id: format!("edit-automation-condition-{}", condition_line_id(ConditionLineKind::Priority, mode)),
        }
    }
}

/// By itself, so only this line is drawn again when the labels of the tasks change.
#[component]
fn LabelsLineField(
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    name: String,
    mode: TaskFilterMode,
) -> Element {
    let outside = use_outside();
    let labels = list_of(&lines.labels, mode).clone();
    rsx! {
        LabelInput {
            labels,
            onchange: move |values: Vec<String>| {
                let mut next = lines.clone();
                set_list(&mut next.labels, mode, values);
                onchange.call(next);
            },
            label_colors: outside.label_colors(),
            all_existing_labels: outside.all_existing_labels(),
            aria_label: name,
            test_id: format!("edit-automation-condition-{}", condition_line_id(ConditionLineKind::Labels, mode)),
        }
    }
}

/// Puts a variable where the caret of the field is.
pub(crate) fn insert_into(place: TemplateTextFieldInsert, variable: String) {
    let insert = place();
    if let Some(insert) = insert {
        insert.call(variable);
    }
}

#[component]
fn TextMatchLineField(
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    name: String,
    is_prompt: bool,
) -> Element {
    let insert: TemplateTextFieldInsert = use_hook(|| CopyValue::new(None));
    rsx! {
        div { class: "flex items-stretch",
            div { class: "min-w-0 flex-1",
                PatternLinesField {
                    test_id: "edit-automation-final-line",
                    aria_label: name,
                    value: lines.text_match.clone(),
                    placeholder: if is_prompt { TEXT_MATCH_USER_PLACEHOLDER } else { TEXT_MATCH_PLACEHOLDER },
                    disabled: false,
                    onchange: move |text_match| {
                        onchange
                            .call(ConditionLines {
                                text_match,
                                ..lines.clone()
                            });
                    },
                    joined_right: true,
                    end_adornment: rsx! {
                        TextMatchPatternsTip {}
                    },
                    insert,
                }
            }
            // The reply is what the patterns are matched with, so it is no variable of theirs.
            TemplateVariablePicker {
                context: TaskTemplateContext::Automation,
                oninsert: move |variable| insert_into(insert, variable),
                exclude: vec!["agentReply".to_owned()],
                test_id: "edit-automation-final-line-variable",
            }
        }
    }
}

#[component]
fn EvaluationSetup(onopenautomationsettings: EventHandler<()>) -> Element {
    rsx! {
        div {
            "data-testid": "edit-automation-condition-setup",
            class: "flex min-h-[34px] items-center gap-2 rounded border border-accent/40 bg-accent/10 py-1 pl-2.5 pr-1",
            span {
                "data-testid": "edit-automation-condition-setup-text",
                class: "min-w-0 flex-1 text-[13px] text-fg",
                {t!("Needs an Automation agent.")}
            }
            button {
                r#type: "button",
                "data-testid": "edit-automation-open-settings",
                onclick: move |_| onopenautomationsettings.call(()),
                class: "inline-flex flex-shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded border border-accent/50 px-2 py-0.5 text-xs font-medium text-accent-fg transition-colors hover:bg-accent/10",
                Icon { icon: SETTINGS, size: 13.0 }
                {t!("Set up")}
            }
        }
    }
}

#[component]
fn EvaluationLineField(
    lines: ConditionLines,
    onchange: EventHandler<ConditionLines>,
    name: String,
) -> Element {
    let insert: TemplateTextFieldInsert = use_hook(|| CopyValue::new(None));
    rsx! {
        div { class: "flex items-stretch",
            div { class: "min-w-0 flex-1",
                TemplateTextField {
                    value: lines.evaluation.clone(),
                    onchange: move |evaluation| {
                        onchange
                            .call(ConditionLines {
                                evaluation,
                                ..lines.clone()
                            });
                    },
                    context: TaskTemplateContext::Automation,
                    test_id: "edit-automation-condition",
                    placeholder: t!("All tests pass"),
                    aria_label: name,
                    grow_max_rows: 6,
                    insert,
                    joined_right: true,
                    end_adornment: rsx! {
                        EvaluationTip {}
                    },
                }
            }
            TemplateVariablePicker {
                context: TaskTemplateContext::Automation,
                oninsert: move |variable| insert_into(insert, variable),
                test_id: "edit-automation-condition-variable",
            }
        }
    }
}

#[component]
fn EvaluationTip() -> Element {
    rsx! {
        Tooltip {
            label: t!("An Automation agent reads this statement against the turn and answers yes or no, after the variables are filled in."),
            draw: move |tip: Vec<Attribute>| rsx! {
                span {
                    tabindex: "0",
                    role: "img",
                    "aria-label": t!("How Evaluation works"),
                    "data-testid": "edit-automation-condition-info",
                    class: "inline-flex cursor-help text-fg-faint hover:text-fg-tertiary",
                    ..tip,
                    Icon { icon: INFO, size: 13.0 }
                }
            },
        }
    }
}

/// The button under the lines, and its menu of the kinds that can still be added.
#[component]
fn AddConditionButton(
    addable: Vec<ConditionLineKind>,
    onadd: EventHandler<ConditionLineKind>,
) -> Element {
    let mut open = use_signal(|| false);
    let button = use_element_ref();
    let menu = use_element_ref();
    let options = PopoverOptions {
        match_trigger_width: true,
        ..PopoverOptions::FIXED
    };
    let placement = use_popover_position(&button, &menu, open(), options);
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
    let offered = |group: &KindGroup| -> Vec<ConditionLineKind> {
        let kinds = group.kinds.iter().copied();
        kinds.filter(|kind| addable.contains(kind)).collect()
    };
    let groups = KIND_GROUPS
        .iter()
        .map(|group| (group.id, group.heading, offered(group)))
        .filter(|(_, _, kinds)| !kinds.is_empty());
    rsx! {
        button {
            onmounted: move |event| button.keep(&event),
            r#type: "button",
            onclick: move |_| open.toggle(),
            "aria-expanded": "{open}",
            "data-testid": "edit-automation-add-condition",
            class: "flex w-full cursor-pointer items-center justify-center gap-1.5 rounded-md border border-dashed border-edge-input py-1.5 text-xs font-medium text-fg-tertiary transition-colors hover:border-edge hover:bg-surface-hover/40 hover:text-fg",
            Icon { icon: PLUS, size: 14.0 }
            {t!("Add condition")}
        }
        OverlayPopover {
            open: open(),
            popover: menu,
            portal: true,
            transform_origin: placement.center_origin(),
            class: "fixed z-[2147483646] max-h-80 overflow-y-auto rounded-lg border border-edge bg-surface py-1 shadow-xl",
            "data-testid": "edit-automation-add-condition-menu",
            role: "menu",
            "aria-label": t!("Add condition"),
            for (index , (id , heading , kinds)) in groups.enumerate() {
                div {
                    key: "{id}",
                    class: if index > 0 { "mt-1 border-t border-edge/60 pt-1" } else { "" },
                    div { class: "px-3 pb-0.5 pt-1 text-[11px] font-medium uppercase tracking-wide text-fg-faint",
                        {heading.show()}
                    }
                    for kind in kinds {
                        AddConditionOption {
                            key: "{kind.as_str()}",
                            kind,
                            onpick: move |()| {
                                onadd.call(kind);
                                open.set(false);
                            },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AddConditionOption(kind: ConditionLineKind, onpick: EventHandler<()>) -> Element {
    let info = kind_info(kind);
    rsx! {
        button {
            r#type: "button",
            role: "menuitem",
            "data-testid": "edit-automation-add-condition-{kind.as_str()}",
            onclick: move |_| onpick.call(()),
            class: "flex w-full cursor-pointer items-center gap-2 px-3 py-1.5 text-left transition-colors hover:bg-surface-hover focus:outline-none focus-visible:bg-surface-hover",
            Icon {
                icon: info.icon,
                size: 16.0,
                class: "flex-shrink-0 text-fg-muted",
            }
            span { class: "text-[13px] text-fg", {info.name.show()} }
            span { class: "min-w-0 truncate text-xs text-fg-faint", {info.description.show()} }
        }
    }
}
