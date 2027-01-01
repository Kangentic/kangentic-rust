//! The prompts a project has saved: `prompt-commands.ts`.

use kangentic_agent_launch::board_prompts::{
    ICON_NAME_MAX_CHARS, closest_icon_names, is_known_icon_name,
};
use kangentic_i18n::Locale;
use kangentic_shared_content::board::prompts::{
    BOARD_PROMPT_MESSAGE_MAX_CHARS, BOARD_PROMPT_NAME_MAX_CHARS, BoardPrompt,
    DEFAULT_BOARD_PROMPT_ICON, board_prompt_name_key, resolve_board_prompts,
};
use kangentic_shared_domain::js::{length, stringify_pretty, trim};
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptInput, BoardPromptScope, Number,
};
use serde_json::{Value, json};

use crate::context::CommandContext;
use crate::error::{CommandError, Result, decline};
use crate::js::{count, number_of, to_text};
use crate::params::Params;
use crate::response::CommandResponse;

const LIST_HINT: &str = "Call kangentic_list_prompts to see this project's prompts.";
/// `closestIconNames`' own limit.
const CLOSEST_ICONS: usize = 5;

fn find_prompt<'a>(prompts: &'a [BoardPrompt], selector: &str) -> Option<&'a BoardPrompt> {
    let key = board_prompt_name_key(selector);
    let by_id = prompts.iter().find(|prompt| prompt.id == trim(selector));
    by_id.or_else(|| {
        prompts
            .iter()
            .find(|prompt| board_prompt_name_key(&prompt.name) == key)
    })
}

/// `checkIcon`
fn checked_icon(icon: Option<&Value>) -> Result<Option<String>> {
    let Some(icon) = icon.filter(|icon| **icon != "") else {
        return Ok(None);
    };
    let text = to_text(Some(icon));
    let name = trim(&text);
    if is_known_icon_name(name) {
        return Ok(Some(name.to_owned()));
    }
    if length(name) > ICON_NAME_MAX_CHARS {
        return decline(format!(
            "An icon name is at most {ICON_NAME_MAX_CHARS} characters. Use a kebab-case name from lucide.dev/icons, or omit icon for the default."
        ));
    }
    let closest = closest_icon_names(name, CLOSEST_ICONS).into_iter();
    let closest: Vec<String> = closest.map(|name| format!("\"{name}\"")).collect();
    decline(format!(
        "\"{name}\" is not a Lucide icon name. Closest names: {}. Use a kebab-case name from lucide.dev/icons, or omit icon for the default.",
        closest.join(", ")
    ))
}

/// `checkPosition`
fn checked_position(position: Option<&Value>) -> Result<Option<Number>> {
    let Some(position) = position else {
        return Ok(None);
    };
    let whole = |number: &f64| number.is_finite() && number.fract() == 0.0 && *number >= 1.0;
    match number_of(position).filter(whole) {
        Some(number) => Ok(Some(Number::new(number))),
        None => decline(
            "position is the prompt's 1-based place in the menu: 1 is first. Omit it to put a new prompt last.",
        ),
    }
}

/// `checkScope`
fn checked_scope(scope: Option<&Value>) -> Result<Option<BoardPromptScope>> {
    match scope {
        None => Ok(None),
        Some(Value::String(scope)) if scope.is_empty() => Ok(None),
        Some(Value::String(scope)) if scope == "team" => Ok(Some(BoardPromptScope::Team)),
        Some(Value::String(scope)) if scope == "personal" => Ok(Some(BoardPromptScope::Personal)),
        Some(_) => decline(
            "scope is \"team\" (saved in kangentic.json, shared through git) or \"personal\" (saved in kangentic.local.json on this computer).",
        ),
    }
}

/// The message, with one kind of line end.
fn message_of(params: Params<'_>) -> Option<String> {
    let message = params.text("message")?;
    Some(message.replace("\r\n", "\n").replace('\r', "\n"))
}

fn listed_prompts(context: &CommandContext) -> Result<Vec<BoardPrompt>> {
    Ok(resolve_board_prompts(
        &context.app.prompts.files()?,
        Locale::En,
    ))
}

/// Makes a change. The prompts as they are then.
fn save(context: &CommandContext, change: BoardPromptChange) -> Result<Vec<BoardPrompt>> {
    let before = listed_prompts(context)?;
    let result = match context.app.prompts.apply(change) {
        Err(CommandError::Refused(message)) => {
            return decline(format!("The prompt could not be saved: {message}"));
        }
        result => result?,
    };
    match result {
        BoardPromptChangeResult::Ok { files, .. } => Ok(resolve_board_prompts(&files, Locale::En)),
        BoardPromptChangeResult::Invalid { .. } => decline(format!(
            "A prompt needs a name of 1 to {BOARD_PROMPT_NAME_MAX_CHARS} characters and a message of 1 to {BOARD_PROMPT_MESSAGE_MAX_CHARS} characters, with no control characters other than newlines and tabs."
        )),
        BoardPromptChangeResult::DuplicateName { existing_id, .. } => {
            let existing = before.iter().find(|prompt| prompt.id == existing_id);
            decline(format!(
                "A prompt named \"{}\" already exists (id {existing_id}). Change it with kangentic_update_prompt, or pick another name.",
                existing.map_or("", |prompt| &prompt.name)
            ))
        }
        BoardPromptChangeResult::Stale { .. } => decline(format!(
            "That prompt is no longer saved in this project. {LIST_HINT}"
        )),
    }
}

/// Where a prompt is in the menu, counted from 1, and the file it is in.
fn place_and_scope(prompts: &[BoardPrompt], id: &str) -> (usize, String) {
    match prompts.iter().position(|prompt| prompt.id == id) {
        Some(index) => (index + 1, prompts[index].tag.to_string()),
        None => (0, "team".to_owned()),
    }
}

/// `list_prompts`
pub(crate) fn list_prompts(context: &CommandContext) -> Result<CommandResponse> {
    let prompts = listed_prompts(context)?;
    let listed: Value = prompts
        .iter()
        .enumerate()
        .map(|(index, prompt)| {
            json!({
                "position": count(index + 1),
                "id": prompt.id,
                "name": prompt.name,
                "icon": prompt.icon,
                "scope": prompt.tag,
                "message": prompt.body,
            })
        })
        .collect();
    Ok(CommandResponse::told(stringify_pretty(&listed), listed))
}

/// `create_prompt`
pub(crate) fn create_prompt(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let icon = checked_icon(params.value("icon"))?;
    let position = checked_position(params.value("position"))?;
    let scope = checked_scope(params.value("scope"))?;
    let prompt = BoardPromptInput {
        id: context.app.stamps.new_id(),
        name: params
            .value("name")
            .map_or_else(String::new, |name| to_text(Some(name))),
        body: message_of(params).unwrap_or_default(),
        icon: icon.unwrap_or_else(|| DEFAULT_BOARD_PROMPT_ICON.to_owned()),
    };
    let prompts = save(
        context,
        BoardPromptChange::Create {
            prompt: prompt.clone(),
            scope: scope.unwrap_or(BoardPromptScope::Team),
            position,
        },
    )?;
    let (place, scope) = place_and_scope(&prompts, &prompt.id);
    let (id, name) = (&prompt.id, trim(&prompt.name));
    Ok(CommandResponse::told(
        format!(
            "Saved {scope} prompt \"{name}\" (id {id}) at position {place} of {} in the Prompts menu.",
            prompts.len()
        ),
        json!({ "id": id, "name": name, "icon": prompt.icon, "position": place, "scope": scope }),
    ))
}

/// The prompt the arguments name. `purpose` is what for.
fn target_of(params: Params<'_>, context: &CommandContext, purpose: &str) -> Result<BoardPrompt> {
    let prompts = listed_prompts(context)?;
    let selector = params
        .value("prompt")
        .map_or_else(String::new, |value| to_text(Some(value)));
    let selector = trim(&selector);
    if selector.is_empty() {
        return decline(format!(
            "Name the prompt to {purpose}, by name or id. {LIST_HINT}"
        ));
    }
    if let Some(target) = find_prompt(&prompts, selector) {
        return Ok(target.clone());
    }
    let names: Vec<String> = prompts
        .iter()
        .map(|prompt| format!("\"{}\"", prompt.name))
        .collect();
    let names = if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    };
    decline(format!(
        "No prompt matches \"{selector}\". This project's prompts: {names}."
    ))
}

/// `update_prompt`
pub(crate) fn update_prompt(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let target = target_of(params, context, "change")?;
    let icon = checked_icon(params.value("icon"))?;
    let position = checked_position(params.value("position"))?;
    let scope = checked_scope(params.value("scope"))?;
    let name = params.text("name");
    let body = message_of(params);
    if name.is_none() && body.is_none() && icon.is_none() && position.is_none() && scope.is_none() {
        return decline(
            "Provide at least one of name, message, icon, position or scope to change.",
        );
    }
    let updated = BoardPromptInput {
        id: target.id,
        name: name.map_or(target.name, str::to_owned),
        body: body.unwrap_or(target.body),
        icon: icon.unwrap_or(target.icon),
    };
    let prompts = save(
        context,
        BoardPromptChange::Update {
            prompt: updated.clone(),
            scope,
            position,
        },
    )?;
    let (place, scope) = place_and_scope(&prompts, &updated.id);
    let (id, name) = (&updated.id, trim(&updated.name));
    Ok(CommandResponse::told(
        format!(
            "Updated prompt \"{name}\" (id {id}), now {scope}, position {place} of {}.",
            prompts.len()
        ),
        json!({ "id": id, "name": name, "icon": updated.icon, "position": place, "scope": scope }),
    ))
}

/// `delete_prompt`
pub(crate) fn delete_prompt(
    params: Params<'_>,
    context: &CommandContext,
) -> Result<CommandResponse> {
    let target = target_of(params, context, "delete")?;
    save(
        context,
        BoardPromptChange::Delete {
            id: target.id.clone(),
        },
    )?;
    let starter_note = if target.starter_id.is_some() {
        " It is a built-in starter: Settings > Prompts > Presets puts it back."
    } else {
        ""
    };
    Ok(CommandResponse::told(
        format!("Deleted prompt \"{}\".{starter_note}", target.name),
        json!({ "id": target.id, "name": target.name }),
    ))
}
