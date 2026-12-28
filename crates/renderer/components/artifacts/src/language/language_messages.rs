//! `LANGUAGE_PROMPT_MESSAGES`: every language the app offers has these, so the first start can ask in it.

use kangentic_i18n::{Message, msg};

pub const SUGGESTION_QUESTION: Message =
    msg!("Change the display language to {language}?", context: "Display language prompt");
pub const CHANGE_AND_RESTART: Message =
    msg!("Change and restart", context: "Display language prompt");
pub const SWITCH_TITLE: Message = msg!("Switch to {language}?", context: "Display language prompt");
pub const RESTART_MESSAGE: Message =
    msg!("Kangentic restarts to change the language.", context: "Display language prompt");
pub const CANCEL: Message = msg!("Cancel", context: "Display language prompt");
pub const RESTART_NOW: Message = msg!("Restart now", context: "Display language prompt");
