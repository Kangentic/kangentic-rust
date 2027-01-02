//! The status records an agent writes to its terminal: `ESC ] 7501 ; state=working:app=codex ESC \`.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::{
    AgentStartupScreen, EventType, IdleReason, Number, PermissionWaitKind, ProgramStatusFacts,
    ProgramStatusFactsLastScreen, ProgramStatusFactsWorking, ProgramStatusState, PromptReason,
    SessionEvent, StringEnum,
};

use crate::js;

const OSC_PROGRAM_STATUS_PREFIX: &str = "\x1b]7501;";
const DEFAULT_MAX_CARRY: usize = 4096;

/// One record's fields, in order.
pub type ProgramStatusFields = IndexMap<String, String>;

fn fields_of(body: &str) -> ProgramStatusFields {
    body.split(':')
        .filter_map(|field| field.split_once('='))
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

/// What one text holds: its whole records, and then either a record with no end or plain text.
struct Scan<'text> {
    records: Vec<ProgramStatusFields>,
    unterminated: Option<&'text str>,
    rest: &'text str,
}

fn scan(text: &str) -> Scan<'_> {
    let mut records = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(OSC_PROGRAM_STATUS_PREFIX) {
        let body = &rest[start + OSC_PROGRAM_STATUS_PREFIX.len()..];
        let ends = [("\x1b\\", body.find("\x1b\\")), ("\x07", body.find('\x07'))];
        let first = ends
            .iter()
            .filter_map(|(mark, index)| Some(((*index)?, mark.len())))
            .min();
        let Some((end, mark_length)) = first else {
            return Scan {
                records,
                unterminated: Some(&rest[start..]),
                rest: "",
            };
        };
        records.push(fields_of(&body[..end]));
        rest = &body[end + mark_length..];
    }
    Scan {
        records,
        unterminated: None,
        rest,
    }
}

/// Every whole record in the text.
#[must_use]
pub fn program_status_records(text: &str) -> Vec<ProgramStatusFields> {
    scan(text).records
}

/// How one agent uses the records.
#[derive(Debug, Clone, Default)]
pub struct ProgramStatusParserOptions {
    /// What a `blocked` record's `kind` waits for.
    pub wait_kinds: IndexMap<String, PermissionWaitKind>,
    /// The states that end a wait nobody answered.
    pub settled_states: IndexSet<String>,
    /// A record with an `id` is about a dialog of the agent's own, not about its turn.
    pub ignores_records_with_id: bool,
    /// Which first screen such an `id` names.
    pub dialog_screens: IndexMap<String, AgentStartupScreen>,
    /// How long a record with no end may get before it is dropped. 4,096 UTF-16 units unless set.
    pub max_carry: Option<usize>,
}

/// Reads one session's output, chunk by chunk.
#[derive(Debug)]
pub struct ProgramStatusParser {
    options: ProgramStatusParserOptions,
    carry: String,
    waiting: bool,
    facts: ProgramStatusFacts,
}

impl ProgramStatusParser {
    #[must_use]
    pub fn new(options: ProgramStatusParserOptions) -> Self {
        Self {
            options,
            carry: String::new(),
            waiting: false,
            facts: ProgramStatusFacts {
                working: ProgramStatusFactsWorking::NoRecords,
                last_screen: ProgramStatusFactsLastScreen::Unknown,
            },
        }
    }

    /// The events the chunk's records mean, all at the time `now`.
    pub fn parse_telemetry(&mut self, data: &str, now: Number) -> Vec<SessionEvent> {
        if self.carry.is_empty() && !data.contains('\x1b') {
            return Vec::new();
        }
        let text = std::mem::take(&mut self.carry) + data;
        let Scan {
            records,
            unterminated,
            rest,
        } = scan(&text);
        if let Some(unterminated) = unterminated {
            let max_carry = self.options.max_carry.unwrap_or(DEFAULT_MAX_CARRY);
            if js::length(unterminated) <= max_carry {
                unterminated.clone_into(&mut self.carry);
            }
        } else if let Some(tail) = rest.rfind('\x1b').map(|start| &rest[start..])
            && OSC_PROGRAM_STATUS_PREFIX.starts_with(tail)
        {
            tail.clone_into(&mut self.carry);
        }
        let mut events = Vec::new();
        for fields in &records {
            self.note_facts(fields);
            events.extend(self.event_for(fields, now));
        }
        events
    }

    /// What the records said over the whole session.
    #[must_use]
    pub const fn status_facts(&self) -> &ProgramStatusFacts {
        &self.facts
    }

    fn note_facts(&mut self, fields: &ProgramStatusFields) {
        let state = fields.get("state").map_or("", String::as_str);
        if state.is_empty() || state == "clear" {
            return;
        }
        let worked = self.facts.working == ProgramStatusFactsWorking::Yes;
        let (working, last_screen) = if let Some(dialog) = self.dialog_id(fields) {
            if state != "blocked" {
                return;
            }
            let screen = self.options.dialog_screens.get(dialog);
            let screen = screen.map_or(ProgramStatusFactsLastScreen::StartupDialog, |screen| {
                last_screen_named(screen.as_str())
            });
            (worked, screen)
        } else {
            let known = ProgramStatusState::from_text(state);
            let screen = known.map_or(ProgramStatusFactsLastScreen::Unknown, |state| {
                last_screen_named(state.as_str())
            });
            (worked || state == "working", screen)
        };
        self.facts = ProgramStatusFacts {
            working: if working {
                ProgramStatusFactsWorking::Yes
            } else {
                ProgramStatusFactsWorking::No
            },
            last_screen,
        };
    }

    fn dialog_id<'fields>(&self, fields: &'fields ProgramStatusFields) -> Option<&'fields str> {
        fields
            .get("id")
            .filter(|_| self.options.ignores_records_with_id)
            .map(String::as_str)
    }

    fn event_for(&mut self, fields: &ProgramStatusFields, now: Number) -> Option<SessionEvent> {
        if self.dialog_id(fields).is_some() {
            return None;
        }
        let state = fields.get("state").map_or("", String::as_str);
        if state == "blocked" {
            self.waiting = true;
            let kind = fields.get("kind").map_or("", String::as_str);
            return Some(SessionEvent {
                detail: Some(IdleReason::Permission.as_str().to_owned()),
                wait_kind: self.options.wait_kinds.get(kind).map(|kind| (*kind).into()),
                ..event(EventType::Idle, now)
            });
        }
        if !self.waiting {
            return None;
        }
        if state == "working" {
            self.waiting = false;
            return Some(SessionEvent {
                detail: Some(PromptReason::PtyActivity.as_str().to_owned()),
                ..event(EventType::Prompt, now)
            });
        }
        if !state.is_empty() && self.options.settled_states.contains(state) {
            self.waiting = false;
            return Some(event(EventType::Interrupted, now));
        }
        None
    }
}

/// Every startup screen and every state is a last screen of the same name.
fn last_screen_named(name: &str) -> ProgramStatusFactsLastScreen {
    ProgramStatusFactsLastScreen::from_text(name).unwrap_or(ProgramStatusFactsLastScreen::Unknown)
}

fn event(kind: EventType, now: Number) -> SessionEvent {
    SessionEvent {
        ts: now,
        r#type: kind.into(),
        tool: None,
        detail: None,
        tool_id: None,
        subagent_id: None,
        plan_mode: None,
        no_activity_hold: None,
        expires_after_ms: None,
        urls: None,
        urls_title: None,
        urls_missing: None,
        launches_subagent: None,
        detail_is_command: None,
        shell_output_path: None,
        wait_kind: None,
        cost_usd: None,
        input_tokens: None,
        output_tokens: None,
    }
}
