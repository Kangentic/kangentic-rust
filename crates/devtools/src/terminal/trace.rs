//! Keeps the trace of the terminals on disk, so it outlives the app.
//!
//! The trace itself, the last 300 things that happened to a terminal, belongs to the sessions. Every entry is
//! also a line of `logs/terminal-trace.jsonl`.

use std::sync::Arc;

use jiff::Timestamp;
use kangentic_agent_common::Platform;
use kangentic_diagnostics::append_queue::AppendQueue;
use kangentic_shared_domain::js;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const TERMINAL_TRACE_FILE_NAME: &str = "terminal-trace.jsonl";
pub const TERMINAL_TRACE_MAX_BYTES: u64 = 8 * 1024 * 1024;

/// Which list an entry is in. The window keeps one of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalTraceSource {
    Main,
}

/// Which process wrote an entry down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TerminalTraceProcess {
    Main,
    PtyHost,
}

/// Something that happened to a terminal: `TerminalTraceEvent` of `terminal-trace.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTraceEvent {
    /// Milliseconds since 1970.
    pub ts: i64,
    pub source: TerminalTraceSource,
    pub process: TerminalTraceProcess,
    pub session_id: String,
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<Map<String, Value>>,
}

/// Hears every entry the trace keeps.
pub type TerminalTraceListener = Arc<dyn Fn(&TerminalTraceEvent) + Send + Sync>;

/// `terminalTraceFilePath(configDir)`
#[must_use]
pub fn terminal_trace_file_path(config_dir: &str, platform: Platform) -> String {
    platform.join(&[config_dir, "logs", TERMINAL_TRACE_FILE_NAME])
}

/// `formatTerminalTraceLine(entry)`, with its line end.
#[must_use]
pub fn format_terminal_trace_line(entry: &TerminalTraceEvent) -> String {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Line<'entry> {
        ts: String,
        process: TerminalTraceProcess,
        session_id: &'entry str,
        event: &'entry str,
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<&'entry Map<String, Value>>,
    }
    let line = Line {
        ts: js::to_iso_string(Timestamp::from_millisecond(entry.ts).unwrap_or_default()),
        process: entry.process,
        session_id: &entry.session_id,
        event: &entry.event,
        detail: entry.detail.as_ref(),
    };
    let line = serde_json::to_value(line).unwrap_or_default();
    format!("{}\n", js::stringify(&line))
}

/// `createTerminalTracePersistListener(filePath, maxBytes)`
#[must_use]
pub fn persist_terminal_trace(
    queue: AppendQueue,
    file_path: String,
    max_bytes: u64,
) -> TerminalTraceListener {
    Arc::new(move |entry| {
        queue.append_with_rotation(&file_path, format_terminal_trace_line(entry), max_bytes);
    })
}

/// The cases of `tests/unit/terminal-trace-persist.test.ts` that need a file.
#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_agent_common::files::SystemFiles;
    use serde_json::json;
    use std::fs;
    use tokio::runtime::Handle;

    fn entry(event: &str) -> TerminalTraceEvent {
        TerminalTraceEvent {
            ts: 1_788_048_000_000,
            source: TerminalTraceSource::Main,
            process: TerminalTraceProcess::PtyHost,
            session_id: "session-1".to_owned(),
            event: event.to_owned(),
            detail: json!({ "toCols": 210 }).as_object().cloned(),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn adds_to_the_lines_of_an_earlier_run_and_turns_the_file_over_at_its_limit() {
        let folder = tempfile::tempdir().unwrap();
        let config_dir = folder.path().to_string_lossy();
        let path = terminal_trace_file_path(&config_dir, Platform::current());
        fs::create_dir_all(folder.path().join("logs")).unwrap();
        fs::write(&path, "{\"earlier\":true}\n").unwrap();
        let queue = AppendQueue::new(Arc::new(SystemFiles), Handle::current());
        let line = format_terminal_trace_line(&entry("first"));
        let limit = line.len() as u64 + 20;
        let listener = persist_terminal_trace(queue.clone(), path.clone(), limit);

        listener(&entry("first"));
        queue.wait_until_written();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{{\"earlier\":true}}\n{line}")
        );

        listener(&entry("second"));
        queue.wait_until_written();
        let rotated = fs::read_to_string(format!("{path}.1")).unwrap();
        assert_eq!(rotated, format!("{{\"earlier\":true}}\n{line}"));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format_terminal_trace_line(&entry("second"))
        );
    }
}
