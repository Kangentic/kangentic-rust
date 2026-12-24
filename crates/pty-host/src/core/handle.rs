//! The core as other threads hold it.

use std::collections::HashSet;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use kangentic_pty_output::buffer::grid::Grid;
use kangentic_remote_link::Later;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::helper_server::PtyCore;
use kangentic_remote_link::link::remote_link::Answer;
use kangentic_remote_link::link::{PortInput, RendererPort};
use kangentic_remote_link::protocol::messages::PtyCommand;
use kangentic_shared_types::ActivityState;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::task::LocalSet;

use super::windows::TerminalSnapshot;
use super::{Core, CoreParts, Mirror};
use crate::lock;
use crate::protocol::{HostCommand, HostRequest};

/// The name of the thread, which its panics are told by.
pub(crate) const CORE_THREAD: &str = "kangentic-pty-host";
/// How long a count of the programs may take, on a thread that is held up.
const COUNT_WAIT: Duration = Duration::from_secs(1);

/// Takes an answer, on the thread of the core.
pub type SendReply = Box<dyn FnOnce(Answer) + Send>;

/// What is said to the core. All of it comes through one queue, so it is heard in the order it was said.
enum Call {
    Command(HostCommand),
    Request(HostRequest, SendReply),
    /// A request whose name and parameters are still JSON.
    JsonRequest(String, Value, SendReply),
    Attach(u64, Arc<dyn RendererPort>),
    Port {
        renderer_id: u64,
        number: u64,
        input: PortInput,
    },
    Snapshot {
        session_id: String,
        settle: bool,
        reply: oneshot::Sender<TerminalSnapshot>,
    },
    LiveChildCount(std::sync::mpsc::Sender<usize>),
    RemoteActivity(String, ActivityState),
    RemoteSessionEnded(String),
    FinalizeTranscripts,
    WaitToExit(Duration, oneshot::Sender<()>),
}

/// `PtyHostCore`, which runs on a thread of its own. Clones speak to the same one. It ends with the last of
/// them, and its terminals with it.
#[derive(Clone)]
pub struct PtyHostCore {
    calls: mpsc::UnboundedSender<Call>,
    mirror: Arc<Mirror>,
}

/// Does each call. Ends when nobody can call any more.
async fn answer_calls<G: Grid + 'static>(
    core: Rc<Core<G>>,
    calls: mpsc::WeakUnboundedSender<Call>,
    mut queue: mpsc::UnboundedReceiver<Call>,
) {
    while let Some(call) = queue.recv().await {
        match call {
            Call::Command(command) => core.handle_command(command),
            Call::Request(request, reply) => core.handle_request(request, reply),
            Call::JsonRequest(method, params, reply) => core.handle_json_request(&method, params, reply),
            Call::Attach(renderer_id, port) => {
                let number = core.attach_port(renderer_id, Arc::clone(&port));
                let calls = calls.clone();
                port.listen(Box::new(move |input| {
                    if let Some(calls) = calls.upgrade() {
                        // A core that is gone has no use for it.
                        let _ = calls.send(Call::Port {
                            renderer_id,
                            number,
                            input,
                        });
                    }
                }));
            }
            Call::Port {
                renderer_id,
                number,
                input,
            } => core.on_port_input(renderer_id, number, input),
            Call::Snapshot {
                session_id,
                settle,
                reply,
            } => {
                let core = Rc::clone(&core);
                tokio::task::spawn_local(async move {
                    // A window that is gone needs none.
                    let _ = reply.send(core.snapshot(&session_id, settle).await);
                });
            }
            Call::LiveChildCount(reply) => drop(reply.send(core.live_child_count())),
            Call::RemoteActivity(session_id, activity) => core.note_remote_activity(&session_id, activity),
            Call::RemoteSessionEnded(session_id) => core.note_session_gone(&session_id),
            Call::FinalizeTranscripts => core.finalize_transcripts(),
            Call::WaitToExit(wait, done) => {
                let core = Rc::clone(&core);
                tokio::task::spawn_local(async move {
                    core.wait_to_exit(wait).await;
                    let _ = done.send(());
                });
            }
        }
    }
}

impl PtyHostCore {
    /// Starts the thread. `build` makes the core's parts there, because most of them never leave it.
    ///
    /// # Errors
    /// The system gave no thread, or the thread could not wait for anything.
    pub fn start<G: Grid + 'static>(
        build: impl FnOnce() -> CoreParts<G> + Send + 'static,
    ) -> io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (core, calls, queue) = Self::with_queue();
        let mirror = Arc::clone(&core.mirror);
        thread::Builder::new()
            .name(CORE_THREAD.to_owned())
            .spawn(move || {
                LocalSet::new().block_on(&runtime, async move {
                    answer_calls(Core::new(build(), mirror), calls, queue).await;
                });
            })?;
        Ok(core)
    }

    fn with_queue() -> (
        Self,
        mpsc::WeakUnboundedSender<Call>,
        mpsc::UnboundedReceiver<Call>,
    ) {
        let (calls, queue) = mpsc::unbounded_channel();
        let weak = calls.downgrade();
        let mirror = Arc::default();
        (Self { calls, mirror }, weak, queue)
    }

    /// Runs the core on the tokio `LocalSet` of the caller.
    #[cfg(test)]
    pub(crate) fn start_here<G: Grid + 'static>(parts: CoreParts<G>) -> (Self, Rc<Core<G>>) {
        let (handle, calls, queue) = Self::with_queue();
        let core = Core::new(parts, Arc::clone(&handle.mirror));
        tokio::task::spawn_local(answer_calls(Rc::clone(&core), calls, queue));
        (handle, core)
    }

    fn call(&self, call: Call) {
        // The core ends only with its last handle, or with a defect that has ended its thread. What a call
        // carries to answer with is dropped then.
        let _ = self.calls.send(call);
    }

    pub fn command(&self, command: HostCommand) {
        self.call(Call::Command(command));
    }

    /// `reply` is called on the core's thread, before anything a started terminal prints is told.
    pub fn request(&self, request: HostRequest, reply: SendReply) {
        self.call(Call::Request(request, reply));
    }

    /// A session's scrollback, and where a window goes on from it. It is asked for now, and waiting only takes the
    /// answer. `None` once the core has ended.
    ///
    /// With `settle` it waits for the redraw after a resize. The resize goes through the app, so a window asks once
    /// the app has had an answer from the host that it sent for after the resize, such as to a `ping`.
    pub fn snapshot(
        &self,
        session_id: &str,
        settle: bool,
    ) -> impl Future<Output = Option<TerminalSnapshot>> + Send + use<> {
        let (reply, answered) = oneshot::channel();
        self.call(Call::Snapshot {
            session_id: session_id.to_owned(),
            settle,
            reply,
        });
        async move { answered.await.ok() }
    }

    /// `liveChildCount`: how many terminals and programs still run. Holds its caller for the answer, so never ask on
    /// the thread of the core. None when it has ended, or does not answer.
    #[must_use]
    pub fn live_child_count(&self) -> usize {
        let (reply, answered) = std::sync::mpsc::channel();
        self.call(Call::LiveChildCount(reply));
        answered.recv_timeout(COUNT_WAIT).unwrap_or_default()
    }

    /// `noteRemoteActivity(sessionId, activity)`: a session on an SSH host works or waits.
    pub fn note_remote_activity(&self, session_id: &str, activity: ActivityState) {
        self.call(Call::RemoteActivity(session_id.to_owned(), activity));
    }

    /// `noteRemoteSessionEnded(sessionId)`
    pub fn note_remote_session_ended(&self, session_id: &str) {
        self.call(Call::RemoteSessionEnded(session_id.to_owned()));
    }

    /// `finalizeTranscripts()`: writes what every session has printed and is not yet written.
    pub fn finalize_transcripts(&self) {
        self.call(Call::FinalizeTranscripts);
    }

    /// After a [`HostCommand::Shutdown`]: done once every terminal and program has ended and the transcripts are
    /// written, or after `wait`.
    pub async fn wait_to_exit(&self, wait: Duration) {
        let (done, is_done) = oneshot::channel();
        self.call(Call::WaitToExit(wait, done));
        // A core that is gone has nothing left to wait for.
        let _ = is_done.await;
    }
}

impl PtyCore for PtyHostCore {
    fn handle_command(&self, command: PtyCommand) {
        // A command of a newer app is left alone.
        if let Some(command) = HostCommand::read(command) {
            self.command(command);
        }
    }

    fn handle_request(&self, method: &str, params: Value) -> Later<Answer> {
        let (sender, answered) = oneshot::channel();
        let reply = move |answer| drop(sender.send(answer));
        self.call(Call::JsonRequest(method.to_owned(), params, Box::new(reply)));
        Box::pin(async move {
            answered
                .await
                .unwrap_or_else(|_| Err(RemoteError::new("The pty host core has ended")))
        })
    }

    fn attach_renderer_port(&self, renderer_id: u64, port: Arc<dyn RendererPort>) {
        self.call(Call::Attach(renderer_id, port));
    }

    fn sessions_in_alt_screen(&self) -> HashSet<String> {
        lock(&self.mirror.in_alt_screen).clone()
    }
}
