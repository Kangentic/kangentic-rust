//! The Board Profiles: `profile-commands.ts`.
//!
//! A profile is kept as the JSON it is, because people edit the board's file by hand, and a change to one
//! setting keeps everything else in it.

use indexmap::IndexMap;
use kangentic_shared_domain::js::{in_property_order, trim};
use kangentic_shared_domain::project_boards::board_name_of;
use kangentic_shared_types::{BoardProfile, Swimlane};
use serde_json::{Map, Value, json};

use crate::board_resolver::{BoardsRead, board_to_change, boards_to_read};
use crate::columns::column_enums::{enum_words, parse_enum_param};
use crate::columns::column_resolver::list_active_swimlanes;
use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{entries, is_truthy, rewritten, to_text};
use crate::params::Params;
use crate::response::CommandResponse;

/// A profile, or a part of one, as JSON.
pub type Values = Map<String, Value>;

/// Settings that were part of a profile once, and what to do instead.
const RETIRED_ENTRY_FIELDS: [(&str, &str); 2] = [
    (
        "autoCommand",
        "A column's message is an automation now, and automations are shared by every profile. Set it with kangentic_set_automations on that column instead.",
    ),
    (
        "autoCommandMode",
        "Set the send_message automation's \"mode\" field with kangentic_set_automations instead.",
    ),
];

const ENTRY_FIELDS: [&str; 9] = [
    "agentOverride",
    "modelOverride",
    "effortOverride",
    "permissionMode",
    "autoSpawn",
    "handoffContext",
    "sessionTarget",
    "sessionSpawnStrategy",
    "planExitTarget",
];

fn matching<'a, T>(
    profiles: &'a [T],
    id_and_name: impl Fn(&T) -> (&str, &str),
    selector: &str,
) -> Option<&'a T> {
    let selector = trim(selector);
    let by_id = profiles
        .iter()
        .find(|profile| id_and_name(profile).0 == selector);
    by_id.or_else(|| {
        let name = selector.to_lowercase();
        profiles
            .iter()
            .find(|profile| trim(id_and_name(profile).1).to_lowercase() == name)
    })
}

/// `findProfile`: by its id, or by its name whatever the case of its letters.
#[must_use]
pub fn find_profile<'a>(profiles: &'a [BoardProfile], selector: &str) -> Option<&'a BoardProfile> {
    matching(profiles, |profile| (&profile.id, &profile.name), selector)
}

fn text<'a>(profile: &'a Values, name: &str) -> &'a str {
    profile
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn find<'a>(profiles: &'a [Values], selector: &str) -> Option<&'a Values> {
    matching(
        profiles,
        |profile| (text(profile, "id"), text(profile, "name")),
        selector,
    )
}

fn names_of(profiles: &[Values], when_none: &str) -> String {
    let names: Vec<&str> = profiles
        .iter()
        .map(|profile| text(profile, "name"))
        .collect();
    let names = names.join(", ");
    if names.is_empty() {
        when_none.to_owned()
    } else {
        names
    }
}

/// `resolveProfileSelector`: the id of the profile.
pub(crate) fn resolve_profile_selector(context: &CommandContext, selector: &str) -> Result<String> {
    let profiles = context.app.settings.board_profiles();
    match find(&profiles, selector) {
        Some(profile) => Ok(text(profile, "id").to_owned()),
        None => decline(format!(
            "No Board Profile matches \"{selector}\". This board's profiles: {}. Omit `profile` to use Default (every column uses its own settings).",
            names_of(&profiles, "(none defined)")
        )),
    }
}

/// The columns that a call about a profile can name. A profile covers every board of the project, so with several boards
/// and none named, a column reads as "Bugfix > Review".
struct ProfileColumns {
    read: BoardsRead,
    columns: Vec<Swimlane>,
}

impl ProfileColumns {
    fn of_call(params: Params<'_>, context: &CommandContext) -> Result<Self> {
        let read = boards_to_read(params, context)?;
        let mut columns = list_active_swimlanes(&context.swimlanes(&*context.database()?))?;
        columns.retain(|column| read.covers(&column.id));
        Ok(Self { read, columns })
    }

    /// The same for a call that saves something.
    fn to_change(params: Params<'_>, context: &CommandContext) -> Result<Self> {
        Self::of_call(params, context).map_err(|error| match error {
            CommandError::Declined(refusal) => {
                CommandError::declined(format!("{refusal} Nothing was saved."))
            }
            other => other,
        })
    }

    fn label(&self, column: &Swimlane) -> String {
        self.read.column_label(&column.id, &column.name)
    }

    /// The column an entry names: as a list shows it, or by its own name when only one board has it.
    fn of_entry(&self, column_name: &str, context: &CommandContext) -> Result<&Swimlane> {
        let wanted = trim(column_name).to_lowercase();
        let is_wanted = |name: &str| trim(name).to_lowercase() == wanted;
        let mut columns = self.columns.iter();
        if let Some(labeled) = columns.find(|column| is_wanted(&self.label(column))) {
            return Ok(labeled);
        }
        let named: Vec<&Swimlane> = self
            .columns
            .iter()
            .filter(|column| is_wanted(&column.name))
            .collect();
        match named.as_slice() {
            [only] => return Ok(only),
            [] => {
                return decline(format!(
                    "Unknown column \"{column_name}\". This board's columns are: {}. Profile entries are keyed by column name; nothing was saved.",
                    self.read.labels_of(&self.columns)
                ));
            }
            _ => {}
        }
        let own = board_to_change(None, context, "Nothing was saved.");
        let own = own.map_err(|error| match error {
            CommandError::Declined(refusal) => CommandError::declined(format!(
                "Several boards have a \"{column_name}\" column. {refusal}"
            )),
            other => other,
        })?;
        let mut on_own = named.iter();
        if let Some(column) = on_own.find(|column| column.board_id == own.board.id) {
            return Ok(column);
        }
        let choices: Vec<String> = named
            .iter()
            .map(|column| format!("\"{}\"", self.label(column)))
            .collect();
        decline(format!(
            "Several boards have a \"{column_name}\" column, and the \"{}\" board has none. Name the one you mean: {}. Nothing was saved.",
            board_name_of(&own.board),
            choices.join(", ")
        ))
    }
}

/// The settings an agent keys by a column's name, keyed by its id.
fn translate_columns_to_ids(
    raw_columns: &Values,
    named: &ProfileColumns,
    context: &CommandContext,
) -> Result<Values> {
    let mut columns = Map::new();
    for (column_name, raw_entry) in in_property_order(raw_columns) {
        let column = named.of_entry(column_name, context)?;
        if raw_entry.is_null() {
            return Err(type_error("Cannot convert undefined or null to object"));
        }
        for (retired, guidance) in RETIRED_ENTRY_FIELDS {
            if raw_entry.get(retired).is_some() {
                return decline(format!(
                    "\"{retired}\" on column \"{column_name}\" is no longer a profile setting. {guidance} Nothing was saved; re-send this call without that key."
                ));
            }
        }
        let mut entry = Map::new();
        for field in ENTRY_FIELDS {
            let Some(value) = raw_entry.get(field) else {
                continue;
            };
            if let Some(words) = enum_words(field)
                && !value.is_null()
                && let Err(error) = parse_enum_param(Some(value), words, field)
            {
                return decline(format!(
                    "Column \"{column_name}\": {error} Nothing was saved."
                ));
            }
            entry.insert(field.to_owned(), value.clone());
        }
        if !entry.is_empty() {
            columns.insert(column.id.clone(), Value::Object(entry));
        }
    }
    Ok(columns)
}

/// JavaScript's own error, which ends the original's command before anything is saved.
fn type_error(message: &str) -> CommandError {
    CommandError::App(message.into())
}

/// `profile.columns ?? {}`
fn columns_of(profile: &Values) -> Value {
    let columns = profile.get("columns").filter(|columns| !columns.is_null());
    columns.cloned().unwrap_or_else(|| json!({}))
}

/// The profile with its settings keyed by the name of each column that is still there.
fn render_profile(profile: &Values, name_by_id: &IndexMap<String, String>) -> Value {
    let mut columns = Map::new();
    for (id, entry) in entries(&columns_of(profile)) {
        if let Some(name) = name_by_id.get(&id).filter(|name| !name.is_empty()) {
            columns.insert(name.clone(), entry);
        }
    }
    let mut rendered = Map::new();
    rendered.insert("id".to_owned(), json!(text(profile, "id")));
    rendered.insert("name".to_owned(), json!(text(profile, "name")));
    if let Some(description) = profile.get("description").filter(|text| is_truthy(text)) {
        rendered.insert("description".to_owned(), description.clone());
    }
    rendered.insert("columns".to_owned(), Value::Object(columns));
    Value::Object(rendered)
}

/// `list_board_profiles`
pub(crate) fn list_board_profiles(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let named = ProfileColumns::of_call(params, context)?;
    let name_by_id = named
        .columns
        .iter()
        .map(|column| (column.id.clone(), named.label(column)))
        .collect();
    let profiles = context.app.settings.board_profiles();
    let rendered = profiles
        .iter()
        .map(|profile| render_profile(profile, &name_by_id));
    Ok(CommandResponse::data(rendered.collect()))
}

/// `String(value ?? '').trim()`
fn selector_of(params: Params<'_>, name: &str) -> String {
    let given = params.value(name);
    given.map_or_else(String::new, |value| trim(&to_text(Some(value))).to_owned())
}

fn name_taken<T>(name: &str) -> Result<T> {
    decline(format!(
        "A profile named \"{name}\" already exists on this board. Profile names must be unique."
    ))
}

/// `create_board_profile`
pub(crate) fn create_board_profile(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let name = selector_of(params, "name");
    if name.is_empty() {
        return decline("Profile name is required.");
    }
    let settings = &context.app.settings;
    let mut profiles = settings.board_profiles();
    if find(&profiles, &name).is_some() {
        return name_taken(&name);
    }
    let raw_columns = params.value("columns").map(entries).unwrap_or_default();
    let named = ProfileColumns::to_change(params, context)?;
    let columns = translate_columns_to_ids(&raw_columns, &named, context)?;
    let mut created = Map::new();
    // The board's settings give it an id.
    created.insert("id".to_owned(), json!(""));
    created.insert("name".to_owned(), json!(name));
    // The original keeps what it was given, whatever its type.
    if let Some(description) = params.given("description").filter(|text| is_truthy(text)) {
        created.insert("description".to_owned(), rewritten(description));
    }
    created.insert("columns".to_owned(), Value::Object(columns));
    profiles.push(created);
    settings.set_board_profiles(profiles)?;
    let saved = settings.board_profiles();
    let id = find(&saved, &name).map(|profile| text(profile, "id"));
    let names: Vec<&String> = raw_columns.keys().collect();
    Ok(CommandResponse::told(
        format!("Created profile \"{name}\"."),
        json!({ "id": id, "name": name, "columns": names }),
    ))
}

/// The profile the arguments name, among all of them.
fn target_of(params: Params<'_>, context: &CommandContext) -> Result<(Vec<Values>, Values)> {
    let selector = selector_of(params, "profile");
    if selector.is_empty() {
        return decline("A profile name or id is required.");
    }
    let profiles = context.app.settings.board_profiles();
    let Some(target) = find(&profiles, &selector).cloned() else {
        return decline(format!(
            "No profile matches \"{selector}\". This board's profiles: {}.",
            names_of(&profiles, "(none)")
        ));
    };
    Ok((profiles, target))
}

/// `update_board_profile`
pub(crate) fn update_board_profile(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let (mut profiles, target) = target_of(params, context)?;
    let id = text(&target, "id");
    let new_name = match params.value("name") {
        None => None,
        Some(Value::String(name)) => Some(trim(name)),
        Some(_) => return Err(type_error("newName.trim is not a function")),
    };
    if let Some(new_name) = new_name {
        if new_name.is_empty() {
            return decline("Profile name cannot be empty.");
        }
        if find(&profiles, new_name).is_some_and(|other| text(other, "id") != id) {
            return name_taken(new_name);
        }
    }
    let mut columns = columns_of(&target);
    if let Some(raw_columns) = params.given("columns").filter(|columns| is_truthy(columns)) {
        let named = ProfileColumns::to_change(params, context)?;
        let translated = translate_columns_to_ids(&entries(raw_columns), &named, context)?;
        let mut kept = entries(&columns);
        if params.given("replaceColumns") == Some(&Value::Bool(true)) {
            // A board that is named with it loses its own entries, and every other board keeps its.
            let read = &named.read;
            kept.retain(|column_id, _| read.is_one_of_several() && !read.covers(column_id));
        }
        kept.extend(translated);
        columns = Value::Object(kept);
    }
    let mut updated = target.clone();
    if let Some(new_name) = new_name {
        updated.insert("name".to_owned(), json!(new_name));
    }
    if let Some(description) = params.given("description") {
        updated.insert("description".to_owned(), rewritten(description));
    }
    if !updated.get("description").is_some_and(is_truthy) {
        updated.shift_remove("description");
    }
    updated.insert("columns".to_owned(), columns);
    for profile in &mut profiles {
        if text(profile, "id") == id {
            profile.clone_from(&updated);
        }
    }
    context.app.settings.set_board_profiles(profiles)?;
    let name = text(&updated, "name");
    Ok(CommandResponse::told(
        format!("Updated profile \"{name}\"."),
        json!({ "id": id, "name": name }),
    ))
}

/// `delete_board_profile`
pub(crate) fn delete_board_profile(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let (mut profiles, target) = target_of(params, context)?;
    let (id, name) = (text(&target, "id"), text(&target, "name"));
    profiles.retain(|profile| text(profile, "id") != id);
    context.app.settings.set_board_profiles(profiles)?;
    let database = context.database()?;
    let riding: i64 = database
        .query_row(
            "SELECT COUNT(*) as count FROM tasks WHERE profile_id = ?",
            [id],
            |row| row.get(0),
        )
        .map_err(CommandError::from)?;
    let message = if riding > 0 {
        format!(
            "Deleted profile \"{name}\". {riding} task(s) referenced it and now run each column's own settings."
        )
    } else {
        format!("Deleted profile \"{name}\".")
    };
    Ok(CommandResponse::told(
        message,
        json!({ "id": id, "name": name, "tasksAffected": riding }),
    ))
}
