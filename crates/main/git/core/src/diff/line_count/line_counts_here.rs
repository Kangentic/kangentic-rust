//! The worker that counts lines without a process of its own, for the client in `line_count_client.rs`.

use std::sync::Arc;

use kangentic_agent_common::files::SystemFiles;
use tokio::sync::mpsc;

use crate::diff::line_count::line_count_client::{
    LineCountChild, LineCountEvent, StartedLineCountWorker,
};
use crate::diff::line_count::line_count_worker::{LineCountRequest, LineCountWorker};

/// The worker that counts lines, on the threads of this program and not in a process of its own.
struct CountsHere {
    worker: LineCountWorker,
    events: mpsc::UnboundedSender<LineCountEvent>,
}

/// Starts it.
#[must_use]
pub fn start_line_counts() -> StartedLineCountWorker {
    let (events, receiver) = mpsc::unbounded_channel();
    let answers = events.clone();
    let post = Arc::new(move |reply| {
        // Fails when nobody waits for a count any more.
        let _ = answers.send(LineCountEvent::Message(reply));
    });
    StartedLineCountWorker {
        child: Arc::new(CountsHere {
            worker: LineCountWorker::new(Arc::new(SystemFiles), post),
            events,
        }),
        events: receiver,
        stderr: None,
    }
}

impl LineCountChild for CountsHere {
    fn post(&self, request: LineCountRequest) {
        if self.worker.receive(request).is_break() {
            self.kill();
        }
    }

    fn kill(&self) {
        let _ = self.events.send(LineCountEvent::Exit(Some(0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::line_count::line_count_worker::{LineCountEntry, LineCountReply};

    #[tokio::test]
    async fn counts_a_file_and_ends_when_it_is_told_to() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("two lines.txt");
        std::fs::write(&file, "one\ntwo\n").unwrap();
        let paths = vec![file.display().to_string()];
        let mut started = start_line_counts();
        started.child.post(LineCountRequest::Count { id: 7, paths });
        let entries = vec![LineCountEntry {
            insertions: 2,
            binary: false,
        }];
        let counted = LineCountEvent::Message(LineCountReply::Result { id: 7, entries });
        assert_eq!(started.events.recv().await, Some(counted));

        // A stop is an end without an error, or the client takes it for a crash and starts another one.
        started.child.post(LineCountRequest::Shutdown);
        assert_eq!(
            started.events.recv().await,
            Some(LineCountEvent::Exit(Some(0)))
        );
        started.child.kill();
        assert_eq!(
            started.events.recv().await,
            Some(LineCountEvent::Exit(Some(0)))
        );
    }
}
