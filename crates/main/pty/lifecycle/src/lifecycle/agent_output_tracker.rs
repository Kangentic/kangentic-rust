//! When the agent, and not its shell, first puts text on the screen.

use std::collections::{HashMap, HashSet};

use kangentic_pty_output::buffer::spawn_handoff::{
    find_spawn_handoff_clear, has_printable_output, strip_ansi_sequences, strip_designation_escapes,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::{carry_for_partial_escape, trailing_partial_escape};

/// How long the launch cover waits for a sign of the agent before the terminal is shown anyway.
pub const AGENT_READY_CEILING_MS: u64 = 15_000;

/// How long a launch may go without a sign of its agent before it is judged like any other. A slow shell runs
/// the typed line late and never loses it.
pub const AGENT_START_CEILING_MS: f64 = 120_000.0;

/// How long a launch may go without its shell running the typed line, unless the output shows that shell
/// stopped. A line that runs at its end still gets its minute before the wait for the agent's session id is over.
pub const UNRUN_LINE_CEILING_MS: f64 = 240_000.0;

struct Watch {
    /// The shell's prompt or banner has arrived.
    shell_text_seen: bool,
    /// The shell ran the typed line, because its clear came after its text.
    handoff_seen: bool,
    /// The start of an escape sequence, held for the next chunk.
    carry: String,
    started_at_ms: f64,
}

fn has_visible_text(text: &str) -> bool {
    strip_ansi_sequences(&strip_designation_escapes(text))
        .chars()
        .any(|character| !js::is_space(character))
}

/// Answers `true` once for each session, at the first text after the clear that the shell writes as it runs
/// the typed line. That text is the agent's, or the shell's error when the agent did not start.
///
/// The host owns it, and reads no clock here.
#[derive(Default)]
pub struct AgentOutputTracker {
    watches: HashMap<String, Watch>,
    finished: HashSet<String>,
}

impl AgentOutputTracker {
    /// Reads the session's next chunk.
    pub fn consume(&mut self, session_id: &str, data: &str, now_ms: f64) -> bool {
        if self.finished.contains(session_id) {
            return false;
        }
        let watch = self
            .watches
            .entry(session_id.to_owned())
            .or_insert_with(|| Watch {
                shell_text_seen: false,
                handoff_seen: false,
                carry: String::new(),
                started_at_ms: now_ms,
            });
        if now_ms - watch.started_at_ms > UNRUN_LINE_CEILING_MS {
            self.finish(session_id);
            return false;
        }
        let combined = std::mem::take(&mut watch.carry) + data;
        let partial = trailing_partial_escape(&combined);
        let complete = &combined[..combined.len() - partial.len()];
        watch.carry = carry_for_partial_escape(partial);

        let mut after_handoff = complete;
        if !watch.handoff_seen {
            let Some(handoff) = find_spawn_handoff_clear(complete, watch.shell_text_seen) else {
                watch.shell_text_seen = watch.shell_text_seen || has_printable_output(complete);
                return false;
            };
            watch.handoff_seen = true;
            after_handoff = &complete[handoff.end..];
        }
        if !has_visible_text(after_handoff) {
            return false;
        }
        self.finish(session_id);
        true
    }

    fn finish(&mut self, session_id: &str) {
        self.watches.remove(session_id);
        self.finished.insert(session_id.to_owned());
    }

    pub fn remove_session(&mut self, session_id: &str) {
        self.watches.remove(session_id);
        self.finished.remove(session_id);
    }

    pub fn clear(&mut self) {
        self.watches.clear();
        self.finished.clear();
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::testing::text::expand;

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Step {
        Data(String, String),
        Advance(f64),
        Remove(String),
        Clear,
    }

    #[test]
    fn stories_match_the_original() {
        compare("agent-output");
    }

    #[test]
    fn a_line_that_runs_within_four_minutes_still_starts_the_agents_output() {
        compare("newer/agent-output-longer-wait");
    }

    fn compare(fixture: &str) {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
            let mut tracker = AgentOutputTracker::default();
            let mut now_ms = 0.0;
            let mut story = Vec::new();
            for step in crate::testing::steps::<Step>(&case) {
                let mut answer = None;
                match step {
                    Step::Data(session_id, data) => {
                        answer = Some(tracker.consume(&session_id, &expand(&data), now_ms));
                    }
                    Step::Advance(milliseconds) => now_ms += milliseconds,
                    Step::Remove(session_id) => tracker.remove_session(&session_id),
                    Step::Clear => tracker.clear(),
                }
                story.push(answer);
            }
            case.assert_returns(&story);
        }
    }
}
