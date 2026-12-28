//! What somebody typed into each session's prompt and did not send.

use std::collections::HashMap;

use kangentic_pty_host::core::PromptDrafts;
use kangentic_pty_host::protocol::WriteOrigin;

const MAX_DRAFT_UNITS: usize = 4096;

const ESCAPE: u16 = 0x1b;
const CTRL_C: u16 = 0x03;
const BACKSPACE: u16 = 0x08;
const DELETE: u16 = 0x7f;
const LINE_FEED: u16 = 0x0a;
const CARRIAGE_RETURN: u16 = 0x0d;
const SPACE: u16 = 0x20;

/// The drafts of every session, in UTF-16 as the original holds them: one backspace takes one unit, so half
/// an emoji can stay behind.
#[derive(Debug, Default)]
pub struct PromptDraftLedger {
    drafts: HashMap<String, Vec<u16>>,
}

impl PromptDrafts for PromptDraftLedger {
    /// Reads what was written to the terminal. What the app wrote adds nothing, and can send or clear.
    fn record(&mut self, session_id: &str, data: &str, origin: WriteOrigin) {
        let mut draft = self.drafts.remove(session_id).unwrap_or_default();
        let data: Vec<u16> = data.encode_utf16().collect();
        let mut index = 0;
        while let Some(&unit) = data.get(index) {
            match unit {
                ESCAPE => index = end_of_escape(&data, index),
                CARRIAGE_RETURN | LINE_FEED | CTRL_C => draft.clear(),
                DELETE | BACKSPACE => drop(draft.pop()),
                ..SPACE => {}
                _ if origin == WriteOrigin::User && draft.len() < MAX_DRAFT_UNITS => {
                    draft.push(unit)
                }
                _ => {}
            }
            index += 1;
        }
        if !draft.is_empty() {
            self.drafts.insert(session_id.to_owned(), draft);
        }
    }

    fn get(&self, session_id: &str) -> Option<String> {
        self.drafts
            .get(session_id)
            .map(|draft| String::from_utf16_lossy(draft))
    }

    fn clear(&mut self, session_id: &str) {
        self.drafts.remove(session_id);
    }
}

/// The last unit of the key sequence that starts at `start`. One that was cut off takes all the rest.
fn end_of_escape(data: &[u16], start: usize) -> usize {
    let last = data.len() - 1;
    match data
        .get(start + 1)
        .copied()
        .and_then(|unit| u8::try_from(unit).ok())
    {
        Some(b'[') => (start + 2..data.len())
            .find(|&index| (0x40..=0x7e).contains(&data[index]))
            .unwrap_or(last),
        Some(b'O') => (start + 2).min(last),
        _ => start,
    }
}
