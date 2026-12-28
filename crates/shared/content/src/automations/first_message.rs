//! `src/shared/automations/first-message.ts`: the message a task's first agent in a column opens on.
//!
//! The original's `DEFAULT_FIRST_MESSAGE` is `DEFAULT_SPAWN_PROMPT_TEMPLATE` of `task-template-vars.ts`, which
//! another crate ports. So a function here takes it as `default_message`.

use kangentic_shared_types::{
    AutomationTaskFilter, BoardFirstMessageConfig, OrUnknown, Swimlane, SwimlaneRole,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::automations::filter::{
    PriorityLevelName, normalize_task_filter, task_filter_from_board, task_filter_to_board,
};
use crate::js;

/// The four fields of a column that hold its first message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FirstMessageFields {
    pub first_message_enabled: bool,
    /// `None` for the default message.
    pub first_message: Option<String>,
    pub first_message_filter: Option<AutomationTaskFilter>,
    pub first_message_condition: Option<String>,
}

impl Default for FirstMessageFields {
    fn default() -> Self {
        Self {
            first_message_enabled: true,
            first_message: None,
            first_message_filter: None,
            first_message_condition: None,
        }
    }
}

impl From<&Swimlane> for FirstMessageFields {
    fn from(column: &Swimlane) -> Self {
        Self {
            first_message_enabled: column.first_message_enabled,
            first_message: column.first_message.clone(),
            first_message_filter: column.first_message_filter.clone(),
            first_message_condition: column.first_message_condition.clone(),
        }
    }
}

/// What has to hold before the message is sent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FirstMessageGuard {
    pub filter: Option<AutomationTaskFilter>,
    pub condition: Option<String>,
}

#[must_use]
pub fn normalize_first_message_condition(condition: Option<&str>) -> Option<&str> {
    js::filled(condition.map(js::trim))
}

/// The column's Condition for its first message, or `None` when it has none.
#[must_use]
pub fn first_message_guard_for(column: &FirstMessageFields) -> Option<FirstMessageGuard> {
    let filter = normalize_task_filter(column.first_message_filter.as_ref());
    let condition = normalize_first_message_condition(column.first_message_condition.as_deref());
    (filter.is_some() || condition.is_some()).then(|| FirstMessageGuard {
        filter,
        condition: condition.map(str::to_owned),
    })
}

/// The message as it was written, or `None` when it is blank or the default.
#[must_use]
pub fn normalize_first_message<'message>(
    message: Option<&'message str>,
    default_message: &str,
) -> Option<&'message str> {
    message.filter(|message| !["", default_message].contains(&js::trim(message)))
}

/// What the column's first agent opens on, or `None` when the message is off.
#[must_use]
pub fn first_message_template_for<'column>(
    column: &'column FirstMessageFields,
    default_message: &'column str,
) -> Option<&'column str> {
    column.first_message_enabled.then(|| {
        normalize_first_message(column.first_message.as_deref(), default_message)
            .unwrap_or(default_message)
    })
}

#[must_use]
pub fn is_first_message_reworded(message: Option<&str>, default_message: &str) -> bool {
    normalize_first_message(message, default_message).is_some()
}

/// The first message as `kangentic.json` has it, holding only what differs from the default. To Do and Done
/// have none.
#[must_use]
pub fn serialize_first_message<Level: PriorityLevelName>(
    role: Option<&OrUnknown<SwimlaneRole>>,
    column: &FirstMessageFields,
    priority_levels: &[Level],
    default_message: &str,
) -> Option<BoardFirstMessageConfig> {
    if role.and_then(OrUnknown::known).is_some() {
        return None;
    }
    let config = BoardFirstMessageConfig {
        enabled: (!column.first_message_enabled).then_some(false),
        message: normalize_first_message(column.first_message.as_deref(), default_message)
            .map(str::to_owned),
        filter: task_filter_to_board(column.first_message_filter.as_ref(), priority_levels)
            .map(Into::into),
        condition: normalize_first_message_condition(column.first_message_condition.as_deref())
            .map(str::to_owned),
    };
    (config != BoardFirstMessageConfig::default()).then_some(config)
}

/// Why the Condition in the file could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FirstMessageConditionProblem {
    FilterShape,
    UnknownPriorities { priorities: Vec<String> },
    ConditionNotText,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FirstMessageConfigRead {
    pub fields: FirstMessageFields,
    pub condition_problem: Option<FirstMessageConditionProblem>,
}

/// Reads the first message out of a column's `automations` in `kangentic.json`, whatever that holds.
#[must_use]
pub fn read_first_message_config<Level: PriorityLevelName>(
    automations: Option<&Value>,
    priority_levels: &[Level],
    default_message: &str,
) -> FirstMessageConfigRead {
    // `get` with a text finds nothing in a list, a text or a missing value, as the original's checks do.
    let config = automations.and_then(|automations| automations.get("firstMessage"));
    let field = |key: &str| config.and_then(|config| config.get(key));
    let text = |key: &str| field(key).and_then(Value::as_str);

    let filter = task_filter_from_board(field("filter"), priority_levels);
    let condition_problem = if filter.malformed {
        Some(FirstMessageConditionProblem::FilterShape)
    } else if !filter.unknown_priorities.is_empty() {
        Some(FirstMessageConditionProblem::UnknownPriorities {
            priorities: filter.unknown_priorities,
        })
    } else if field("condition").is_some_and(|condition| !condition.is_string()) {
        Some(FirstMessageConditionProblem::ConditionNotText)
    } else {
        None
    };
    FirstMessageConfigRead {
        fields: FirstMessageFields {
            first_message_enabled: field("enabled") != Some(&Value::Bool(false)),
            first_message: normalize_first_message(text("message"), default_message)
                .map(str::to_owned),
            first_message_filter: filter.filter,
            first_message_condition: normalize_first_message_condition(text("condition"))
                .map(str::to_owned),
        },
        condition_problem,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use kangentic_shared_types::DEFAULT_PRIORITY_CONFIG;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    /// `DEFAULT_FIRST_MESSAGE`, from its recording.
    fn default_message() -> String {
        let [case] = &load(CRATE, "default-first-message")[..] else {
            panic!("one case");
        };
        case.argument(0)
    }

    #[test]
    fn reads_the_columns_message() {
        let default = default_message();
        for case in load(CRATE, "first-message-of-column") {
            let role: Option<OrUnknown<SwimlaneRole>> = case.argument(0);
            let column: FirstMessageFields = case.argument(1);
            case.assert_returns(&(
                first_message_template_for(&column, &default),
                is_first_message_reworded(column.first_message.as_deref(), &default),
                first_message_guard_for(&column),
                serialize_first_message(role.as_ref(), &column, &DEFAULT_PRIORITY_CONFIG, &default),
            ));
        }
    }

    #[test]
    fn reads_the_file() {
        let default = default_message();
        for case in load(CRATE, "read-first-message-config") {
            let read = read_first_message_config(
                Some(&case.argument::<Value>(0)),
                &DEFAULT_PRIORITY_CONFIG,
                &default,
            );
            case.assert_returns(&read);
        }
        let missing = read_first_message_config(None, &DEFAULT_PRIORITY_CONFIG, &default);
        assert_eq!(missing.fields, FirstMessageFields::default());
        assert_eq!(missing.condition_problem, None);
    }
}
