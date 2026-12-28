//! `src/shared/board/board-prompts-legacy.ts`: the prompts a project kept in its own settings before they moved
//! to the board files.
//!
//! 0.74.0 reads them from there until the next change of a prompt, so a user of it can still have them.

use std::collections::HashSet;

use kangentic_shared_types::{
    BoardPromptEntry, LegacyBoardPrompt, LegacyBoardPromptLibrary, LegacyBoardPromptLibraryBuiltIn,
    OwnPromptEntry, PromptStarterId, StarterPromptEntry,
};
use serde_json::{Map, Value};

use super::prompts::{
    DEFAULT_BOARD_PROMPT_ICON, is_board_prompt_identifier, is_valid_board_prompt_body,
    is_valid_board_prompt_content, is_valid_board_prompt_name,
};
use crate::js::trim;

const BUILT_IN_ID: &str = "built-in-plan-workflow";
const BUILT_IN_NAME: &str = "Plan a workflow";
const BUILT_IN_ICON: &str = "workflow";
const BUILT_IN_BODY: &str = "Help me plan a workflow for this Kangentic project. First ask what I want to deliver, then clarify the outcome and any requirements.

Discover the Kangentic tools and inspect this project's columns and relevant existing cards. Propose the fewest tasks that can deliver the goal. Explain each task's route, acceptance criteria and any dependencies that require another task to finish first. Let independent work run in parallel.

Show me the proposed workflow and wait for my approval before saving it. Once I approve, use kangentic_save_workflow in this project to save a new draft. Tell me where to find it in Workflows. Leave starting the workflow to me. If the workflow tools are unavailable or the save fails, show me the plan and say it stayed in this conversation.";

fn text<'a>(from: Option<&'a Map<String, Value>>, key: &str) -> Option<&'a str> {
    from?.get(key)?.as_str()
}

fn custom_prompt(value: &Value) -> Option<LegacyBoardPrompt> {
    let saved = value.as_object();
    let id = text(saved, "id").filter(|id| is_board_prompt_identifier(id) && *id != BUILT_IN_ID)?;
    let (name, body) = (text(saved, "name")?, text(saved, "body")?);
    is_valid_board_prompt_content(name, body).then(|| LegacyBoardPrompt {
        id: id.to_owned(),
        name: trim(name).to_owned(),
        body: body.to_owned(),
        icon: text(saved, "icon")
            .filter(|icon| is_board_prompt_identifier(icon))
            .unwrap_or(DEFAULT_BOARD_PROMPT_ICON)
            .to_owned(),
    })
}

/// The saved library without what is no prompt, and each id once.
#[must_use]
pub fn normalize_legacy_board_prompt_library(value: &Value) -> LegacyBoardPromptLibrary {
    let list = |key: &str| value.get(key).and_then(Value::as_array).map(Vec::as_slice);
    let mut known = HashSet::from([BUILT_IN_ID.to_owned()]);
    let custom = list("custom")
        .unwrap_or_default()
        .iter()
        .filter_map(custom_prompt);
    let custom: Vec<_> = custom
        .filter(|prompt| known.insert(prompt.id.clone()))
        .collect();

    let saved = value.get("builtIn").and_then(Value::as_object);
    let icon = text(saved, "icon")
        .filter(|icon| is_board_prompt_identifier(icon) && *icon != BUILT_IN_ICON);
    let name = text(saved, "name")
        .filter(|name| is_valid_board_prompt_name(name))
        .map(trim)
        .filter(|name| *name != BUILT_IN_NAME);
    let body = text(saved, "body")
        .filter(|body| is_valid_board_prompt_body(body) && *body != BUILT_IN_BODY);
    let built_in = LegacyBoardPromptLibraryBuiltIn {
        icon: icon.map(str::to_owned),
        name: name.map(str::to_owned),
        body: body.map(str::to_owned),
    };

    // An id that was taken from `known` is one that was not seen yet.
    let order = list("order")
        .unwrap_or_default()
        .iter()
        .filter_map(Value::as_str);
    let order: Vec<_> = order.filter_map(|id| known.take(id)).collect();
    LegacyBoardPromptLibrary {
        custom,
        built_in: (built_in != LegacyBoardPromptLibraryBuiltIn::default()).then_some(built_in),
        order: (!order.is_empty()).then_some(order),
    }
}

/// The Personal prompts an older library becomes. `None` when it holds nothing the user wrote.
///
/// Each prompt keeps its words and its place. A changed "Plan a workflow" becomes a prompt of the user's own. The
/// starters are listed as removed, because this project had prompts before there were any.
#[must_use]
pub fn legacy_library_to_entries(value: &Value) -> Option<Vec<BoardPromptEntry>> {
    let library = normalize_legacy_board_prompt_library(value);
    if library.custom.is_empty() && library.built_in.is_none() {
        return None;
    }
    let mut prompts: Vec<(String, OwnPromptEntry)> = library
        .custom
        .into_iter()
        .map(|prompt| {
            let entry = OwnPromptEntry {
                id: prompt.id.clone(),
                name: prompt.name,
                message: prompt.body,
                icon: Some(prompt.icon),
                is_as_edited: true,
            };
            (prompt.id, entry)
        })
        .collect();
    if let Some(changed) = library.built_in {
        // The user may have a prompt with this id. Of two with one id, only the first would stay.
        let mut id = "plan-a-workflow".to_owned();
        let mut suffix = 2;
        while prompts.iter().any(|(taken, _)| *taken == id) {
            id = format!("plan-a-workflow-{suffix}");
            suffix += 1;
        }
        let entry = OwnPromptEntry {
            id,
            name: changed.name.unwrap_or_else(|| BUILT_IN_NAME.to_owned()),
            message: changed.body.unwrap_or_else(|| BUILT_IN_BODY.to_owned()),
            icon: Some(changed.icon.unwrap_or_else(|| BUILT_IN_ICON.to_owned())),
            is_as_edited: true,
        };
        prompts.push((BUILT_IN_ID.to_owned(), entry));
    }
    // The sort is stable, so the prompts that `order` does not name stay in place behind the others.
    let order = library.order.unwrap_or_default();
    prompts.sort_by_key(|(id, _)| {
        order
            .iter()
            .position(|named| named == id)
            .unwrap_or(order.len())
    });
    let own = prompts
        .into_iter()
        .map(|(_, entry)| BoardPromptEntry::OwnPromptEntry(entry));
    let removed = PromptStarterId::ALL.iter().map(|starter| {
        BoardPromptEntry::StarterPromptEntry(StarterPromptEntry {
            starter: (*starter).into(),
            removed: Some(true),
            name: None,
            icon: None,
            message: None,
        })
    });
    Some(own.chain(removed).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_the_older_prompts() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "older-board-prompts") {
            let value: Value = case.argument(0);
            case.assert_returns(&(
                normalize_legacy_board_prompt_library(&value),
                legacy_library_to_entries(&value),
            ));
        }
    }
}
