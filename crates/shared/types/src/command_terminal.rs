//! The Command Terminal.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Number, OrUnknown};

/// Where the Command Terminal panel sits: fractions (0..1) of the area between the title bar and
/// the status bar, plus whether it fills that area.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CommandTerminalPanelGeometry {
    pub x: Number,
    pub y: Number,
    pub w: Number,
    pub h: Number,
    pub maximized: bool,
}

string_enum! {
    /// The panel's grid shapes, each with a place of its own: one terminal, two side by side, and
    /// three or four in two columns by two rows, which share a minimum.
    pub enum CommandTerminalPanelShape {
        One = "one",
        Two = "two",
        Grid = "grid",
    }
}

/// The panel's place for each grid shape that has one.
pub type CommandTerminalPanelPlaces =
    IndexMap<OrUnknown<CommandTerminalPanelShape>, CommandTerminalPanelGeometry>;

/// One earlier conversation a project's Command Terminals held, for the panel's Earlier list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalHistoryEntry {
    pub agent_session_id: String,
    /// The terminal's name when it ended, or null if it was never named.
    #[serde(deserialize_with = "required")]
    pub label: Option<String>,
    /// The first thing typed into the conversation, on one line, or null.
    #[serde(deserialize_with = "required")]
    pub first_prompt: Option<String>,
    pub agent_name: String,
    /// UTC ISO time the conversation ended.
    pub ended_at: String,
}

/// One conversation whose transcript matched a search of the Earlier list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalHistorySearchHit {
    pub agent_session_id: String,
    /// The transcript around the best match, on one line.
    pub snippet: String,
    /// Where the match sits in `snippet`; equal when no word could be placed.
    pub match_start: Number,
    pub match_end: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandTerminalHistorySearchResult {
    /// Knowledge Graph indexing is off, so no conversation text was searched.
    pub indexing_off: bool,
    /// Best match first, one per conversation.
    pub hits: Vec<CommandTerminalHistorySearchHit>,
}

/// What is saved: the width the user dragged to, and whether the rail is folded.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CommandTerminalRailState {
    pub width: Number,
    pub collapsed: bool,
}

/// How wide the Command Terminal's rail starts.
pub const COMMAND_RAIL_DEFAULT_WIDTH_PX: Number = Number::new(300.0);
