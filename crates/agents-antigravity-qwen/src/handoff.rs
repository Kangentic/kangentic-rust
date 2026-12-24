//! What this crate takes from `src/main/agent/handoff/transcript-cleanup.ts`, which another crate owns.

use kangentic_agent_common::js_regex::JsRegex;

/// The cleanup every agent's terminal text gets.
pub trait HandoffText {
    /// `filterNoiseLines(lines, agentPatterns)`: the lines that match neither the shared patterns nor these.
    fn filter_noise_lines<'text>(
        &self,
        lines: Vec<&'text str>,
        agent_patterns: &[JsRegex],
    ) -> Vec<&'text str>;

    /// `finalizeTranscript(text)`. `None` when nothing is left.
    fn finalize_transcript(&self, text: &str) -> Option<String>;
}
