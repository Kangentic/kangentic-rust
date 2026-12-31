//! `src/shared/automations/automation-manifest.ts`: every automation type, declared once, and where one can
//! run.
//!
//! `isAutomationType` and `isAutomationTrigger` are `text.parse()` of the shared types. A question about a
//! type takes a known one. For an unknown type the original answers `false` or nothing.

use kangentic_i18n::{Locale, Message, Text, msg, text};
use kangentic_shared_types::{
    AutomationConfig, AutomationTrigger, AutomationType, SwimlaneRole, TextMatchSource,
};

use crate::js;
use kangentic_shared_types::text_enum;

/// Every trigger, in the order the screens list them.
pub const AUTOMATION_TRIGGERS: &[AutomationTrigger] = AutomationTrigger::ALL;

/// The key of a trigger's list in `kangentic.json`.
#[must_use]
pub const fn automation_trigger_file_key(trigger: AutomationTrigger) -> &'static str {
    match trigger {
        AutomationTrigger::Enter => "onEnter",
        AutomationTrigger::TurnEnd => "onTurnEnd",
        AutomationTrigger::Exit => "onExit",
    }
}

/// A trigger as a heading.
#[must_use]
pub const fn automation_trigger_label(trigger: AutomationTrigger) -> Message {
    match trigger {
        AutomationTrigger::Enter => msg!("On task enter"),
        AutomationTrigger::TurnEnd => msg!("On agent turn end"),
        AutomationTrigger::Exit => msg!("On task exit"),
    }
}

/// A trigger in the middle of a sentence.
#[must_use]
pub const fn automation_trigger_phrase(trigger: AutomationTrigger) -> Message {
    match trigger {
        AutomationTrigger::Enter => msg!("on task enter"),
        AutomationTrigger::TurnEnd => msg!("on agent turn end"),
        AutomationTrigger::Exit => msg!("on task exit"),
    }
}

text_enum! {
    /// Which control a field gets.
    pub enum AutomationFieldKind {
        Text = "text",
        Textarea = "textarea",
        Select = "select",
        Segmented = "segmented",
        Lines = "lines",
        Headers = "headers",
        Number = "number",
        Column = "column",
    }
}

text_enum! {
    /// How the value of a template variable is escaped in a field. `None` is only for prose an agent reads.
    pub enum AutomationFieldEscape {
        None = "none",
        Shell = "shell",
        Json = "json",
        Url = "url",
    }
}

/// A text of a field: one of the app's, or one that is the same in every language.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldText {
    Message(Message),
    Fixed(&'static str),
}

impl FieldText {
    #[must_use]
    pub fn in_language(self, locale: Locale) -> String {
        match self {
            Self::Message(message) => message.in_language(locale),
            Self::Fixed(text) => text.to_owned(),
        }
    }
}

/// What a field starts with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FieldDefault {
    Text(&'static str),
    Number(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutomationFieldOption {
    pub value: &'static str,
    pub label: FieldText,
    /// A Lucide icon.
    pub icon: Option<&'static str>,
    pub test_id: Option<&'static str>,
}

/// One input of an automation type. `key` is its key in [`AutomationConfig`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutomationField {
    pub key: &'static str,
    pub label: Message,
    pub kind: AutomationFieldKind,
    pub escape: AutomationFieldEscape,
    pub placeholder: Option<FieldText>,
    pub options: &'static [AutomationFieldOption],
    /// Whether a template variable can stand in it.
    pub template_variables: bool,
    /// A line under the field.
    pub hint: Option<Message>,
    pub min: Option<u32>,
    pub max: Option<u32>,
    pub default_value: Option<FieldDefault>,
    pub rows: Option<u32>,
    pub unit: Option<Message>,
    /// Whether the dialog leaves it out. The file still takes it.
    pub hidden: bool,
    pub optional: bool,
    /// The tip on the field's info mark.
    pub info: Option<Message>,
    /// The trigger the field means nothing on, and why.
    pub unavailable_on: Option<(AutomationTrigger, Message)>,
}

impl AutomationField {
    const fn new(
        key: &'static str,
        label: Message,
        kind: AutomationFieldKind,
        escape: AutomationFieldEscape,
    ) -> Self {
        Self {
            key,
            label,
            kind,
            escape,
            placeholder: None,
            options: &[],
            template_variables: false,
            hint: None,
            min: None,
            max: None,
            default_value: None,
            rows: None,
            unit: None,
            hidden: false,
            optional: false,
            info: None,
            unavailable_on: None,
        }
    }
}

/// Why the field means nothing on this trigger, or `None` when it does.
#[must_use]
pub fn automation_field_unavailable_reason(
    field: &AutomationField,
    trigger: AutomationTrigger,
) -> Option<Message> {
    let (unavailable, reason) = field.unavailable_on?;
    (unavailable == trigger).then_some(reason)
}

text_enum! {
    pub enum AutomationStatus {
        Stable = "stable",
        /// Still runs, and no new one can be added.
        Legacy = "legacy",
    }
}

text_enum! {
    /// Whether a type runs as a task enters To Do or Done.
    pub enum SystemColumnEnter {
        Runs = "runs",
        /// No agent runs there.
        NoAgent = "no-agent",
        /// A task there has no worktree.
        NoWorktree = "no-worktree",
    }
}

/// [`SystemColumnEnter`] for each of the two columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SystemColumns {
    pub todo: SystemColumnEnter,
    pub done: SystemColumnEnter,
}

impl SystemColumns {
    const fn both(answer: SystemColumnEnter) -> Self {
        Self {
            todo: answer,
            done: answer,
        }
    }
}

/// Everything the app says and decides about one automation type.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutomationManifestEntry {
    pub label: Message,
    pub description: Message,
    /// A Lucide icon.
    pub icon: &'static str,
    pub status: AutomationStatus,
    /// Whether it needs the column's agent. The original's `needs` lists `'agent'`, its one value.
    pub needs_agent: bool,
    pub fields: &'static [AutomationField],
    pub timeout_ms: Option<u64>,
    /// How often a failed call is tried, for a network error or a status worth another try.
    pub retry_attempts: Option<u32>,
    /// The triggers it runs on, when not all.
    pub triggers: Option<&'static [AutomationTrigger]>,
    pub trigger_unavailable_reason: Option<Message>,
    /// Whether no row after it runs, because it moves the task away.
    pub ends_group: bool,
    pub system_column_enter: SystemColumns,
}

/// The keys of a row in `kangentic.json` that no field may take.
pub const RESERVED_AUTOMATION_KEYS: [&str; 7] = [
    "name",
    "type",
    "enabled",
    "condition",
    "finalLine",
    "filter",
    "maxRuns",
];
/// Types of older builds that do nothing any more.
pub const RETIRED_ACTION_TYPES: [&str; 3] = ["kill_session", "create_worktree", "cleanup_worktree"];
/// How long all On task exit rows together may take.
pub const EXIT_GROUP_BUDGET_MS: u64 = 60_000;
pub const DEFAULT_SCRIPT_TIMEOUT_MINUTES: u32 = 10;

/// Send message's Delivery.
const DELIVERY: AutomationField = AutomationField {
    options: &[
        AutomationFieldOption {
            value: "immediate",
            label: FieldText::Message(msg!("Run immediately")),
            icon: Some("corner-down-left"),
            test_id: Some("auto-command-mode-immediate"),
        },
        AutomationFieldOption {
            value: "deferred",
            label: FieldText::Message(msg!("Wait for current turn")),
            icon: Some("clock"),
            test_id: Some("auto-command-mode-deferred"),
        },
    ],
    default_value: Some(FieldDefault::Text("immediate")),
    info: Some(msg!(
        "Run immediately interrupts a turn in progress. Wait for current turn sends it when the turn ends."
    )),
    unavailable_on: Some((
        AutomationTrigger::TurnEnd,
        msg!("At a turn end the turn is over, so it sends at once."),
    )),
    ..AutomationField::new(
        "mode",
        msg!("Delivery", context: "automation field"),
        AutomationFieldKind::Segmented,
        AutomationFieldEscape::None,
    )
};

const SEND_MESSAGE: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Send message to agent"),
    description: msg!("Sends a message to the agent working on the task."),
    icon: "message-square",
    status: AutomationStatus::Stable,
    needs_agent: true,
    timeout_ms: None,
    retry_attempts: None,
    triggers: None,
    trigger_unavailable_reason: None,
    ends_group: false,
    system_column_enter: SystemColumns::both(SystemColumnEnter::NoAgent),
    fields: &[
        AutomationField {
            template_variables: true,
            placeholder: Some(FieldText::Message(msg!(
                "Review the latest changes and fix any issues you find"
            ))),
            info: Some(msg!(
                "Sent to the task's agent as if you typed it yourself."
            )),
            ..AutomationField::new(
                "message",
                msg!("Message", context: "automation field"),
                AutomationFieldKind::Textarea,
                AutomationFieldEscape::None,
            )
        },
        DELIVERY,
    ],
};

const RUN_SCRIPT: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Run script"),
    description: msg!("Runs a shell command and waits for it to finish."),
    icon: "square-terminal",
    status: AutomationStatus::Stable,
    needs_agent: false,
    timeout_ms: Some(DEFAULT_SCRIPT_TIMEOUT_MINUTES as u64 * 60_000),
    retry_attempts: None,
    triggers: None,
    trigger_unavailable_reason: None,
    ends_group: false,
    system_column_enter: SystemColumns {
        todo: SystemColumnEnter::NoWorktree,
        done: SystemColumnEnter::Runs,
    },
    fields: &[
        AutomationField {
            template_variables: true,
            rows: Some(3),
            hint: Some(msg!(
                "Runs in the task's worktree, or the project checkout when it has none."
            )),
            ..AutomationField::new(
                "script",
                msg!("Script", context: "automation field"),
                AutomationFieldKind::Textarea,
                AutomationFieldEscape::Shell,
            )
        },
        AutomationField {
            unit: Some(msg!("minutes", context: "automation field unit")),
            min: Some(1),
            max: Some(120),
            default_value: Some(FieldDefault::Number(DEFAULT_SCRIPT_TIMEOUT_MINUTES as f64)),
            hidden: true,
            ..AutomationField::new(
                "timeoutMinutes",
                msg!("Give up after"),
                AutomationFieldKind::Number,
                AutomationFieldEscape::None,
            )
        },
    ],
};

const fn http_method(name: &'static str) -> AutomationFieldOption {
    AutomationFieldOption {
        value: name,
        label: FieldText::Fixed(name),
        icon: None,
        test_id: None,
    }
}

const WEBHOOK: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Call webhook"),
    description: msg!("Sends a request. Retries a network error, 408, 429 or 5xx."),
    icon: "webhook",
    status: AutomationStatus::Stable,
    needs_agent: false,
    timeout_ms: Some(30_000),
    retry_attempts: Some(3),
    triggers: None,
    trigger_unavailable_reason: None,
    ends_group: false,
    system_column_enter: SystemColumns::both(SystemColumnEnter::Runs),
    fields: &[
        AutomationField {
            template_variables: true,
            placeholder: Some(FieldText::Fixed("https://hooks.example.com/abc")),
            ..AutomationField::new(
                "url",
                msg!("URL", context: "automation field"),
                AutomationFieldKind::Text,
                AutomationFieldEscape::Url,
            )
        },
        AutomationField {
            default_value: Some(FieldDefault::Text("POST")),
            options: &[http_method("POST"), http_method("GET"), http_method("PUT")],
            ..AutomationField::new(
                "method",
                msg!("Method", context: "automation field"),
                AutomationFieldKind::Select,
                AutomationFieldEscape::None,
            )
        },
        AutomationField {
            template_variables: true,
            rows: Some(3),
            placeholder: Some(FieldText::Message(msg!(
                "Leave empty to send the default JSON payload"
            ))),
            ..AutomationField::new(
                "body",
                msg!("Body", context: "automation field"),
                AutomationFieldKind::Textarea,
                AutomationFieldEscape::Json,
            )
        },
        AutomationField {
            hint: Some(msg!("One per line, as Name: Value.")),
            ..AutomationField::new(
                "headers",
                msg!("Headers", context: "automation field"),
                AutomationFieldKind::Headers,
                AutomationFieldEscape::None,
            )
        },
    ],
};

const NOTIFY: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Notify me"),
    description: msg!("Notifies you on the desktop and your phone. Opening it opens the task."),
    icon: "bell",
    status: AutomationStatus::Stable,
    needs_agent: false,
    timeout_ms: None,
    retry_attempts: None,
    triggers: None,
    trigger_unavailable_reason: None,
    ends_group: false,
    system_column_enter: SystemColumns::both(SystemColumnEnter::Runs),
    fields: &[
        AutomationField {
            template_variables: true,
            default_value: Some(FieldDefault::Text("{{title}}")),
            ..AutomationField::new(
                "title",
                msg!("Title", context: "automation field"),
                AutomationFieldKind::Text,
                AutomationFieldEscape::None,
            )
        },
        AutomationField {
            template_variables: true,
            default_value: Some(FieldDefault::Text("{{toColumn}}")),
            ..AutomationField::new(
                "body",
                msg!("Body", context: "automation field"),
                AutomationFieldKind::Text,
                AutomationFieldEscape::None,
            )
        },
    ],
};

const MOVE_TO_COLUMN: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Move to column"),
    description: msg!("Moves the task to another column, with a message for the agent there."),
    icon: "square-arrow-right",
    status: AutomationStatus::Stable,
    needs_agent: false,
    timeout_ms: None,
    retry_attempts: None,
    triggers: Some(&[AutomationTrigger::TurnEnd]),
    trigger_unavailable_reason: Some(msg!("Move to column runs only at a turn end.")),
    ends_group: true,
    system_column_enter: SystemColumns::both(SystemColumnEnter::NoAgent),
    fields: &[
        AutomationField {
            default_value: Some(FieldDefault::Text("")),
            info: Some(msg!(
                "Next column is the first choice: the next column on the task's route, or on the board."
            )),
            ..AutomationField::new(
                "targetColumn",
                msg!("Column", context: "automation field"),
                AutomationFieldKind::Column,
                AutomationFieldEscape::None,
            )
        },
        AutomationField {
            template_variables: true,
            optional: true,
            info: Some(msg!("Sent to the agent in that column once it is ready.")),
            ..AutomationField::new(
                "message",
                msg!("Message", context: "automation field"),
                AutomationFieldKind::Textarea,
                AutomationFieldEscape::None,
            )
        },
    ],
};

const SPAWN_AGENT: AutomationManifestEntry = AutomationManifestEntry {
    label: msg!("Start agent"),
    description: msg!("Legacy. The column's Start an agent here setting does this now."),
    icon: "bot",
    status: AutomationStatus::Legacy,
    needs_agent: false,
    timeout_ms: None,
    retry_attempts: None,
    triggers: None,
    trigger_unavailable_reason: None,
    ends_group: false,
    system_column_enter: SystemColumns::both(SystemColumnEnter::NoAgent),
    fields: &[AutomationField {
        template_variables: true,
        rows: Some(3),
        ..AutomationField::new(
            "promptTemplate",
            msg!("Prompt", context: "automation field"),
            AutomationFieldKind::Textarea,
            AutomationFieldEscape::None,
        )
    }],
};

/// `AUTOMATION_MANIFEST[type]`. The types in order are `AutomationType::ALL`.
#[must_use]
pub const fn automation_manifest(
    automation_type: AutomationType,
) -> &'static AutomationManifestEntry {
    match automation_type {
        AutomationType::SendMessage => &SEND_MESSAGE,
        AutomationType::RunScript => &RUN_SCRIPT,
        AutomationType::Webhook => &WEBHOOK,
        AutomationType::Notify => &NOTIFY,
        AutomationType::MoveToColumn => &MOVE_TO_COLUMN,
        AutomationType::SpawnAgent => &SPAWN_AGENT,
    }
}

/// What decides whether a column can run an automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutomationColumnFacts {
    /// Whether the column starts an agent.
    pub auto_spawn: bool,
    pub role: Option<SwimlaneRole>,
    /// `Some(false)` when its agent cannot tell that a turn ended.
    pub reports_turn_end: Option<bool>,
    /// `Some(false)` when its agent cannot tell what the user wrote.
    pub reports_user_messages: Option<bool>,
}

pub const USER_MESSAGES_UNREPORTED_REASON: Message =
    msg!("This column's agent doesn't report the messages you send.");
pub const AUTOMATIONS_DISABLED_REASON: Message = msg!("Automations are paused for this task.");

/// Whether something runs, or why it does not.
pub type AutomationRunnability = Result<(), Text>;

/// Whether the column runs this type on this trigger. `text_match_source` is the row's, when it has one.
///
/// # Errors
///
/// The reason it does not, for the user.
pub fn can_column_run(
    automation_type: AutomationType,
    column: &AutomationColumnFacts,
    trigger: AutomationTrigger,
    text_match_source: Option<TextMatchSource>,
) -> AutomationRunnability {
    can_column_offer_trigger(automation_type, column, trigger)?;
    if automation_needs_agent(automation_type) && !column.auto_spawn {
        return Err(msg!("Start an agent here is off.").into());
    }
    if trigger == AutomationTrigger::TurnEnd
        && text_match_source == Some(TextMatchSource::User)
        && column.reports_user_messages == Some(false)
    {
        return Err(USER_MESSAGES_UNREPORTED_REASON.into());
    }
    Ok(())
}

/// Whether the column offers this type on this trigger, whatever the row holds.
///
/// # Errors
///
/// The reason it does not, for the user.
pub fn can_column_offer_trigger(
    automation_type: AutomationType,
    column: &AutomationColumnFacts,
    trigger: AutomationTrigger,
) -> AutomationRunnability {
    can_trigger_run(column, trigger)?;
    if !is_type_offered_on_trigger(automation_type, trigger) {
        let reason = automation_manifest(automation_type).trigger_unavailable_reason;
        return Err(reason
            .unwrap_or(msg!("Not offered on this trigger."))
            .into());
    }
    system_column_enter_refusal(automation_type, column.role, trigger).map_or(Ok(()), Err)
}

/// The role, when the column is one that never starts an agent.
fn system_role(role: Option<SwimlaneRole>) -> Option<SwimlaneRole> {
    role.filter(|role| role.never_auto_spawns())
}

/// To Do or Done, which are column names and stay English.
const fn system_column_label(role: SwimlaneRole) -> &'static str {
    match role {
        SwimlaneRole::Todo => "To Do",
        SwimlaneRole::Done => "Done",
    }
}

/// Why the type does not run as a task enters To Do or Done.
#[must_use]
pub fn system_column_enter_refusal(
    automation_type: AutomationType,
    role: Option<SwimlaneRole>,
    trigger: AutomationTrigger,
) -> Option<Text> {
    if trigger != AutomationTrigger::Enter {
        return None;
    }
    let role = system_role(role)?;
    let columns = automation_manifest(automation_type).system_column_enter;
    let answer = match role {
        SwimlaneRole::Todo => columns.todo,
        SwimlaneRole::Done => columns.done,
    };
    let column = system_column_label(role);
    match answer {
        SystemColumnEnter::Runs => None,
        SystemColumnEnter::NoAgent => {
            Some(text!("No agent runs in {columnName}.", columnName = column))
        }
        SystemColumnEnter::NoWorktree => Some(text!(
            "A task in {columnName} has no worktree to run in.",
            columnName = column
        )),
    }
}

fn system_column_turn_end_refusal(role: Option<SwimlaneRole>) -> Option<Text> {
    let column = system_column_label(system_role(role)?);
    Some(text!(
        "Nothing runs at a turn end in {column}.",
        column = column
    ))
}

/// Why the type never runs in To Do or Done on this trigger.
#[must_use]
pub fn system_column_never_runs(
    automation_type: AutomationType,
    role: Option<SwimlaneRole>,
    trigger: AutomationTrigger,
) -> Option<Text> {
    if trigger == AutomationTrigger::TurnEnd {
        system_column_turn_end_refusal(role)
    } else {
        system_column_enter_refusal(automation_type, role, trigger)
    }
}

/// Whether anything runs on this trigger in the column.
///
/// # Errors
///
/// The reason nothing does, for the user.
pub fn can_trigger_run(
    column: &AutomationColumnFacts,
    trigger: AutomationTrigger,
) -> AutomationRunnability {
    if trigger != AutomationTrigger::TurnEnd {
        return Ok(());
    }
    if let Some(reason) = system_column_turn_end_refusal(column.role) {
        return Err(reason);
    }
    if !column.auto_spawn {
        return Err(msg!("Start an agent here is off, so no agent ends a turn here.").into());
    }
    if column.reports_turn_end == Some(false) {
        return Err(msg!("This column's agent can't report when it finishes a turn.").into());
    }
    Ok(())
}

/// Whether the task's automations run, from its `automations_disabled`.
///
/// # Errors
///
/// The reason they do not, for the user.
pub fn can_task_run_automations(automations_disabled: bool) -> AutomationRunnability {
    if automations_disabled {
        Err(AUTOMATIONS_DISABLED_REASON.into())
    } else {
        Ok(())
    }
}

#[must_use]
pub fn is_type_offered_on_trigger(
    automation_type: AutomationType,
    trigger: AutomationTrigger,
) -> bool {
    automation_manifest(automation_type)
        .triggers
        .is_none_or(|triggers| triggers.contains(&trigger))
}

/// The types a user can add.
pub fn stable_automation_types() -> impl Iterator<Item = AutomationType> {
    AutomationType::ALL
        .iter()
        .copied()
        .filter(|automation_type| {
            automation_manifest(*automation_type).status == AutomationStatus::Stable
        })
}

#[must_use]
pub const fn automation_needs_agent(automation_type: AutomationType) -> bool {
    automation_manifest(automation_type).needs_agent
}

/// Whether a row talks to an agent as the task leaves the column.
#[must_use]
pub fn is_exit_agent_row(
    trigger: Option<AutomationTrigger>,
    automation_type: AutomationType,
) -> bool {
    trigger == Some(AutomationTrigger::Exit) && automation_needs_agent(automation_type)
}

#[must_use]
pub const fn automation_moves_task(automation_type: AutomationType) -> bool {
    automation_manifest(automation_type).ends_group
}

/// The column a row moves the task to. `None` is the next one, or a type that moves nothing.
#[must_use]
pub fn automation_move_target_name(
    automation_type: AutomationType,
    config: &AutomationConfig,
) -> Option<&str> {
    // The original finds the field of the kind `column`. `targetColumn` is the only one.
    let target = config
        .target_column
        .as_deref()
        .filter(|_| automation_moves_task(automation_type));
    js::filled(target.map(js::trim))
}

#[must_use]
pub fn is_retired_action_type(value: &str) -> bool {
    RETIRED_ACTION_TYPES.contains(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::{Map, Value, json};

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    fn text_json(text: FieldText) -> Value {
        match text {
            FieldText::Message(message) => json!({ "id": message.id() }),
            FieldText::Fixed(text) => json!(text),
        }
    }

    /// The field as the original writes it, whose missing keys are missing here too.
    fn field_json(field: &AutomationField) -> Value {
        let message =
            |message: Option<Message>| message.map(|message| json!({ "id": message.id() }));
        let flag = |flag: bool| flag.then_some(json!(true));
        let options: Vec<Value> = field
            .options
            .iter()
            .map(|option| {
                json!([
                    option.value,
                    text_json(option.label),
                    option.icon,
                    option.test_id
                ])
            })
            .collect();
        let entries = [
            ("key", Some(json!(field.key))),
            ("label", message(Some(field.label))),
            ("kind", Some(json!(field.kind))),
            ("escape", Some(json!(field.escape))),
            ("placeholder", field.placeholder.map(text_json)),
            ("options", (!options.is_empty()).then_some(json!(options))),
            ("templateVariables", flag(field.template_variables)),
            ("hint", message(field.hint)),
            ("min", field.min.map(Value::from)),
            ("max", field.max.map(Value::from)),
            (
                "defaultValue",
                field.default_value.map(|value| match value {
                    FieldDefault::Text(text) => json!(text),
                    FieldDefault::Number(number) => {
                        json!(kangentic_shared_types::Number::new(number))
                    }
                }),
            ),
            ("rows", field.rows.map(Value::from)),
            ("unit", message(field.unit)),
            ("hidden", flag(field.hidden)),
            ("optional", flag(field.optional)),
            ("info", message(field.info)),
            (
                "unavailableOn",
                field
                    .unavailable_on
                    .map(|(trigger, reason)| json!([trigger, reason.id()])),
            ),
        ];
        let written: Map<String, Value> = entries
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_owned(), value?)))
            .collect();
        Value::Object(written)
    }

    #[test]
    fn has_the_same_manifest() {
        for case in load(CRATE, "automation-manifest") {
            let types: Vec<Value> = AutomationType::ALL
                .iter()
                .map(|automation_type| {
                    let entry = automation_manifest(*automation_type);
                    let columns = entry.system_column_enter;
                    json!({
                        "type": automation_type,
                        "label": entry.label.id(),
                        "description": entry.description.id(),
                        "icon": entry.icon,
                        "status": entry.status,
                        "needsAgent": entry.needs_agent,
                        "timeoutMs": entry.timeout_ms,
                        "retry": entry.retry_attempts,
                        "triggers": entry.triggers,
                        "triggerUnavailableReason": entry.trigger_unavailable_reason.map(Message::id),
                        "endsGroup": entry.ends_group,
                        "systemColumnEnter": [columns.todo, columns.done],
                        "fields": entry.fields.iter().map(field_json).collect::<Vec<_>>(),
                    })
                })
                .collect();
            case.assert_returns(&types);
        }
    }

    #[test]
    fn has_the_same_constants() {
        for case in load(CRATE, "automation-constants") {
            let triggers: Vec<Value> = AUTOMATION_TRIGGERS
                .iter()
                .map(|trigger| {
                    json!([
                        trigger,
                        automation_trigger_file_key(*trigger),
                        automation_trigger_label(*trigger).id(),
                        automation_trigger_phrase(*trigger).id(),
                    ])
                })
                .collect();
            case.assert_returns(&json!([
                triggers,
                RESERVED_AUTOMATION_KEYS,
                RETIRED_ACTION_TYPES,
                RETIRED_ACTION_TYPES.map(is_retired_action_type),
                [
                    EXIT_GROUP_BUDGET_MS,
                    u64::from(DEFAULT_SCRIPT_TIMEOUT_MINUTES)
                ],
                [
                    USER_MESSAGES_UNREPORTED_REASON.id(),
                    AUTOMATIONS_DISABLED_REASON.id()
                ],
                stable_automation_types().collect::<Vec<_>>(),
            ]));
        }
        assert!(!is_retired_action_type("webhook"));
    }

    #[test]
    fn answers_for_a_task_and_a_row_with_no_trigger() {
        for case in load(CRATE, "task-runs-automations") {
            let answer = can_task_run_automations(case.argument(0));
            case.assert_returns(&answer.err().map(|reason| reason.english()));
        }
        for case in load(CRATE, "exit-agent-row-with-no-trigger") {
            let types = AutomationType::ALL.iter();
            let answers: Vec<_> = types
                .map(|row_type| is_exit_agent_row(None, *row_type))
                .collect();
            case.assert_returns(&answers);
        }
    }

    #[test]
    fn answers_for_every_type_and_trigger() {
        let english = |answer: AutomationRunnability| answer.err().map(|reason| reason.english());
        for case in load(CRATE, "automation-runnability") {
            let trigger: AutomationTrigger = case.argument(0);
            let role: Option<SwimlaneRole> = case.argument(1);
            let column = AutomationColumnFacts {
                auto_spawn: case.argument(2),
                role,
                reports_turn_end: case.argument(3),
                reports_user_messages: case.argument(4),
            };
            let source: Option<TextMatchSource> = case.argument(5);
            let answers: Vec<_> = AutomationType::ALL
                .iter()
                .map(|automation_type| {
                    (
                        english(can_column_run(*automation_type, &column, trigger, source)),
                        english(can_column_offer_trigger(*automation_type, &column, trigger)),
                        system_column_never_runs(*automation_type, role, trigger)
                            .map(|reason| reason.english()),
                        is_exit_agent_row(Some(trigger), *automation_type),
                        automation_moves_task(*automation_type),
                    )
                })
                .collect();
            case.assert_returns(&(english(can_trigger_run(&column, trigger)), answers));
        }
    }

    #[test]
    fn names_the_column_a_row_moves_to() {
        for case in load(CRATE, "automation-move-target") {
            let config: AutomationConfig = case.argument(1);
            case.assert_returns(&automation_move_target_name(case.argument(0), &config));
        }
    }
}
