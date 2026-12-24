//! The real worker process. One JSON object a line goes in and comes out.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

use super::parts::{StartedWorker, WorkerEvent, WorkerLauncher, WorkerProcess, WorkerStderr};
use crate::messages::WorkerRequest;

/// How often a worker that closed its output is asked whether it ended.
const EXIT_CHECK: Duration = Duration::from_millis(20);

/// The program that calls [`crate::worker::run_worker`].
pub struct WorkerProgram {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
}

impl WorkerLauncher for WorkerProgram {
    fn launch(&self) -> io::Result<StartedWorker> {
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
            .map(|stderr| -> WorkerStderr { Box::new(stderr) });
        let (requests, waiting) = mpsc::unbounded_channel();
        let (events, received) = mpsc::unbounded_channel();
        let process = Arc::new(RealProcess {
            id: child.id(),
            child: Mutex::new(child),
            requests,
        });
        tokio::spawn(write_requests(input, waiting));
        tokio::spawn(read_replies(output, events, Arc::clone(&process)));
        Ok(StartedWorker {
            process,
            events: received,
            stderr,
        })
    }
}

struct RealProcess {
    id: Option<u32>,
    child: Mutex<Child>,
    requests: mpsc::UnboundedSender<WorkerRequest>,
}

impl RealProcess {
    fn child(&self) -> MutexGuard<'_, Child> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl WorkerProcess for RealProcess {
    fn id(&self) -> Option<u32> {
        self.id
    }

    fn send(&self, request: WorkerRequest) {
        let _ = self.requests.send(request);
    }

    fn kill(&self) {
        // It fails for a process that has ended.
        let _ = self.child().start_kill();
    }
}

async fn write_requests(mut input: ChildStdin, mut requests: mpsc::UnboundedReceiver<WorkerRequest>) {
    while let Some(request) = requests.recv().await {
        let Ok(mut line) = serde_json::to_vec(&request) else {
            continue;
        };
        line.push(b'\n');
        if input.write_all(&line).await.is_err() {
            break;
        }
    }
}

async fn read_replies(
    output: ChildStdout,
    events: mpsc::UnboundedSender<WorkerEvent>,
    process: Arc<RealProcess>,
) {
    let mut lines = BufReader::new(output).split(b'\n');
    while let Ok(Some(line)) = lines.next_segment().await {
        // A line that is no reply is dropped, as in the original.
        if let Ok(reply) = serde_json::from_slice(&line) {
            let _ = events.send(WorkerEvent::Reply(reply));
        }
    }
    let exit_code = loop {
        // The lock goes before the wait, so a kill never waits for it.
        let status = process.child().try_wait();
        match status {
            Ok(Some(status)) => break exit_code(status),
            Ok(None) => tokio::time::sleep(EXIT_CHECK).await,
            Err(_) => break None,
        }
    };
    let _ = events.send(WorkerEvent::Exited(exit_code));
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
