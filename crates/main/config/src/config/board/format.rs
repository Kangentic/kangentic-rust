//! The format of `kangentic.json`: its versions, and what each version of it holds (`config-helpers.ts`).
//!
//! 0.74.0 writes the lowest version that holds what a board has. So it writes version 1 to this day, and reads
//! the keys of that version, which older builds wrote.

use kangentic_i18n::{Text, Value as Shown, text};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_content::automations::filter::board_filter_uses_modes;
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, automation_trigger_file_key,
};
use kangentic_shared_domain::js::{stringify, trim};
use kangentic_shared_types::BoardServeConfig;
use serde_json::Value;

use super::json::{is_nothing, is_truthy, list, object, string_of, text};
use crate::config::Values;

/// The board's file, which the project's repository has.
pub const TEAM_FILE: &str = "kangentic.json";
/// The file beside it that only this computer has.
pub const LOCAL_FILE: &str = "kangentic.local.json";

/// The newest format this version reads whole.
pub const CURRENT_VERSION: u32 = 6;
const FORMAT_WITHOUT_CONDITION_LINES: u32 = 1;
const FORMAT_WITH_CONDITION_LINES: u32 = 2;
const FORMAT_WITH_FIRST_MESSAGE: u32 = 3;
const FORMAT_WITH_WITHOUT_LISTS: u32 = 4;
pub(crate) const FORMAT_WITH_PROMPTS: u32 = 5;
const FORMAT_WITH_SERVE: u32 = 6;

/// The key of a column's first message, among its automations.
pub(super) const FIRST_MESSAGE_KEY: &str = "firstMessage";

/// The keys of a column's lists of automations.
pub(super) fn trigger_keys() -> impl Iterator<Item = &'static str> {
    AUTOMATION_TRIGGERS
        .iter()
        .map(|trigger| automation_trigger_file_key(*trigger))
}

/// How the project's app is served, or None when the value says neither command nor address.
#[must_use]
pub fn read_serve_config(serve: Option<&Value>) -> Option<BoardServeConfig> {
    let serve = object(serve)?;
    let (command, url) = (
        trim(text(serve.get("command"))?),
        trim(text(serve.get("url"))?),
    );
    (!command.is_empty() && !url.is_empty()).then(|| BoardServeConfig {
        command: command.to_owned(),
        url: url.to_owned(),
    })
}

/// The lowest version that holds these columns, prompts and serve command. An older build refuses a version it
/// does not know, so a file says no higher one than it needs.
#[must_use]
pub fn file_format_version_for(
    columns: &[Value],
    prompts: Option<&Value>,
    serve: Option<&Value>,
) -> u32 {
    if read_serve_config(serve).is_some() {
        return FORMAT_WITH_SERVE;
    }
    if list(prompts).is_some_and(|prompts| !prompts.is_empty()) {
        return FORMAT_WITH_PROMPTS;
    }
    let versions = columns.iter().filter_map(|column| {
        let automations = column.get("automations")?.as_object()?;
        let rows = trigger_keys().filter_map(|key| automations.get(key)?.as_array());
        let rows = rows.flatten().map(row_version);
        rows.chain([first_message_version(automations.get(FIRST_MESSAGE_KEY))])
            .max()
    });
    versions.max().unwrap_or(FORMAT_WITHOUT_CONDITION_LINES)
}

fn first_message_version(first_message: Option<&Value>) -> u32 {
    let has = |key| first_message.is_some_and(|message| message.get(key).is_some());
    if has("filter") || has("condition") {
        FORMAT_WITH_WITHOUT_LISTS
    } else if first_message.is_some() {
        FORMAT_WITH_FIRST_MESSAGE
    } else {
        FORMAT_WITHOUT_CONDITION_LINES
    }
}

fn row_version(row: &Value) -> u32 {
    let filter = row.get("filter");
    if filter.is_some_and(|filter| filter.is_object() && board_filter_uses_modes(filter)) {
        return FORMAT_WITH_WITHOUT_LISTS;
    }
    let condition = row.get("condition");
    let has = |kind| condition.is_some_and(|condition| condition.get(kind).is_some());
    if filter.is_some() || (has("text") && has("agent")) {
        FORMAT_WITH_CONDITION_LINES
    } else {
        FORMAT_WITHOUT_CONDITION_LINES
    }
}

/// Whether a file with this version may hold what this build cannot read. Any version that is no whole number
/// counts as one.
#[must_use]
pub fn is_newer_file_format(version: Option<&Value>) -> bool {
    let is_known = |version: &Value| {
        version
            .as_f64()
            .is_some_and(|version| version.fract() == 0.0 && version <= f64::from(CURRENT_VERSION))
    };
    !is_nothing(version) && !version.is_some_and(is_known)
}

/// A version as a warning names it.
pub(super) fn describe_version(version: Option<&Value>) -> Shown {
    match version {
        // `JSON.stringify(undefined)` is no text.
        None => Shown::Missing,
        Some(version @ (Value::Number(_) | Value::String(_))) => string_of(version).into(),
        Some(version) => stringify(version).into(),
    }
}

/// Why a file of a newer format is not written to.
#[must_use]
pub fn newer_format_reason(version: Option<&Value>) -> Text {
    text!(
        "kangentic.json was saved by a newer version of Kangentic (file format {fileFormat}, this build reads format {readableFormat}). The board shows what this build can read, and board edits are not saved to the file until you update.",
        fileFormat = describe_version(version),
        readableFormat = CURRENT_VERSION,
    )
}

/// Something that only files up to a version have (`LEGACY_FILE_KEYS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LegacyKey {
    FinalLine,
    TextCondition,
    SendCommandType,
    CommandField,
    AutoCommand,
    PermissionStrategy,
    PermissionValue,
    Actions,
    Transitions,
    ShortcutDisplay,
}

impl LegacyKey {
    const fn last_version(self) -> u32 {
        match self {
            Self::FinalLine
            | Self::TextCondition
            | Self::SendCommandType
            | Self::CommandField
            | Self::AutoCommand
            | Self::PermissionStrategy
            | Self::PermissionValue
            | Self::Actions
            | Self::Transitions => 1,
            Self::ShortcutDisplay => 4,
        }
    }

    /// Whether a file of this version may use it (`legacyKeyReadable`). The local file has no version, and may.
    pub fn is_readable(self, version: Option<&Value>) -> bool {
        is_nothing(version)
            || version
                .and_then(Value::as_f64)
                .is_some_and(|version| version <= f64::from(self.last_version()))
    }
}

/// What an old permission mode is called now.
pub(super) fn renamed_permission_mode(mode: Option<&Value>) -> Option<&'static str> {
    match text(mode)? {
        "bypass-permissions" | "dangerously-skip" => Some("bypassPermissions"),
        "manual" => Some("default"),
        _ => None,
    }
}

/// Gives a file's columns the names their permission modes have now (`migrateBoardColumnFields`).
pub(super) fn migrate_board_column_fields(config: &mut Values) {
    let moves_strategy = LegacyKey::PermissionStrategy.is_readable(config.get("version"));
    let renames_values = LegacyKey::PermissionValue.is_readable(config.get("version"));
    let columns = config.get_mut("columns").and_then(Value::as_array_mut);
    for column in columns
        .into_iter()
        .flatten()
        .filter_map(Value::as_object_mut)
    {
        if moves_strategy
            && !is_truthy(column.get("permissionMode"))
            && is_truthy(column.get("permissionStrategy"))
            && let Some(strategy) = column.shift_remove("permissionStrategy")
        {
            column.insert("permissionMode".to_owned(), strategy);
        }
        if renames_values && let Some(mode) = renamed_permission_mode(column.get("permissionMode"))
        {
            column.insert("permissionMode".to_owned(), mode.into());
        }
    }
}

/// `JSON.parse` of a file's text, which may start with a byte order mark.
///
/// # Errors
/// When the text is no JSON. The words are this reader's own, where the original shows its JavaScript engine's.
pub(crate) fn parse_config_json(raw: &str) -> Result<Value, serde_json::Error> {
    parse_json(raw.strip_prefix('\u{feff}').unwrap_or(raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn writes_the_lowest_version_that_holds_the_board() {
        for case in load(CRATE, "board-file-format-version") {
            let columns: Vec<Value> = case.argument(0);
            let (prompts, serve): (Option<Value>, Option<Value>) =
                (case.argument(1), case.argument(2));
            case.assert_returns(&(
                file_format_version_for(&columns, prompts.as_ref(), serve.as_ref()),
                read_serve_config(serve.as_ref()),
            ));
        }
    }

    #[test]
    fn knows_a_version_it_cannot_read() {
        let keys = [
            LegacyKey::FinalLine,
            LegacyKey::TextCondition,
            LegacyKey::SendCommandType,
            LegacyKey::CommandField,
            LegacyKey::AutoCommand,
            LegacyKey::PermissionStrategy,
            LegacyKey::PermissionValue,
            LegacyKey::Actions,
            LegacyKey::Transitions,
            LegacyKey::ShortcutDisplay,
        ];
        for case in load(CRATE, "board-file-version") {
            let config: Values = case.argument(0);
            let version = config.get("version");
            case.assert_returns(&(
                is_newer_file_format(version),
                newer_format_reason(version).english(),
                keys.map(|key| key.is_readable(version)),
            ));
        }
    }

    #[test]
    fn renames_old_permission_modes() {
        for case in load(CRATE, "board-migrate-columns") {
            let mut config: Values = case.argument(0);
            migrate_board_column_fields(&mut config);
            case.assert_returns(&config);
        }
    }

    #[test]
    fn a_byte_order_mark_is_no_part_of_the_file() {
        assert_eq!(
            parse_config_json("\u{feff}{\"a\": 1}").ok(),
            Some(json!({ "a": 1 }))
        );
        assert!(parse_config_json("\u{feff}\u{feff}{}").is_err());
    }
}
