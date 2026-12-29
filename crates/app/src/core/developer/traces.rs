//! What the sessions write down for developers, over the one queue that writes all the app's logs.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use kangentic_activity_tracking::{SystemClock, TraceFiles, TraceRecorder};
use kangentic_diagnostics::append_queue::{AppendQueue, ROTATED_FILE_SUFFIX};
use kangentic_pty_sessions::terminal_trace::TerminalTrace;

use super::TracesOfSessions;
use crate::core::log::Records;

struct QueuedTraces(AppendQueue);

impl TraceFiles for QueuedTraces {
    fn append_with_rotation(&self, file: &Path, line: String, max_bytes: u64) {
        self.0
            .append_with_rotation(&file.to_string_lossy(), line, max_bytes);
    }

    fn reset_rotation(&self, file: &Path) {
        self.0.reset_rotation(&file.to_string_lossy());
    }

    fn delete(&self, file: &Path) {
        let mut older = file.as_os_str().to_owned();
        older.push(ROTATED_FILE_SUFFIX);
        // Neither has to be there. One that stays is old text of a trace that a developer turned on.
        let _ = std::fs::remove_file(file);
        let _ = std::fs::remove_file(PathBuf::from(older));
    }
}

pub fn of_sessions(trace: Rc<TerminalTrace>, records: &Records) -> TracesOfSessions {
    let files = QueuedTraces(records.diagnostics.queue.clone());
    TracesOfSessions {
        trace,
        recorder: Rc::new(TraceRecorder::new(
            Rc::new(SystemClock::default()),
            Rc::new(files),
            true,
        )),
    }
}
