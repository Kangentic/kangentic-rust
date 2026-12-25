//! Starts the worker's process for the app, and passes the messages between them. One JSON object a line goes in and
//! comes out.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_search_index::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerLauncher, RetrievalWorkerProcess, StartedRetrievalWorker,
};
use kangentic_search_index::worker_messages::ToWorkerMessage;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

use crate::lock;

/// How often a worker that closed its output is asked whether it ended.
const EXIT_CHECK: Duration = Duration::from_millis(20);

/// The program that calls [`run_search_worker`](crate::worker::process::run_search_worker). It has to find the same
/// data folder as the app, or it refuses to start.
#[derive(Debug, Clone)]
pub struct SearchWorkerProgram {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

impl RetrievalWorkerLauncher for SearchWorkerProgram {
    fn launch(&self) -> io::Result<StartedRetrievalWorker> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (input, output) = child
            .stdin
            .take()
            .zip(child.stdout.take())
            .ok_or(io::ErrorKind::BrokenPipe)?;
        let stderr = child
            .stderr
            .take()
            .map(|stderr| -> Box<dyn AsyncRead + Send + Unpin> { Box::new(stderr) });
        let (messages, waiting) = mpsc::unbounded_channel();
        let (events, received) = mpsc::unbounded_channel();
        // The app may have stopped listening already.
        let _ = events.send(RetrievalWorkerEvent::Spawned);
        let process = Arc::new(RealProcess {
            child: Mutex::new(child),
            messages,
        });
        tokio::spawn(write_messages(input, waiting));
        tokio::spawn(read_messages(output, events, Arc::clone(&process)));
        Ok(StartedRetrievalWorker {
            process,
            events: received,
            stderr,
        })
    }
}

struct RealProcess {
    child: Mutex<Child>,
    messages: mpsc::UnboundedSender<ToWorkerMessage>,
}

impl RetrievalWorkerProcess for RealProcess {
    fn post(&self, message: ToWorkerMessage) {
        let _ = self.messages.send(message);
    }

    fn kill(&self) {
        // It fails for a process that has ended.
        let _ = lock(&self.child).start_kill();
    }
}

async fn write_messages(mut input: ChildStdin, mut messages: mpsc::UnboundedReceiver<ToWorkerMessage>) {
    while let Some(message) = messages.recv().await {
        let Ok(mut line) = serde_json::to_vec(&message) else {
            continue;
        };
        line.push(b'\n');
        if input.write_all(&line).await.is_err() {
            break;
        }
    }
}

async fn read_messages(
    output: ChildStdout,
    events: mpsc::UnboundedSender<RetrievalWorkerEvent>,
    process: Arc<RealProcess>,
) {
    let mut lines = BufReader::new(output).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        // A line that is no message is dropped, as in the original.
        if let Ok(message) = serde_json::from_slice(&line) {
            let _ = events.send(RetrievalWorkerEvent::Message(message));
        }
    }
    let exit_code = loop {
        // The lock goes before the wait, so a kill never waits for it.
        let status = lock(&process.child).try_wait();
        match status {
            Ok(Some(status)) => break exit_code(status),
            Ok(None) => tokio::time::sleep(EXIT_CHECK).await,
            Err(_) => break None,
        }
    };
    let _ = events.send(RetrievalWorkerEvent::Exited(exit_code));
}

/// The code as Electron gives it: unsigned on Windows, and elsewhere the signal of a process one ended.
#[cfg(windows)]
fn exit_code(status: ExitStatus) -> Option<i64> {
    status.code().map(|code| code.cast_unsigned().into())
}

#[cfg(unix)]
fn exit_code(status: ExitStatus) -> Option<i64> {
    use std::os::unix::process::ExitStatusExt;
    status.code().or_else(|| status.signal()).map(Into::into)
}
