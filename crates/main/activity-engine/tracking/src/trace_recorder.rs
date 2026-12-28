//! Writes down, in a development build, when each session's terminal printed and what its status reported,
//! so a wrong activity can be looked into afterwards.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use kangentic_shared_types::{Number, SessionUsage};
use serde::Serialize;

use crate::timers::Clock;

/// A trace file is turned over when it reaches this size.
pub const TRACE_FILE_MAX_BYTES: u64 = 10 * 1024 * 1024;

const TERMINAL_FILE: &str = "pty-chunks.jsonl";
const STATUS_FILE: &str = "status-deltas.jsonl";

/// The queue that writes the app's log files (`src/main/diagnostics/async-file-queue.ts`).
pub trait TraceFiles {
    /// Adds `line` to the file later, and turns the file over first when it is `max_bytes` long.
    fn append_with_rotation(&self, file: &Path, line: String, max_bytes: u64);

    /// Forgets how long the file was.
    fn reset_rotation(&self, file: &Path);

    /// Deletes the file and the one it was turned over to. That neither is there is no failure, and any
    /// failure is ignored.
    fn delete(&self, file: &Path);
}

#[derive(Serialize)]
struct TerminalLine {
    ts: Number,
    length: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusLine<'usage> {
    ts: Number,
    model: &'usage str,
    input_tokens: Number,
    output_tokens: Number,
}

/// One recorder for all sessions. It does nothing in a release build.
pub struct TraceRecorder {
    clock: Rc<dyn Clock>,
    files: Rc<dyn TraceFiles>,
    development: bool,
    folders: RefCell<HashMap<String, PathBuf>>,
}

impl TraceRecorder {
    #[must_use]
    pub fn new(clock: Rc<dyn Clock>, files: Rc<dyn TraceFiles>, development: bool) -> Self {
        Self {
            clock,
            files,
            development,
            folders: RefCell::default(),
        }
    }

    /// Starts new traces for the session in `folder`.
    pub fn set_session_folder(&self, session_id: &str, folder: &Path) {
        if !self.development {
            return;
        }
        self.folders
            .borrow_mut()
            .insert(session_id.to_owned(), folder.to_owned());
        for name in [TERMINAL_FILE, STATUS_FILE] {
            let file = folder.join(name);
            self.files.delete(&file);
            self.files.reset_rotation(&file);
        }
    }

    /// Ends the session's traces. The files stay.
    pub fn clear_session_folder(&self, session_id: &str) {
        let Some(folder) = self.folders.borrow_mut().remove(session_id) else {
            return;
        };
        for name in [TERMINAL_FILE, STATUS_FILE] {
            self.files.reset_rotation(&folder.join(name));
        }
    }

    /// The session's terminal printed `length` UTF-16 units.
    pub fn terminal_output(&self, session_id: &str, length: usize) {
        self.record(session_id, TERMINAL_FILE, |ts| TerminalLine { ts, length });
    }

    /// The session's agent reported `usage`.
    pub fn status(&self, session_id: &str, usage: &SessionUsage) {
        self.record(session_id, STATUS_FILE, |ts| StatusLine {
            ts,
            model: &usage.model.id,
            input_tokens: usage.context_window.total_input_tokens,
            output_tokens: usage.context_window.total_output_tokens,
        });
    }

    fn record<Line: Serialize>(
        &self,
        session_id: &str,
        name: &str,
        line: impl FnOnce(Number) -> Line,
    ) {
        let Some(file) = self
            .folders
            .borrow()
            .get(session_id)
            .map(|folder| folder.join(name))
        else {
            return;
        };
        if let Ok(mut line) = serde_json::to_string(&line(self.clock.now_ms().into())) {
            line.push('\n');
            self.files
                .append_with_rotation(&file, line, TRACE_FILE_MAX_BYTES);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timers::ManualClock;
    use kangentic_shared_types::{SessionUsageContextWindow, SessionUsageCost, SessionUsageModel};

    #[derive(Default)]
    struct Files(RefCell<Vec<String>>);

    impl Files {
        fn note(&self, what: &str, file: &Path) {
            let name = file.file_name().unwrap().to_str().unwrap();
            let folder = file.parent().unwrap().to_str().unwrap();
            self.0.borrow_mut().push(format!("{what} {folder} {name}"));
        }
    }

    impl TraceFiles for Files {
        fn append_with_rotation(&self, file: &Path, line: String, max_bytes: u64) {
            assert_eq!(max_bytes, 10_485_760);
            self.note(&line, file);
        }

        fn reset_rotation(&self, file: &Path) {
            self.note("reset", file);
        }

        fn delete(&self, file: &Path) {
            self.note("delete", file);
        }
    }

    fn usage() -> SessionUsage {
        let count = |value: f64| Number::new(value);
        SessionUsage {
            context_window: SessionUsageContextWindow {
                used_percentage: count(1.0),
                used_tokens: count(2.0),
                cache_tokens: count(3.0),
                total_input_tokens: count(1200.0),
                total_output_tokens: count(34.0),
                context_window_size: count(6.0),
            },
            cost: SessionUsageCost {
                total_cost_usd: count(0.5),
                total_duration_ms: count(7.0),
            },
            model: SessionUsageModel {
                id: "model-one".to_owned(),
                display_name: "Model one".to_owned(),
                effort: None,
                reported_by_agent: None,
            },
            session_id: None,
            transcript_path: None,
            rate_limits: None,
            tool_call_count: None,
            first_capture_session_id: None,
        }
    }

    fn drive(development: bool) -> Vec<String> {
        let (clock, timers) = ManualClock::with_timers();
        let files = Rc::new(Files::default());
        let recorder = TraceRecorder::new(clock.clone(), files.clone(), development);
        recorder.terminal_output("one", 5);
        recorder.set_session_folder("one", Path::new("traces"));
        clock.advance(&timers, 1500);
        recorder.terminal_output("one", 5);
        recorder.status("one", &usage());
        recorder.status("two", &usage());
        recorder.clear_session_folder("one");
        recorder.clear_session_folder("one");
        recorder.terminal_output("one", 5);
        files.0.take()
    }

    #[test]
    fn a_session_is_traced_between_its_start_and_its_end() {
        assert_eq!(
            drive(true),
            [
                "delete traces pty-chunks.jsonl",
                "reset traces pty-chunks.jsonl",
                "delete traces status-deltas.jsonl",
                "reset traces status-deltas.jsonl",
                "{\"ts\":1500,\"length\":5}\n traces pty-chunks.jsonl",
                "{\"ts\":1500,\"model\":\"model-one\",\"inputTokens\":1200,\"outputTokens\":34}\n traces status-deltas.jsonl",
                "reset traces pty-chunks.jsonl",
                "reset traces status-deltas.jsonl",
            ]
        );
    }

    #[test]
    fn a_release_build_writes_nothing() {
        assert!(drive(false).is_empty());
    }
}
