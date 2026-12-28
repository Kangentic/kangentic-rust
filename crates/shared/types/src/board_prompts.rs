//! Saved prompts and the prompts menu.

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};

use crate::text_enum::string_enum;
use crate::{Is, Number, OrUnknown};

string_enum! {
    pub enum BoardPromptSendResultOutcome {
        Sent = "sent",
        Held = "held",
    }
}

/// What sending a saved prompt did. 'sent' pasted it into the running agent; 'held' kept it for the
/// task's next agent, since none was running.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BoardPromptSendResult {
    pub outcome: BoardPromptSendResultOutcome,
}

/// Prompts saved before #1403, in this computer's project settings (`.kangentic/config.json`,
/// `boardPrompts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LegacyBoardPrompt {
    pub id: String,
    pub name: String,
    pub body: String,
    pub icon: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LegacyBoardPromptLibraryBuiltIn {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyBoardPromptLibrary {
    pub custom: Vec<LegacyBoardPrompt>,
    /// What the user changed on the old built-in, Plan a workflow.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub built_in: Option<LegacyBoardPromptLibraryBuiltIn>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<String>>,
}

/// A prompt of the user's own.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OwnPromptEntry {
    pub id: String,
    pub name: String,
    pub message: String,
    pub icon: Option<String>,
    /// Made by an edit or from an older library, and not cleaned since. The original then writes `icon` before `message`.
    #[serde(skip)]
    pub is_as_edited: bool,
}

impl Serialize for OwnPromptEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let fields = 3 + usize::from(self.icon.is_some());
        let mut entry = serializer.serialize_struct("OwnPromptEntry", fields)?;
        entry.serialize_field("id", &self.id)?;
        entry.serialize_field("name", &self.name)?;
        if self.is_as_edited {
            if let Some(icon) = &self.icon {
                entry.serialize_field("icon", icon)?;
            }
            entry.serialize_field("message", &self.message)?;
        } else {
            entry.serialize_field("message", &self.message)?;
            if let Some(icon) = &self.icon {
                entry.serialize_field("icon", icon)?;
            }
        }
        entry.end()
    }
}

string_enum! {
    pub enum PromptStarterId {
        ReviewBoard = "review-board",
        RightSizeModels = "right-size-models",
        ReviewBacklog = "review-backlog",
        SuggestPrompts = "suggest-prompts",
    }
}

/// A starter, holding only what differs from the shipped one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StarterPromptEntry {
    pub starter: OrUnknown<PromptStarterId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub removed: Option<bool>,
}

/// A saved prompt. An entry with a `starter` is a starter, whatever else it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BoardPromptEntry {
    StarterPromptEntry(StarterPromptEntry),
    OwnPromptEntry(OwnPromptEntry),
}

/// The `prompts` list of each board file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardPromptFiles {
    pub team: Vec<BoardPromptEntry>,
    pub local: Vec<BoardPromptEntry>,
}

/// A prompt as an editor or a tool hands it in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardPromptInput {
    pub id: String,
    pub name: String,
    pub body: String,
    pub icon: String,
}

string_enum! {
    /// Which board file a prompt is saved in: Team is `kangentic.json`, Personal
    /// `kangentic.local.json`.
    pub enum BoardPromptScope {
        Team = "team",
        Personal = "personal",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum BoardPromptChange {
    Create {
        prompt: BoardPromptInput,
        scope: BoardPromptScope,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<Number>,
    },
    Update {
        prompt: BoardPromptInput,
        #[serde(skip_serializing_if = "Option::is_none")]
        scope: Option<BoardPromptScope>,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<Number>,
    },
    Delete {
        id: String,
    },
    Reorder {
        ids: Vec<String>,
    },
    AddStarter {
        starter_id: OrUnknown<PromptStarterId>,
    },
}

string_enum! {
    pub enum BoardPromptChangeResultInvalidReason {
        Invalid = "invalid",
    }
}

string_enum! {
    pub enum BoardPromptChangeResultDuplicateNameReason {
        DuplicateName = "duplicate-name",
    }
}

string_enum! {
    pub enum BoardPromptChangeResultStaleReason {
        Stale = "stale",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum BoardPromptChangeResult {
    Ok {
        ok: Is<true>,
        files: BoardPromptFiles,
    },
    Invalid {
        ok: Is<false>,
        reason: BoardPromptChangeResultInvalidReason,
    },
    DuplicateName {
        ok: Is<false>,
        reason: BoardPromptChangeResultDuplicateNameReason,
        existing_id: String,
    },
    Stale {
        ok: Is<false>,
        reason: BoardPromptChangeResultStaleReason,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn reads_a_board_file_s_prompts_and_writes_them_as_the_original_does() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "saved-prompts") {
            let entries: Vec<BoardPromptEntry> =
                serde_json::from_str(&case.argument::<String>(0)).unwrap();
            case.assert_returns(&serde_json::to_string(&entries).unwrap());
        }
    }
}
