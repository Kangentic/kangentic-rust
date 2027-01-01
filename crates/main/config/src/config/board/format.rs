//! The format of `kangentic.json`: its versions, and what each version of it holds (`config-helpers.ts`).
//!
//! The app writes the lowest version that holds what a board has. So it writes version 1 to this day, and reads
//! the keys of that version, which older builds wrote. Version 7 is the first with more than one board: the top
//! level is the home board then, `board` says which one that is, and `boards` has the others.

use kangentic_i18n::{Text, Value as Shown, text};
use kangentic_protocol::wire::json_value::parse_json;
use kangentic_shared_content::automations::filter::board_filter_uses_modes;
use kangentic_shared_content::automations::manifest::{
    AUTOMATION_TRIGGERS, automation_trigger_file_key,
};
use kangentic_shared_domain::js::{stringify, trim};
use kangentic_shared_types::BoardServeConfig;
use serde_json::Value;

use super::json::{is_nothing, is_truthy, list, object, objects, string_of, text};
use crate::config::Values;

/// The board's file, which the project's repository has.
pub const TEAM_FILE: &str = "kangentic.json";
/// The file beside it that only this computer has.
pub const LOCAL_FILE: &str = "kangentic.local.json";

/// The newest format this version reads whole.
pub const CURRENT_VERSION: u32 = 7;
const FORMAT_WITHOUT_CONDITION_LINES: u32 = 1;
const FORMAT_WITH_CONDITION_LINES: u32 = 2;
const FORMAT_WITH_FIRST_MESSAGE: u32 = 3;
const FORMAT_WITH_WITHOUT_LISTS: u32 = 4;
pub(crate) const FORMAT_WITH_PROMPTS: u32 = 5;
const FORMAT_WITH_SERVE: u32 = 6;
const FORMAT_WITH_BOARDS: u32 = 7;

/// The key of a column's first message, among its automations.
pub(super) const FIRST_MESSAGE_KEY: &str = "firstMessage";

/// The boards of the file that are not the home board.
pub(super) fn other_board_sections(config: &Values) -> impl Iterator<Item = &Values> {
    objects(config.get("boards"))
}

/// Whether the file lists the project's boards. An empty list does too: it says that there are no others.
pub(super) fn file_names_boards(config: Option<&Values>) -> bool {
    config.is_some_and(|config| list(config.get("boards")).is_some())
}

/// The columns of every board in the file, those of the home board first.
pub(super) fn all_file_columns(config: &Values) -> impl Iterator<Item = &Values> {
    let others = other_board_sections(config).flat_map(|section| objects(section.get("columns")));
    objects(config.get("columns")).chain(others)
}

/// The list of columns of every board in the file, to change it.
pub(super) fn column_lists_mut(config: &mut Values) -> impl Iterator<Item = &mut Vec<Value>> {
    config.iter_mut().flat_map(|(key, value)| {
        let lists: Vec<&mut Value> = match key.as_str() {
            "columns" => vec![value],
            "boards" => {
                let sections = value.as_array_mut().into_iter().flatten();
                sections
                    .filter_map(|section| section.get_mut("columns"))
                    .collect()
            }
            _ => Vec::new(),
        };
        lists.into_iter().filter_map(Value::as_array_mut)
    })
}

/// Whether the file has columns, or something in their place. One that only a setting made has none.
pub(super) fn carries_columns(config: &Values) -> bool {
    let columns = config.get("columns");
    !is_nothing(columns) && list(columns).is_none_or(|columns| !columns.is_empty())
}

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

/// The lowest version that holds these columns, prompts, serve command and other boards. An older build refuses a
/// version it does not know, so a file says no higher one than it needs.
#[must_use]
pub fn file_format_version_for(
    columns: &[Value],
    prompts: Option<&Value>,
    serve: Option<&Value>,
    boards: Option<&Value>,
) -> u32 {
    if list(boards).is_some() {
        return FORMAT_WITH_BOARDS;
    }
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
    let columns = column_lists_mut(config).flatten();
    for column in columns.filter_map(Value::as_object_mut) {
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
    use crate::config::board::tests::recorded;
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
                file_format_version_for(&columns, prompts.as_ref(), serve.as_ref(), None),
                read_serve_config(serve.as_ref()),
            ));
        }
        for case in load(CRATE, "newer/board-file-format-version") {
            let boards: Option<Value> = case.argument(0);
            case.assert_returns(&file_format_version_for(&[], None, None, boards.as_ref()));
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
        for case in load(CRATE, "newer/board-file-version") {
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
        for case in recorded("board-migrate-columns") {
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
