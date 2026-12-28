//! Starts the worker's process for the app, and passes the messages between them. One JSON object a line goes in and
//! comes out.

use std::ffi::OsString;
use std::future::poll_fn;
use std::io;
use std::path::PathBuf;
use std::pin::pin;
use std::process::{ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::shared::child_env::process_environment;
use kangentic_retrieval_index::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerLauncher, RetrievalWorkerProcess, StartedRetrievalWorker,
};
use kangentic_retrieval_index::worker_messages::ToWorkerMessage;
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWriteExt as _, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::lock;

/// How long a worker that ended may still be read, when something it started holds its output open.
const LAST_LINES: Duration = Duration::from_millis(250);

/// The program that calls [`run_search_worker`](crate::worker::process::run_search_worker). It has to find the same
/// data folder as the app, or it refuses to start.
#[derive(Debug, Clone)]
pub struct SearchWorkerProgram {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// What passes the messages on. The app starts a worker again from any thread.
    pub runtime: Handle,
    /// Whether a worker that hangs is killed. Without it its input is closed, and then it ends itself.
    pub kills: bool,
}

impl RetrievalWorkerLauncher for SearchWorkerProgram {
    fn launch(&self) -> io::Result<StartedRetrievalWorker> {
        let _entered = self.runtime.enter();
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            // The homes of the agents may not be the ones this process was started with.
            .env_clear()
            .envs(process_environment())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(self.kills);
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
            messages: Mutex::new(Some(messages)),
            kills: self.kills,
        });
        tokio::spawn(write_messages(input, waiting));
        tokio::spawn(read_messages(output, end_of(Arc::clone(&process)), events));
        Ok(StartedRetrievalWorker {
            process,
            events: received,
            stderr,
        })
    }
}

struct RealProcess {
    child: Mutex<Child>,
    /// The worker's input closes once this is gone and what waits is written.
    messages: Mutex<Option<mpsc::UnboundedSender<ToWorkerMessage>>>,
    kills: bool,
}

impl RetrievalWorkerProcess for RealProcess {
    fn post(&self, message: ToWorkerMessage) {
        if let Some(messages) = &*lock(&self.messages) {
            let _ = messages.send(message);
        }
    }

    fn kill(&self) {
        lock(&self.messages).take();
        if !self.kills {
            return;
        }
        // It fails for a process that has ended.
        let _ = lock(&self.child).start_kill();
    }
}

async fn write_messages(
    mut input: ChildStdin,
    mut messages: mpsc::UnboundedReceiver<ToWorkerMessage>,
) {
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

/// Waits until the process ended, and answers its code. The lock is held only while it is asked, so a kill never waits.
async fn end_of(process: Arc<RealProcess>) -> Option<i64> {
    let status = poll_fn(|context| {
        let mut child = lock(&process.child);
        let mut waiting = pin!(child.wait());
        waiting.as_mut().poll(context)
    });
    status.await.ok().and_then(exit_code)
}

/// Passes on what the worker writes, and at last that it ended.
async fn read_messages(
    output: impl AsyncRead + Unpin,
    end: impl Future<Output = Option<i64>>,
    events: mpsc::UnboundedSender<RetrievalWorkerEvent>,
) {
    let mut lines = BufReader::new(output).split(b'\n');
    let mut end = pin!(end);
    let pass_on = |line: &[u8]| {
        // A line that is no message is dropped, as in the original.
        if let Ok(message) = serde_json::from_slice(line) {
            let _ = events.send(RetrievalWorkerEvent::Message(message));
        }
    };
    let exit_code = loop {
        tokio::select! {
            biased;
            line = lines.next_segment() => match line {
                Ok(Some(line)) => pass_on(&line),
                _ => break end.await,
            },
            exit_code = &mut end => {
                while let Ok(Ok(Some(line))) = timeout(LAST_LINES, lines.next_segment()).await {
                    pass_on(&line);
                }
                break exit_code;
            }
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

#[cfg(test)]
mod tests {
    use std::future::ready;

    use kangentic_retrieval_index::worker_messages::FromWorkerMessage;

    use super::*;

    /// On Windows a program the worker started can hold its output open.
    #[tokio::test(start_paused = true)]
    async fn an_output_that_stays_open_does_not_hide_the_end() {
        let (output, mut worker) = tokio::io::duplex(1024);
        worker
            .write_all(b"{\"type\":\"ready\"}\nno message\n")
            .await
            .unwrap();
        let (events, mut received) = mpsc::unbounded_channel();
        read_messages(output, ready(Some(3)), events).await;
        let told = [
            received.recv().await,
            received.recv().await,
            received.recv().await,
        ];
        let expected = [
            Some(RetrievalWorkerEvent::Message(FromWorkerMessage::Ready)),
            Some(RetrievalWorkerEvent::Exited(Some(3))),
            None,
        ];
        assert_eq!(told, expected);
        drop(worker);
    }
}
