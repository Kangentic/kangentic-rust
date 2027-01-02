//! The end that outlives the windows.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Poll;
use std::time::Duration;

use kangentic_run_guard::RunGuard;
use serde::Serialize;
use serde_json::value::RawValue;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinHandle, JoinSet};
use uuid::Uuid;

use crate::endpoint::{self, Listener, Lock, ServerStream};
use crate::error::LinkError;
use crate::frame::{
    AnyVersion, FrameReader, FromCore, Hello, Kind, Outcome, Purpose, ToCore, ToWindow, Welcome,
    encode, encode_json,
};
use crate::message::{
    Failure, JoinFrom, PROTOCOL_VERSION, Request, Role, RunId, TerminalId, Topic,
};
use crate::output::{Chunk, OutputLimits, OutputReader, TerminalOutput};
use crate::state::{AnyState, Joined, Published, SharedState};

/// A window that connects says who it is within this, or is cut off.
const HELLO_WAIT: Duration = Duration::from_secs(5);
/// How long a refused window gets to read why.
const REFUSAL_WAIT: Duration = Duration::from_secs(1);
/// Frames queued for one window before the tasks that write to it wait.
const QUEUED_FRAMES: usize = 64;
/// Output goes in pieces of at most this, so that one is soon on its way.
const OUTPUT_BYTES: usize = 64 * 1024;
/// Input waiting for the program behind a terminal, before that window's typing waits.
const QUEUED_INPUT: usize = 256;

/// One window's connection, for as long as it lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WindowId(u64);

/// The answer as the frame that carries it.
type Answering = Pin<Box<dyn Future<Output = Result<Vec<u8>, Failure>> + Send>>;
type Handler = Box<dyn Fn(WindowId, u64, &RawValue) -> Answering + Send + Sync>;

/// Everything a process answers to.
#[derive(Default)]
pub struct Services {
    requests: HashMap<&'static str, Handler>,
    states: HashMap<&'static str, Arc<dyn AnyState>>,
    window_gone: Option<Box<dyn Fn(WindowId) + Send + Sync>>,
    other_protocol: Option<Box<dyn Fn() + Send + Sync>>,
}

impl Services {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Answer one kind of request.
    ///
    /// Each window's requests start in the order it sent them: `handler` is called, and its future run
    /// up to its first wait, before the next one starts. After that they overlap. One that was started
    /// goes on when its window leaves.
    ///
    /// # Errors
    /// When the name is taken.
    pub fn answer<R, F>(
        &mut self,
        handler: impl Fn(WindowId, R) -> F + Send + Sync + 'static,
    ) -> Result<(), LinkError>
    where
        R: Request,
        F: Future<Output = Result<R::Answer, Failure>> + Send + 'static,
    {
        let Entry::Vacant(free) = self.requests.entry(R::NAME) else {
            return Err(LinkError::DuplicateName { name: R::NAME });
        };
        free.insert(Box::new(move |window, id, params| {
            let answering =
                serde_json::from_str(params.get()).map(|request| handler(window, request));
            Box::pin(async move {
                let value = &answering.map_err(json_failure)?.await?;
                encode_json(Kind::Message, &FromCore::Answer { id, value }).map_err(|error| {
                    match error {
                        LinkError::Json(error) => json_failure(error),
                        error => too_large(&error),
                    }
                })
            })
        }));
        Ok(())
    }

    /// Let windows follow a state.
    ///
    /// # Errors
    /// When the name is taken.
    pub fn share<T: Topic>(&mut self, state: Arc<SharedState<T>>) -> Result<(), LinkError> {
        let Entry::Vacant(free) = self.states.entry(T::NAME) else {
            return Err(LinkError::DuplicateName { name: T::NAME });
        };
        free.insert(state);
        Ok(())
    }

    /// Called once when a window has gone, crashed ones included.
    pub fn on_window_gone(&mut self, call: impl Fn(WindowId) + Send + Sync + 'static) {
        self.window_gone = Some(Box::new(call));
    }

    /// Called when a program of another version of the app wants to speak and cannot be understood.
    pub fn on_other_protocol(&mut self, call: impl Fn() + Send + Sync + 'static) {
        self.other_protocol = Some(Box::new(call));
    }
}

fn json_failure(error: serde_json::Error) -> Failure {
    Failure::new("LinkJsonError", error.to_string())
}

fn too_large(error: &LinkError) -> Failure {
    Failure::new("LinkTooLargeError", error.to_string())
}

/// The terminals a process owns.
pub struct Terminals {
    open: Mutex<HashMap<TerminalId, Open>>,
    next: AtomicU64,
}

#[derive(Clone)]
struct Open {
    output: Arc<TerminalOutput>,
    input: mpsc::Sender<Vec<u8>>,
}

/// A terminal windows can join.
pub struct OpenTerminal {
    pub id: TerminalId,
    pub output: Arc<TerminalOutput>,
    /// What windows type, whole: one [`TerminalInput::send`](crate::TerminalInput::send) is one item.
    pub input: mpsc::Receiver<Vec<u8>>,
}

impl Terminals {
    fn new() -> Self {
        Self {
            open: Mutex::default(),
            next: AtomicU64::new(1),
        }
    }

    /// Make room for one spawn of a terminal.
    pub fn open(&self, limits: OutputLimits) -> OpenTerminal {
        let id = TerminalId(self.next.fetch_add(1, Ordering::Relaxed));
        let output = Arc::new(TerminalOutput::new(limits));
        let (sender, input) = mpsc::channel(QUEUED_INPUT);
        self.lock().insert(
            id,
            Open {
                output: Arc::clone(&output),
                input: sender,
            },
        );
        OpenTerminal { id, output, input }
    }

    /// Drop a terminal and what it wrote. A window reading it goes on to the end of what is held, and
    /// then learns that it ended.
    pub fn forget(&self, id: TerminalId) {
        let forgotten = self.lock().remove(&id);
        if let Some(open) = forgotten {
            open.output.end();
        }
    }

    fn find(&self, id: TerminalId) -> Option<Open> {
        self.lock().get(&id).cloned()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<TerminalId, Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The one process in its role for a data folder, until this is dropped or the process ends.
pub struct Claim {
    listener: Listener,
    run: RunId,
    terminals: Arc<Terminals>,
    // Last, so that it is let go of only after the endpoint is.
    _lock: Lock,
}

/// Become the one process in this role for the data folder. Windows can connect from here on, and are
/// answered once [`Claim::serve`] runs.
///
/// # Errors
/// [`LinkError::AlreadyRunning`] when there is one.
///
/// # Panics
/// Outside a tokio runtime.
pub fn claim(guard: &RunGuard, role: Role) -> Result<Claim, LinkError> {
    let (lock, listener) = endpoint::claim(guard, role)?;
    Ok(Claim {
        listener,
        run: RunId(Uuid::new_v4().to_string()),
        terminals: Arc::new(Terminals::new()),
        _lock: lock,
    })
}

impl Claim {
    #[must_use]
    pub fn terminals(&self) -> Arc<Terminals> {
        Arc::clone(&self.terminals)
    }

    /// Serve windows until `stop` resolves. Every connection is then closed.
    pub async fn serve(self, services: Services, stop: impl Future<Output = ()>) {
        // Dropped from the last to the first, so the lock is let go of when nothing listens any more.
        let Self {
            _lock,
            mut listener,
            run,
            terminals,
        } = self;
        let shared = Arc::new(Shared {
            services,
            run,
            terminals,
            next_window: AtomicU64::new(1),
        });
        let mut windows = JoinSet::new();
        tokio::pin!(stop);
        loop {
            tokio::select! {
                () = &mut stop => break,
                stream = listener.accept() => {
                    windows.spawn(Arc::clone(&shared).welcome(stream));
                }
                Some(_) = windows.join_next() => {}
            }
        }
        windows.shutdown().await;
    }
}

struct Shared {
    services: Services,
    run: RunId,
    terminals: Arc<Terminals>,
    next_window: AtomicU64,
}

type Reader = FrameReader<ReadHalf<ServerStream>>;
type Writer = WriteHalf<ServerStream>;

impl Shared {
    /// One connection, from its first frame to its end. Every way it can fail ends it, and the window
    /// sees a lost connection.
    async fn welcome(self: Arc<Self>, stream: ServerStream) {
        let (reader, mut writer) = tokio::io::split(stream);
        let mut reader = FrameReader::new(reader);
        let Ok(Ok(Some(hello))) = tokio::time::timeout(HELLO_WAIT, reader.next()).await else {
            return;
        };
        if hello.kind != Kind::Hello {
            return;
        }
        let Ok(AnyVersion { protocol }) = serde_json::from_slice(&hello.body) else {
            return;
        };
        if protocol != u64::from(PROTOCOL_VERSION) {
            if let Some(call) = &self.services.other_protocol {
                call();
            }
            return self.refuse(reader, writer, Outcome::OtherProtocol).await;
        }
        let Ok(hello) = serde_json::from_slice::<Hello>(&hello.body) else {
            return;
        };
        match hello.purpose {
            Purpose::Control => {
                if self.say(&mut writer, Outcome::Control).await.is_ok() {
                    self.control(reader, writer).await;
                }
            }
            Purpose::Terminal {
                run,
                terminal,
                from,
            } => match self.join(&run, terminal, from) {
                Ok((output, input)) => {
                    let joined = Outcome::Joined(output.position());
                    if self.say(&mut writer, joined).await.is_ok() {
                        serve_terminal(reader, writer, output, input).await;
                    }
                }
                Err(outcome) => self.refuse(reader, writer, outcome).await,
            },
        }
    }

    fn join(
        &self,
        run: &RunId,
        terminal: TerminalId,
        from: JoinFrom,
    ) -> Result<(OutputReader, mpsc::Sender<Vec<u8>>), Outcome> {
        if *run != self.run {
            return Err(Outcome::OtherRun);
        }
        let open = self
            .terminals
            .find(terminal)
            .ok_or(Outcome::UnknownTerminal)?;
        let output = open
            .output
            .join(from)
            .map_err(|end| Outcome::PastEnd { end })?;
        Ok((output, open.input))
    }

    async fn say(&self, writer: &mut Writer, outcome: Outcome) -> Result<(), LinkError> {
        let welcome = Welcome {
            protocol: u64::from(PROTOCOL_VERSION),
            run: self.run.clone(),
            outcome,
        };
        writer
            .write_all(&encode_json(Kind::Hello, &welcome)?)
            .await?;
        Ok(())
    }

    async fn refuse(&self, mut reader: Reader, mut writer: Writer, outcome: Outcome) {
        if self.say(&mut writer, outcome).await.is_ok() {
            // The window hangs up once it has read this. Hanging up first could discard it.
            let _ = tokio::time::timeout(REFUSAL_WAIT, reader.next()).await;
        }
    }

    async fn control(self: Arc<Self>, mut reader: Reader, mut writer: Writer) {
        let window = WindowId(self.next_window.fetch_add(1, Ordering::Relaxed));
        // Told on every way out, this task being dropped included.
        let _gone = Gone {
            shared: Arc::clone(&self),
            window,
        };
        let (queue, mut queued) = mpsc::channel::<Vec<u8>>(QUEUED_FRAMES);
        let writing = async move {
            while let Some(frame) = queued.recv().await {
                if writer.write_all(&frame).await.is_err() {
                    return;
                }
            }
        };
        let reading = async {
            let mut following: HashMap<u64, Following> = HashMap::new();
            while let Ok(Some(frame)) = reader.next().await {
                let Ok(message) = serde_json::from_slice(&frame.body) else {
                    return;
                };
                match message {
                    ToCore::Request { id, name, params } => {
                        self.start(window, id, name, params, queue.clone()).await;
                    }
                    ToCore::Follow { id, name } => match self.services.states.get(name.as_str()) {
                        Some(state) => {
                            let task = tokio::spawn(follow(id, Arc::clone(state), queue.clone()));
                            following.insert(id, Following(task));
                        }
                        None => {
                            send(&queue, id, &ToWindow::UnknownName { id }).await;
                        }
                    },
                    ToCore::Unfollow { id } => {
                        following.remove(&id);
                    }
                }
            }
        };
        tokio::select! {
            () = writing => {}
            () = reading => {}
        }
    }

    /// Start a request, and return once it ran up to its first wait. The rest goes on beside the requests
    /// after it, in a task of its own, so that a handler that panics fails only its own request.
    async fn start(
        self: &Arc<Self>,
        window: WindowId,
        id: u64,
        name: String,
        params: Box<RawValue>,
        queue: mpsc::Sender<Vec<u8>>,
    ) {
        let (starting, started) = oneshot::channel::<()>();
        let shared = Arc::clone(self);
        let answering = tokio::spawn(async move {
            let handler = shared.services.requests.get(name.as_str())?;
            let mut answering = handler(window, id, &params);
            let first = poll_fn(|context| Poll::Ready(answering.as_mut().poll(context))).await;
            drop(starting);
            Some(match first {
                Poll::Ready(answer) => answer,
                Poll::Pending => answering.await,
            })
        });
        // An error is how it says so: the sender was dropped, by the line above or by a panic.
        let _ = started.await;
        tokio::spawn(async move {
            let message = match answering.await {
                Ok(Some(Ok(frame))) => {
                    // Fails only when the window has gone.
                    let _ = queue.send(frame).await;
                    return;
                }
                Ok(Some(Err(failure))) => ToWindow::Failed { id, failure },
                Ok(None) => ToWindow::UnknownName { id },
                Err(_) => ToWindow::Failed {
                    id,
                    failure: Failure::new(
                        "LinkHandlerError",
                        "the request's handler stopped before it answered",
                    ),
                },
            };
            send(&queue, id, &message).await;
        });
    }
}

struct Gone {
    shared: Arc<Shared>,
    window: WindowId,
}

impl Drop for Gone {
    fn drop(&mut self) {
        if let Some(call) = &self.shared.services.window_gone {
            call(self.window);
        }
    }
}

/// A window's hold on a state, which ends with it.
struct Following(JoinHandle<()>);

impl Drop for Following {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Queue a message about `id`. One too large becomes a failure. False when the message itself did not
/// go: because of that, or because the window has gone.
async fn send(queue: &mpsc::Sender<Vec<u8>>, id: u64, message: &impl Serialize) -> bool {
    match encode_json(Kind::Message, message) {
        Ok(frame) => queue.send(frame).await.is_ok(),
        Err(error) => {
            let failure = too_large(&error);
            if let Ok(frame) = encode_json(Kind::Message, &ToWindow::Failed { id, failure }) {
                let _ = queue.send(frame).await;
            }
            false
        }
    }
}

/// Send a state whole, then each change. A window that falls too far behind starts again. After a failure
/// nothing more is sent.
async fn follow(id: u64, state: Arc<dyn AnyState>, queue: mpsc::Sender<Vec<u8>>) {
    loop {
        let Ok(Joined {
            revision,
            state,
            mut changes,
        }) = state.join()
        else {
            let failure = Failure::new("LinkJsonError", "the state could not be written");
            send(&queue, id, &ToWindow::Failed { id, failure }).await;
            return;
        };
        if !send(
            &queue,
            id,
            &ToWindow::Whole {
                id,
                revision,
                state,
            },
        )
        .await
        {
            return;
        }
        loop {
            match changes.recv().await {
                Ok(Published::Change { revision, change }) => {
                    let change = change.as_ref();
                    if !send(
                        &queue,
                        id,
                        &FromCore::Change {
                            id,
                            revision,
                            change,
                        },
                    )
                    .await
                    {
                        return;
                    }
                }
                Ok(Published::Unwritable) | Err(RecvError::Lagged(_)) => break,
                Err(RecvError::Closed) => return,
            }
        }
    }
}

/// Output one way and input the other, neither waiting for the other.
async fn serve_terminal(
    mut reader: Reader,
    mut writer: Writer,
    mut output: OutputReader,
    input: mpsc::Sender<Vec<u8>>,
) {
    // It owns the place in the output, which holds nothing up any more once this ends.
    let writing = async move {
        loop {
            let chunk = output.next(OUTPUT_BYTES).await;
            let ended = matches!(chunk, Chunk::Ended { .. });
            let frame = match chunk {
                Chunk::Bytes { at, bytes } => encode(Kind::Output, &[&at.to_be_bytes(), &bytes]),
                Chunk::Gap { from, to } => {
                    encode(Kind::Gap, &[&from.to_be_bytes(), &to.to_be_bytes()])
                }
                Chunk::Ended { at } => encode(Kind::Ended, &[&at.to_be_bytes()]),
            };
            let Ok(frame) = frame else { return };
            if writer.write_all(&frame).await.is_err() {
                return;
            }
            if ended {
                // The window hangs up. Hanging up first could discard what it has not read.
                return std::future::pending().await;
            }
        }
    };
    let reading = async {
        while let Ok(Some(frame)) = reader.next().await {
            if frame.kind != Kind::Input {
                return;
            }
            // It fails once the program behind the terminal is gone. What it wrote is still read.
            let _ = input.send(frame.body).await;
        }
    };
    tokio::pin!(reading);
    tokio::select! {
        () = writing => {}
        () = &mut reading => return,
    }
    // The window has gone. What it typed before that may still be on its way.
    reading.await;
}
