//! `src/shared/board/board-prompts.ts`: the saved prompts, and the four starters Kangentic ships.
//!
//! `asRecord` has no counterpart: `serde_json` answers it.

use std::collections::HashSet;

use kangentic_i18n::{Locale, Message, msg};
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptChangeResultDuplicateNameReason,
    BoardPromptChangeResultInvalidReason, BoardPromptChangeResultStaleReason, BoardPromptEntry,
    BoardPromptFiles, BoardPromptInput, BoardPromptScope, Is, Number, OwnPromptEntry,
    PromptStarterId, StarterPromptEntry, StringEnum,
};
use serde::Serialize;
use serde_json::Value;

use crate::js::{base_36, length, trim};
use kangentic_shared_types::text_enum;

pub const DEFAULT_BOARD_PROMPT_ICON: &str = "message-square-text";
/// In UTF-16 units, as JavaScript counts a text.
pub const BOARD_PROMPT_MESSAGE_MAX_CHARS: usize = 20_000;
/// In UTF-16 units, as JavaScript counts a text.
pub const BOARD_PROMPT_NAME_MAX_CHARS: usize = 80;

const STARTER_PROMPT_ID_PREFIX: &str = "starter:";

/// A prompt Kangentic ships.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PromptStarter {
    pub id: PromptStarterId,
    pub icon: &'static str,
    pub name: Message,
    pub message: Message,
}

/// The starters in the order the menu shows them, which is the order of [`PromptStarterId::ALL`].
pub const PROMPT_STARTERS: [PromptStarter; 4] = [
    PromptStarter {
        id: PromptStarterId::ReviewBoard,
        icon: "stethoscope",
        name: msg!("Review my board"),
        message: msg!(
            "Review how this project's board is set up and how work moves through it. Use Kangentic's tools to read the columns with their automations and agent settings, and the recent tasks: where they moved, stalled or came back. Recommend changes to columns and automations, each with the evidence behind it. If the board has too little history to judge, recommend from best practices and from this repository's own scripts, tests and CI, and tell me to run this again once more tasks have gone through. Change nothing until I approve, then make the changes I approve."
        ),
    },
    PromptStarter {
        id: PromptStarterId::RightSizeModels,
        icon: "scale",
        name: msg!("Right-size models"),
        message: msg!(
            "Compare the agent, model and effort each column runs with what its tasks needed. Use Kangentic's usage and task stats for cost, time, turns and outcome by column and model. Point out where a cheaper model or lower effort would likely do as well, and where tasks struggled and need more, with the numbers behind each. If there is too little history, recommend settings from best practices for the kind of work each column does, and tell me to run this again once more tasks have gone through. Change nothing until I approve."
        ),
    },
    PromptStarter {
        id: PromptStarterId::ReviewBacklog,
        icon: "list-x",
        name: msg!("Review my backlog"),
        message: msg!(
            "Review this project's backlog and the tasks waiting in To Do. For each item, check the repository, its history and any linked issue or pull request for whether the work is already done, no longer applies, repeats another item, or lacks what an agent needs to start. Recommend keep, update (with the new wording), merge, promote or remove for each, and say why. If there are only a few items, review those, suggest how to write items an agent can start from, and tell me to run this again as the backlog grows. Change nothing until I approve."
        ),
    },
    PromptStarter {
        id: PromptStarterId::SuggestPrompts,
        icon: "message-square-plus",
        name: msg!("Suggest prompts to save"),
        message: msg!(
            "Look through my past conversations in this project for messages I send again and again, worded the same or nearly so. Leave out anything a column automation or an agent command already does. Recommend up to five prompts to save, each with a name, the message and how often I sent something like it. If there is too little history, suggest prompts that suit this board and repository from best practices, and tell me to run this again once I have more conversations. Save only the ones I pick."
        ),
    },
];

text_enum! {
    /// What the menu says of a prompt: untouched, or the file that holds it.
    pub enum BoardPromptTag {
        BuiltIn = "built-in",
        Team = "team",
        Personal = "personal",
    }
}

impl From<BoardPromptScope> for BoardPromptTag {
    fn from(scope: BoardPromptScope) -> Self {
        match scope {
            BoardPromptScope::Team => Self::Team,
            BoardPromptScope::Personal => Self::Personal,
        }
    }
}

/// A prompt as the menu lists it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardPrompt {
    pub id: String,
    pub name: String,
    pub body: String,
    pub icon: String,
    pub tag: BoardPromptTag,
    /// The file that holds it. An untouched starter is in neither.
    pub file: Option<BoardPromptScope>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starter_id: Option<PromptStarterId>,
}

impl BoardPrompt {
    /// The file a change to it goes to.
    fn home(&self) -> BoardPromptScope {
        self.file.unwrap_or(BoardPromptScope::Team)
    }
}

/// The id a starter has in the menu.
#[must_use]
pub fn starter_prompt_id(starter: PromptStarterId) -> String {
    format!("{STARTER_PROMPT_ID_PREFIX}{starter}")
}

/// The starter a prompt id names.
#[must_use]
pub fn starter_id_of_prompt(prompt_id: &str) -> Option<PromptStarterId> {
    PromptStarterId::from_text(prompt_id.strip_prefix(STARTER_PROMPT_ID_PREFIX)?)
}

/// The shipped text of a starter.
#[must_use]
pub const fn prompt_starter(id: PromptStarterId) -> &'static PromptStarter {
    &PROMPT_STARTERS[id as usize]
}

/// Whether the text can be an id or an icon: 1 to 128 letters, digits, `-` and `_`, the first a letter or
/// a digit. It is `isValidBoardPromptIcon` as well.
#[must_use]
pub fn is_board_prompt_identifier(text: &str) -> bool {
    text.len() <= 128
        && text.starts_with(|first: char| first.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

#[must_use]
pub fn is_valid_board_prompt_name(name: &str) -> bool {
    let trimmed = trim(name);
    !trimmed.is_empty()
        && length(trimmed) <= BOARD_PROMPT_NAME_MAX_CHARS
        && !name.contains(|character: char| character.is_ascii_control())
}

/// A message may hold tabs and line breaks, and no other control character.
#[must_use]
pub fn is_valid_board_prompt_body(body: &str) -> bool {
    let is_refused =
        |character: char| character.is_ascii_control() && !matches!(character, '\t' | '\n' | '\r');
    !trim(body).is_empty()
        && length(body) <= BOARD_PROMPT_MESSAGE_MAX_CHARS
        && !body.contains(is_refused)
}

#[must_use]
pub fn is_valid_board_prompt_content(name: &str, body: &str) -> bool {
    is_valid_board_prompt_name(name) && is_valid_board_prompt_body(body)
}

/// What two names are compared by.
///
/// The original lower-cases by the rules of the computer's language, which differ for a few letters in
/// Turkish, Azeri and Lithuanian. This takes the rules every other language has.
#[must_use]
pub fn board_prompt_name_key(name: &str) -> String {
    trim(name).to_lowercase()
}

/// A stable id for a prompt someone wrote into the file without one.
fn id_from_name(name: &str) -> String {
    // The original reads the first UTF-16 unit of each character, so an emoji counts by its first half.
    let hash = board_prompt_name_key(name)
        .chars()
        .fold(0_u32, |hash, character| {
            let first_unit = character.encode_utf16(&mut [0; 2])[0];
            hash.wrapping_mul(31).wrapping_add(first_unit.into())
        });
    format!("p-{}", base_36(hash.into()))
}

fn valid_icon(icon: Option<&str>) -> Option<String> {
    icon.filter(|icon| is_board_prompt_identifier(icon))
        .map(str::to_owned)
}

fn bare_starter(starter: PromptStarterId) -> StarterPromptEntry {
    StarterPromptEntry {
        starter: starter.into(),
        removed: None,
        name: None,
        icon: None,
        message: None,
    }
}

fn clean_starter(
    starter: PromptStarterId,
    name: Option<&str>,
    icon: Option<&str>,
    message: Option<&str>,
    removed: bool,
) -> BoardPromptEntry {
    BoardPromptEntry::StarterPromptEntry(StarterPromptEntry {
        starter: starter.into(),
        removed: removed.then_some(true),
        name: name
            .filter(|name| is_valid_board_prompt_name(name))
            .map(|name| trim(name).to_owned()),
        icon: valid_icon(icon),
        message: message
            .filter(|message| is_valid_board_prompt_body(message))
            .map(str::to_owned),
    })
}

fn clean_own(
    id: Option<&str>,
    name: &str,
    icon: Option<&str>,
    message: &str,
) -> Option<BoardPromptEntry> {
    is_valid_board_prompt_content(name, message).then(|| {
        BoardPromptEntry::OwnPromptEntry(OwnPromptEntry {
            id: id
                .filter(|id| is_board_prompt_identifier(id))
                .map_or_else(|| id_from_name(name), str::to_owned),
            name: trim(name).to_owned(),
            icon: valid_icon(icon),
            message: message.to_owned(),
            is_as_edited: false,
        })
    })
}

/// One saved entry as the file holds it, which someone may have edited by hand.
fn clean_value(value: &Value) -> Option<BoardPromptEntry> {
    let saved = value.as_object()?;
    let text = |key: &str| saved.get(key).and_then(Value::as_str);
    if let Some(starter) = saved.get("starter") {
        return Some(clean_starter(
            PromptStarterId::from_text(starter.as_str()?)?,
            text("name"),
            text("icon"),
            text("message"),
            saved.get("removed") == Some(&Value::Bool(true)),
        ));
    }
    clean_own(text("id"), text("name")?, text("icon"), text("message")?)
}

fn clean_entry(entry: &BoardPromptEntry) -> Option<BoardPromptEntry> {
    match entry {
        BoardPromptEntry::StarterPromptEntry(entry) => Some(clean_starter(
            entry.starter.known()?,
            entry.name.as_deref(),
            entry.icon.as_deref(),
            entry.message.as_deref(),
            entry.removed == Some(true),
        )),
        BoardPromptEntry::OwnPromptEntry(entry) => clean_own(
            Some(&entry.id),
            &entry.name,
            entry.icon.as_deref(),
            &entry.message,
        ),
    }
}

/// The entries with each id once: the first one stays.
fn without_repeats(entries: impl Iterator<Item = BoardPromptEntry>) -> Vec<BoardPromptEntry> {
    let mut seen = HashSet::new();
    entries
        .filter(|entry| seen.insert(entry_key(entry)))
        .collect()
}

/// The `prompts` list of a board file, without what cannot be used.
///
/// Read a file's list with this and not as `Vec<BoardPromptEntry>`, which refuses the whole list for one bad
/// entry.
#[must_use]
pub fn normalize_board_prompt_entries(value: &Value) -> Vec<BoardPromptEntry> {
    let items = value.as_array().map_or(&[][..], Vec::as_slice);
    without_repeats(items.iter().filter_map(clean_value))
}

fn normalize_files(files: &BoardPromptFiles) -> BoardPromptFiles {
    let normalize =
        |entries: &[BoardPromptEntry]| without_repeats(entries.iter().filter_map(clean_entry));
    BoardPromptFiles {
        team: normalize(&files.team),
        local: normalize(&files.local),
    }
}

/// The starter an entry stands for. `None` for a prompt of the user's own.
fn starter_of(entry: &BoardPromptEntry) -> Option<PromptStarterId> {
    match entry {
        BoardPromptEntry::StarterPromptEntry(entry) => entry.starter.known(),
        BoardPromptEntry::OwnPromptEntry(_) => None,
    }
}

/// The id an entry has in the menu.
fn entry_key(entry: &BoardPromptEntry) -> String {
    match entry {
        BoardPromptEntry::StarterPromptEntry(entry) => {
            format!("{STARTER_PROMPT_ID_PREFIX}{}", entry.starter)
        }
        BoardPromptEntry::OwnPromptEntry(entry) => entry.id.clone(),
    }
}

fn has_changed_fields(entry: &StarterPromptEntry) -> bool {
    entry.name.is_some() || entry.icon.is_some() || entry.message.is_some()
}

fn resolve_starter(
    starter: PromptStarterId,
    entry: &StarterPromptEntry,
    file: Option<BoardPromptScope>,
    locale: Locale,
) -> BoardPrompt {
    let shipped = prompt_starter(starter);
    let tag = match file {
        Some(BoardPromptScope::Personal) => BoardPromptTag::Personal,
        Some(BoardPromptScope::Team) if has_changed_fields(entry) => BoardPromptTag::Team,
        Some(BoardPromptScope::Team) | None => BoardPromptTag::BuiltIn,
    };
    let own_or = |own: &Option<String>, shipped: Message| {
        own.clone().unwrap_or_else(|| shipped.in_language(locale))
    };
    BoardPrompt {
        id: starter_prompt_id(starter),
        name: own_or(&entry.name, shipped.name),
        body: own_or(&entry.message, shipped.message),
        icon: entry
            .icon
            .clone()
            .unwrap_or_else(|| shipped.icon.to_owned()),
        tag,
        file,
        starter_id: Some(starter),
    }
}

fn resolve_own(entry: &OwnPromptEntry, file: BoardPromptScope) -> BoardPrompt {
    BoardPrompt {
        id: entry.id.clone(),
        name: entry.name.clone(),
        body: entry.message.clone(),
        icon: entry
            .icon
            .clone()
            .unwrap_or_else(|| DEFAULT_BOARD_PROMPT_ICON.to_owned()),
        tag: file.into(),
        file: Some(file),
        starter_id: None,
    }
}

/// The file whose entry counts for a starter: the Personal one when both have it.
fn owner_of(files: &BoardPromptFiles, starter: PromptStarterId) -> Option<BoardPromptScope> {
    let holds = |entries: &[BoardPromptEntry]| {
        entries
            .iter()
            .any(|entry| starter_of(entry) == Some(starter))
    };
    if holds(&files.local) {
        Some(BoardPromptScope::Personal)
    } else {
        holds(&files.team).then_some(BoardPromptScope::Team)
    }
}

/// The menu's prompts in order: the Team file with the untouched starters in their shipped places, then the
/// Personal file.
#[must_use]
pub fn resolve_board_prompts(files: &BoardPromptFiles, locale: Locale) -> Vec<BoardPrompt> {
    resolve_clean(&normalize_files(files), locale)
}

fn resolve_clean(files: &BoardPromptFiles, locale: Locale) -> Vec<BoardPrompt> {
    let mut untouched = PromptStarterId::ALL
        .iter()
        .copied()
        .filter(|starter| owner_of(files, *starter).is_none())
        .peekable();
    let mut prompts = Vec::new();
    // Lists the untouched starters that ship before this one, or all of them.
    let mut list_untouched = |prompts: &mut Vec<BoardPrompt>, before: Option<PromptStarterId>| {
        let is_before =
            |starter: &PromptStarterId| before.is_none_or(|before| (*starter as u8) < before as u8);
        while let Some(starter) = untouched.next_if(is_before) {
            prompts.push(resolve_starter(
                starter,
                &bare_starter(starter),
                None,
                locale,
            ));
        }
    };
    for entry in &files.team {
        match entry {
            BoardPromptEntry::StarterPromptEntry(entry) => {
                let Some(starter) = entry.starter.known() else {
                    continue;
                };
                if entry.removed.is_some()
                    || owner_of(files, starter) != Some(BoardPromptScope::Team)
                {
                    continue;
                }
                list_untouched(&mut prompts, Some(starter));
                prompts.push(resolve_starter(
                    starter,
                    entry,
                    Some(BoardPromptScope::Team),
                    locale,
                ));
            }
            BoardPromptEntry::OwnPromptEntry(entry) => {
                list_untouched(&mut prompts, None);
                prompts.push(resolve_own(entry, BoardPromptScope::Team));
            }
        }
    }
    list_untouched(&mut prompts, None);
    for entry in &files.local {
        match entry {
            BoardPromptEntry::StarterPromptEntry(entry) => {
                if let Some(starter) = entry.starter.known().filter(|_| entry.removed.is_none()) {
                    let file = Some(BoardPromptScope::Personal);
                    prompts.push(resolve_starter(starter, entry, file, locale));
                }
            }
            BoardPromptEntry::OwnPromptEntry(entry) => {
                prompts.push(resolve_own(entry, BoardPromptScope::Personal));
            }
        }
    }
    prompts
}

/// The starters the user took out of the menu, in shipped order.
#[must_use]
pub fn removed_prompt_starters(files: &BoardPromptFiles) -> Vec<PromptStarterId> {
    let files = normalize_files(files);
    let is_removed = |starter: &PromptStarterId| {
        let Some(owner) = owner_of(&files, *starter) else {
            return false;
        };
        entries_of(&files, owner).iter().any(|entry| {
            matches!(entry, BoardPromptEntry::StarterPromptEntry(entry)
                if entry.starter == *starter && entry.removed.is_some())
        })
    };
    PromptStarterId::ALL
        .iter()
        .copied()
        .filter(is_removed)
        .collect()
}

/// Whether a value from outside is a [`BoardPromptChange`]. Reading it as one is laxer: it takes a position
/// of `null` and a starter nobody ships.
#[must_use]
pub fn is_board_prompt_change(value: &Value) -> bool {
    let is_text = |value: Option<&Value>| value.is_some_and(Value::is_string);
    let is_prompt = |prompt: Option<&Value>| {
        prompt.is_some_and(|prompt| {
            ["id", "name", "body", "icon"]
                .iter()
                .all(|key| is_text(prompt.get(key)))
        })
    };
    let is_scope = |scope: &Value| {
        scope
            .as_str()
            .and_then(BoardPromptScope::from_text)
            .is_some()
    };
    let Some(change) = value.as_object() else {
        return false;
    };
    let has_position = || change.get("position").is_none_or(Value::is_number);
    match change.get("kind").and_then(Value::as_str) {
        Some("create") => {
            is_prompt(change.get("prompt"))
                && change.get("scope").is_some_and(is_scope)
                && has_position()
        }
        Some("update") => {
            is_prompt(change.get("prompt"))
                && change.get("scope").is_none_or(is_scope)
                && has_position()
        }
        Some("delete") => is_text(change.get("id")),
        Some("reorder") => change
            .get("ids")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().all(Value::is_string)),
        Some("add-starter") => change
            .get("starterId")
            .and_then(Value::as_str)
            .and_then(PromptStarterId::from_text)
            .is_some(),
        _ => false,
    }
}

/// Why a change is refused.
enum Refusal {
    Invalid,
    DuplicateName { existing_id: String },
    Stale,
}

impl From<Refusal> for BoardPromptChangeResult {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Invalid => Self::Invalid {
                ok: Is,
                reason: BoardPromptChangeResultInvalidReason::Invalid,
            },
            Refusal::DuplicateName { existing_id } => Self::DuplicateName {
                ok: Is,
                reason: BoardPromptChangeResultDuplicateNameReason::DuplicateName,
                existing_id,
            },
            Refusal::Stale => Self::Stale {
                ok: Is,
                reason: BoardPromptChangeResultStaleReason::Stale,
            },
        }
    }
}

fn entries_of(files: &BoardPromptFiles, scope: BoardPromptScope) -> &[BoardPromptEntry] {
    match scope {
        BoardPromptScope::Team => &files.team,
        BoardPromptScope::Personal => &files.local,
    }
}

fn without_key(entries: &[BoardPromptEntry], key: &str) -> Vec<BoardPromptEntry> {
    entries
        .iter()
        .filter(|entry| entry_key(entry) != key)
        .cloned()
        .collect()
}

/// The files with new entries in one of them, and the prompt gone from the other.
fn with_home(
    files: &BoardPromptFiles,
    scope: BoardPromptScope,
    entries: Vec<BoardPromptEntry>,
    key: &str,
) -> BoardPromptFiles {
    match scope {
        BoardPromptScope::Team => BoardPromptFiles {
            team: entries,
            local: without_key(&files.local, key),
        },
        BoardPromptScope::Personal => BoardPromptFiles {
            team: without_key(&files.team, key),
            local: entries,
        },
    }
}

/// The entries with this one in the place of the one with the same id, or last.
fn with_entry(
    entries: &[BoardPromptEntry],
    entry: BoardPromptEntry,
    key: &str,
) -> Vec<BoardPromptEntry> {
    let mut entries = entries.to_vec();
    match entries
        .iter()
        .position(|existing| entry_key(existing) == key)
    {
        Some(index) => entries[index] = entry,
        None => entries.push(entry),
    }
    entries
}

/// The entry with this key. The last one, where two have it.
fn entry_with_key<'entries>(
    entries: &'entries [BoardPromptEntry],
    key: &str,
) -> Option<&'entries BoardPromptEntry> {
    entries.iter().rfind(|entry| entry_key(entry) == key)
}

/// The entries the menu does not list, such as a removed starter.
fn unlisted<'entries>(
    entries: &'entries [BoardPromptEntry],
    listed: &'entries [&str],
) -> impl Iterator<Item = BoardPromptEntry> + 'entries {
    entries
        .iter()
        .filter(|entry| !listed.contains(&entry_key(entry).as_str()))
        .cloned()
}

fn ordered(entries: &[BoardPromptEntry], ids: &[&str]) -> Vec<BoardPromptEntry> {
    ids.iter()
        .filter_map(|id| entry_with_key(entries, id).cloned())
        .chain(unlisted(entries, ids))
        .collect()
}

/// The files with their entries in the order asked for. An untouched starter gets a bare entry only when the
/// order cannot be kept without one.
fn arrange(files: &BoardPromptFiles, desired_ids: &[String], locale: Locale) -> BoardPromptFiles {
    let resolved = resolve_board_prompts(files, locale);
    let ids_at_home = |scope: BoardPromptScope| -> Vec<&str> {
        let home_of = |id: &str| {
            resolved
                .iter()
                .rfind(|prompt| prompt.id == id)
                .map(BoardPrompt::home)
        };
        desired_ids
            .iter()
            .map(String::as_str)
            .filter(|id| home_of(id) == Some(scope))
            .collect()
    };
    let team_ids = ids_at_home(BoardPromptScope::Team);
    let local_ids = ids_at_home(BoardPromptScope::Personal);
    let minimal = BoardPromptFiles {
        team: ordered(&files.team, &team_ids),
        local: ordered(&files.local, &local_ids),
    };
    let arranged = resolve_board_prompts(&minimal, locale);
    if arranged
        .iter()
        .map(|prompt| prompt.id.as_str())
        .eq(team_ids.iter().chain(&local_ids).copied())
    {
        return minimal;
    }
    let team = team_ids.iter().filter_map(|id| {
        entry_with_key(&files.team, id).cloned().or_else(|| {
            // Only an untouched starter is listed under Team and not in its file.
            starter_id_of_prompt(id)
                .map(|starter| BoardPromptEntry::StarterPromptEntry(bare_starter(starter)))
        })
    });
    BoardPromptFiles {
        team: team.chain(unlisted(&files.team, &team_ids)).collect(),
        local: minimal.local,
    }
}

/// The ids with this one at a place counted from 1, or last.
fn placed(ids: &[String], id: &str, position: Option<Number>) -> Vec<String> {
    let mut placed: Vec<String> = ids
        .iter()
        .filter(|existing| *existing != id)
        .cloned()
        .collect();
    let index = position
        .map(Number::get)
        .filter(|position| position.is_finite())
        .map_or(placed.len(), |position| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a cast to usize drops the fraction and stops at both ends, which is what the original does"
            )]
            let position = position as usize;
            position.saturating_sub(1).min(placed.len())
        });
    placed.insert(index, id.to_owned());
    placed
}

/// What differs from the shipped starter.
fn starter_difference(
    starter: PromptStarterId,
    incoming: &BoardPromptInput,
    locale: Locale,
) -> StarterPromptEntry {
    let shipped = prompt_starter(starter);
    let unless_shipped = |own: &str, shipped: &str| (own != shipped).then(|| own.to_owned());
    StarterPromptEntry {
        name: unless_shipped(trim(&incoming.name), &shipped.name.in_language(locale)),
        message: unless_shipped(&incoming.body, &shipped.message.in_language(locale)),
        icon: unless_shipped(&incoming.icon, shipped.icon),
        ..bare_starter(starter)
    }
}

fn own_entry(incoming: &BoardPromptInput) -> BoardPromptEntry {
    BoardPromptEntry::OwnPromptEntry(OwnPromptEntry {
        id: incoming.id.clone(),
        name: trim(&incoming.name).to_owned(),
        icon: Some(incoming.icon.clone()),
        message: incoming.body.clone(),
        is_as_edited: true,
    })
}

/// The board files after a change, or why it is refused. `locale` is the language of the starters the user
/// edited: a text equal to the shipped one in it is not saved.
#[must_use]
pub fn apply_board_prompt_change(
    files: &BoardPromptFiles,
    change: &BoardPromptChange,
    locale: Locale,
) -> BoardPromptChangeResult {
    match changed_files(&normalize_files(files), change, locale) {
        Ok(files) => BoardPromptChangeResult::Ok { ok: Is, files },
        Err(refusal) => refusal.into(),
    }
}

fn changed_files(
    files: &BoardPromptFiles,
    change: &BoardPromptChange,
    locale: Locale,
) -> Result<BoardPromptFiles, Refusal> {
    let resolved = resolve_clean(files, locale);
    let ids: Vec<String> = resolved.iter().map(|prompt| prompt.id.clone()).collect();
    match change {
        BoardPromptChange::Reorder { ids: wanted } => {
            let distinct: HashSet<&String> = wanted.iter().collect();
            let is_same_set = wanted.len() == ids.len()
                && distinct.len() == ids.len()
                && wanted.iter().all(|id| ids.contains(id));
            if !is_same_set {
                return Err(Refusal::Stale);
            }
            Ok(normalize_files(&arrange(files, wanted, locale)))
        }
        BoardPromptChange::AddStarter { starter_id } => {
            let starter = starter_id
                .known()
                .filter(|starter| removed_prompt_starters(files).contains(starter))
                .ok_or(Refusal::Stale)?;
            let key = starter_prompt_id(starter);
            Ok(BoardPromptFiles {
                team: without_key(&files.team, &key),
                local: without_key(&files.local, &key),
            })
        }
        BoardPromptChange::Delete { id } => {
            let target = resolved
                .iter()
                .find(|prompt| prompt.id == *id)
                .ok_or(Refusal::Stale)?;
            let home = target.home();
            let entries = entries_of(files, home);
            let entries = match target.starter_id {
                None => without_key(entries, id),
                Some(starter) => {
                    let removal = StarterPromptEntry {
                        removed: Some(true),
                        ..bare_starter(starter)
                    };
                    with_entry(entries, BoardPromptEntry::StarterPromptEntry(removal), id)
                }
            };
            Ok(with_home(files, home, entries, id))
        }
        BoardPromptChange::Create {
            prompt,
            scope,
            position,
        } => {
            refuse_unusable(&resolved, prompt)?;
            let is_taken = starter_id_of_prompt(&prompt.id).is_some()
                || !is_board_prompt_identifier(&prompt.id)
                || ids.contains(&prompt.id);
            if is_taken {
                return Err(Refusal::Stale);
            }
            let mut entries = entries_of(files, *scope).to_vec();
            entries.push(own_entry(prompt));
            let next = with_home(files, *scope, entries, &prompt.id);
            if position.is_none() {
                return Ok(next);
            }
            let order = placed(&ids, &prompt.id, *position);
            Ok(normalize_files(&arrange(&next, &order, locale)))
        }
        BoardPromptChange::Update {
            prompt,
            scope,
            position,
        } => {
            refuse_unusable(&resolved, prompt)?;
            let current = resolved
                .iter()
                .find(|existing| existing.id == prompt.id)
                .ok_or(Refusal::Stale)?;
            let scope = scope.unwrap_or_else(|| current.home());
            let entry = match current.starter_id {
                None => Some(own_entry(prompt)),
                Some(starter) => {
                    let entry = starter_difference(starter, prompt, locale);
                    // A starter that is as shipped needs no entry in the Team file.
                    (has_changed_fields(&entry) || scope == BoardPromptScope::Personal)
                        .then_some(BoardPromptEntry::StarterPromptEntry(entry))
                }
            };
            let entries = entries_of(files, scope);
            let entries = match entry {
                None => without_key(entries, &prompt.id),
                Some(entry) => with_entry(entries, entry, &prompt.id),
            };
            let next = with_home(files, scope, entries, &prompt.id);
            let order = if position.is_none() {
                ids
            } else {
                placed(&ids, &prompt.id, *position)
            };
            Ok(normalize_files(&arrange(&next, &order, locale)))
        }
    }
}

/// Refuses a prompt that is not valid, or whose name another prompt has.
fn refuse_unusable(resolved: &[BoardPrompt], incoming: &BoardPromptInput) -> Result<(), Refusal> {
    if !is_valid_board_prompt_content(&incoming.name, &incoming.body)
        || !is_board_prompt_identifier(&incoming.icon)
    {
        return Err(Refusal::Invalid);
    }
    let name = board_prompt_name_key(&incoming.name);
    let clash = resolved
        .iter()
        .find(|prompt| prompt.id != incoming.id && board_prompt_name_key(&prompt.name) == name);
    clash.map_or(Ok(()), |clash| {
        Err(Refusal::DuplicateName {
            existing_id: clash.id.clone(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use proptest::prelude::*;

    #[test]
    fn ships_the_same_starters() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "prompt-starters") {
            let starters = PROMPT_STARTERS.map(|starter| {
                (
                    starter.id,
                    starter.icon,
                    [starter.name, starter.message].map(|text| (text.id(), text.english())),
                )
            });
            case.assert_returns(&(
                starters,
                PromptStarterId::ALL,
                DEFAULT_BOARD_PROMPT_ICON,
                [BOARD_PROMPT_MESSAGE_MAX_CHARS, BOARD_PROMPT_NAME_MAX_CHARS],
            ));
        }
        for id in PromptStarterId::ALL {
            assert_eq!(prompt_starter(*id).id, *id);
        }
    }

    #[test]
    fn checks_a_name_a_message_and_an_id() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-prompt-checks") {
            let text: String = case.argument(0);
            case.assert_returns(&(
                is_valid_board_prompt_name(&text),
                is_valid_board_prompt_body(&text),
                is_board_prompt_identifier(&text),
                starter_id_of_prompt(&text),
                board_prompt_name_key(&text),
            ));
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-prompt-lengths") {
            // What is ahead, then a text and how often it stands there, so the recording stays small.
            let (ahead, part): (String, String) = (case.argument(0), case.argument(1));
            let text = ahead + &part.repeat(case.argument(2));
            case.assert_returns(&(
                is_valid_board_prompt_name(&text),
                is_valid_board_prompt_body(&text),
            ));
        }
    }

    #[test]
    fn reads_a_list_edited_by_hand() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "normalize-board-prompt-entries") {
            case.assert_returns(&normalize_board_prompt_entries(&case.argument(0)));
        }
    }

    #[test]
    fn knows_a_change() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "is-board-prompt-change") {
            let value: Value = case.argument(0);
            let is_change = is_board_prompt_change(&value);
            case.assert_returns(&is_change);
            if is_change {
                assert!(serde_json::from_value::<BoardPromptChange>(value).is_ok());
            }
        }
    }

    #[test]
    fn resolves_and_changes_the_prompts() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "board-prompt-changes") {
            let mut files: BoardPromptFiles = case.argument(0);
            let changes: Vec<BoardPromptChange> = case.argument(1);
            let mut steps = vec![(None, summary(&files))];
            for change in &changes {
                let result = apply_board_prompt_change(&files, change, Locale::En);
                if let BoardPromptChangeResult::Ok { files: changed, .. } = &result {
                    files = changed.clone();
                }
                steps.push((Some(result), summary(&files)));
            }
            case.assert_returns(&steps);
        }
    }

    type Listed = (
        String,
        String,
        String,
        BoardPromptTag,
        Option<BoardPromptScope>,
    );

    /// What the menu shows, with a shipped message left out because the starters are recorded once already.
    fn summary(files: &BoardPromptFiles) -> (Vec<Listed>, Vec<PromptStarterId>) {
        let listed = resolve_board_prompts(files, Locale::En)
            .into_iter()
            .map(|prompt| {
                let shipped = prompt
                    .starter_id
                    .map(|id| prompt_starter(id).message.english());
                let body = if shipped.as_deref() == Some(&prompt.body) {
                    "shipped".to_owned()
                } else {
                    prompt.body
                };
                let shown = format!("{} | {} | {body}", prompt.name, prompt.icon);
                let starter = prompt
                    .starter_id
                    .map_or_else(String::new, |id| id.to_string());
                (prompt.id, shown, starter, prompt.tag, prompt.file)
            })
            .collect();
        (listed, removed_prompt_starters(files))
    }

    #[test]
    fn compares_a_starter_in_the_language_it_was_edited_in() {
        let none = BoardPromptFiles {
            team: Vec::new(),
            local: Vec::new(),
        };
        let shown = resolve_board_prompts(&none, Locale::De).swap_remove(0);
        assert_ne!(shown.name, PROMPT_STARTERS[0].name.english());
        let update = BoardPromptChange::Update {
            prompt: BoardPromptInput {
                id: shown.id,
                name: shown.name,
                body: shown.body,
                icon: shown.icon,
            },
            scope: None,
            position: None,
        };
        let result = apply_board_prompt_change(&none, &update, Locale::De);
        assert_eq!(
            result,
            BoardPromptChangeResult::Ok {
                ok: Is,
                files: none
            }
        );
    }

    proptest! {
        /// A list that was read once reads the same again.
        #[test]
        fn normalizes_only_once(names in proptest::collection::vec("[ a-c\u{130}\u{1f600}]{0,4}", 0..6)) {
            let entries: Vec<Value> = names
                .iter()
                .map(|name| serde_json::json!({ "name": name, "message": "x" }))
                .collect();
            let once = normalize_board_prompt_entries(&Value::Array(entries));
            let again = normalize_board_prompt_entries(&serde_json::to_value(&once).unwrap());
            prop_assert_eq!(once, again);
        }
    }
}
