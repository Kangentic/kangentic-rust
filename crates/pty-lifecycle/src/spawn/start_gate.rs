//! What a preview of the port asks before a session starts. 0.74.0 has nothing like it, and every other app has no gate.

/// A start that is about to happen, with the command that its terminal will run.
#[derive(Clone, Copy)]
pub struct AskedStart<'a> {
    pub session_id: &'a str,
    pub shell: &'a str,
    /// `None` for a plain terminal.
    pub command: Option<&'a str>,
    pub has_agent: bool,
    /// Whether it is on another computer.
    pub is_remote: bool,
    /// Whether an earlier session still has its terminal.
    pub is_running: &'a dyn Fn(&str) -> bool,
}

pub trait StartGate {
    /// Why this one may not start. `None` lets it, and counts it as started.
    fn refusal(&self, start: AskedStart<'_>) -> Option<String>;
}
