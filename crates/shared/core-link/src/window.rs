//! The window's end.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_run_guard::RunGuard;
use serde::Serialize;
use serde_json::value::{RawValue, to_raw_value};
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::endpoint::{self, ClientStream};
use crate::error::LinkError;
use crate::frame::{
    AnyVersion, FrameReader, Hello, Kind, Outcome, Purpose, ToCore, ToWindow, Welcome, encode,
    encode_json,
};
use crate::message::{JoinFrom, PROTOCOL_VERSION, Request, Role, RunId, TerminalId, Topic, Update};

/// A process that is there but does not answer the first message for this long is not usable.
const WELCOME_WAIT: Duration = Duration::from_secs(10);
/// Frames queued to be written before a caller waits.
const QUEUED_FRAMES: usize = 64;
/// Updates a follower may leave unread before it is sent the whole state again.
const QUEUED_UPDATES: usize = 1024;
/// How long what was typed may still take to go out after its view was dropped.
const LEAVING_WAIT: Duration = Duration::from_secs(1);

type Reader = FrameReader<ReadHalf<ClientStream>>;
type Writer = WriteHalf<ClientStream>;

/// A connection to one long-lived process. Dropping it leaves that process and its work running.
pub struct Window {
    guard: RunGuard,
    role: Role,
    run: RunId,
    waiting: Arc<Waiting>,
    queue: mpsc::Sender<Vec<u8>>,
    open: watch::Receiver<bool>,
    link: JoinHandle<()>,
}

impl Drop for Window {
    fn drop(&mut self) {
        self.link.abort();
        // A follower can outlive its window, and nothing more comes for it.
        self.waiting.lose();
    }
}

/// Who gets what arrives next. `None` once the connection is lost, so nobody waits for good.
#[derive(Default)]
struct Waiting {
    last_id: AtomicU64,
    answers: Mutex<Option<HashMap<u64, oneshot::Sender<ToWindow>>>>,
    followers: Mutex<Option<HashMap<u64, mpsc::Sender<ToWindow>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Waiting {
    fn new_id(&self) -> u64 {
        self.last_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Take updates under a new number.
    fn follow(&self) -> Result<(u64, mpsc::Receiver<ToWindow>), LinkError> {
        let id = self.new_id();
        let (sender, updates) = mpsc::channel(QUEUED_UPDATES);
        lock(&self.followers)
            .as_mut()
            .ok_or(LinkError::ConnectionLost)?
            .insert(id, sender);
        Ok((id, updates))
    }

    fn deliver(&self, message: ToWindow) {
        match message {
            ToWindow::Answer { id, .. }
            | ToWindow::Failed { id, .. }
            | ToWindow::UnknownName { id } => {
                let asker = lock(&self.answers)
                    .as_mut()
                    .and_then(|answers| answers.remove(&id));
                if let Some(asker) = asker {
                    // It fails when the caller stopped waiting.
                    let _ = asker.send(message);
                } else if let Some(follower) = lock(&self.followers)
                    .as_mut()
                    .and_then(|all| all.remove(&id))
                {
                    // With no room it follows again, and is told then.
                    let _ = follower.try_send(message);
                }
            }
            ToWindow::Whole { id, .. } | ToWindow::Change { id, .. } => {
                if let Some(followers) = lock(&self.followers).as_mut()
                    && let Some(follower) = followers.get(&id)
                    && let Err(TrySendError::Full(_)) = follower.try_send(message)
                {
                    // It is not read. Waiting here would hold up everyone else, so its updates end, and
                    // it follows again once it has read what it has.
                    followers.remove(&id);
                }
            }
        }
    }

    fn lose(&self) {
        lock(&self.answers).take();
        lock(&self.followers).take();
    }
}

impl Window {
    /// Connect to the process in this role.
    ///
    /// # Errors
    /// [`LinkError::NotRunning`] when there is none. See [`find_or_start`](crate::find_or_start).
    pub async fn connect(guard: &RunGuard, role: Role) -> Result<Self, LinkError> {
        let (mut reader, mut writer, run, outcome) = open(guard, role, Purpose::Control).await?;
        if !matches!(outcome, Outcome::Control) {
            return Err(LinkError::Malformed(
                "a control connection answered as something else",
            ));
        }
        let waiting = Arc::new(Waiting {
            last_id: AtomicU64::new(0),
            answers: Mutex::new(Some(HashMap::new())),
            followers: Mutex::new(Some(HashMap::new())),
        });
        let (queue, mut queued) = mpsc::channel::<Vec<u8>>(QUEUED_FRAMES);
        let (closing, open) = watch::channel(true);
        let link = tokio::spawn({
            let waiting = Arc::clone(&waiting);
            async move {
                let reading = async {
                    while let Ok(Some(frame)) = reader.next().await {
                        let Ok(message) = serde_json::from_slice(&frame.body) else {
                            return;
                        };
                        waiting.deliver(message);
                    }
                };
                let writing = async move {
                    while let Some(frame) = queued.recv().await {
                        if writer.write_all(&frame).await.is_err() {
                            break;
                        }
                    }
                    // The reader sees the same loss, after what had already arrived.
                    std::future::pending::<()>().await;
                };
                tokio::select! {
                    () = reading => {}
                    () = writing => {}
                }
                waiting.lose();
                let _ = closing.send(false);
            }
        });
        Ok(Self {
            guard: guard.clone(),
            role,
            run,
            waiting,
            queue,
            open,
            link,
        })
    }

    /// The run of the process this window reached. After a reconnect, a different one means everything
    /// the window holds is from a process that is gone.
    #[must_use]
    pub fn run(&self) -> &RunId {
        &self.run
    }

    /// Resolves once the connection is lost.
    pub async fn lost(&self) {
        // An error means the reader ended without saying so, which is a loss too.
        let _ = self.open.clone().wait_for(|open| !open).await;
    }

    /// Ask, and wait for the answer. It has no time limit of its own.
    ///
    /// # Errors
    /// [`LinkError::Failed`] with the other end's words. [`LinkError::ConnectionLost`] when no answer
    /// can come any more: the request may have been carried out, and is not sent again.
    pub async fn request<R: Request>(&self, request: &R) -> Result<R::Answer, LinkError> {
        let asked = self.ask_by_name(R::NAME, to_raw_value(request)?).await?;
        Ok(serde_json::from_str(asked.await?.get())?)
    }

    /// [`Window::request`] for whoever passes a message on without knowing its type, in two steps: the message
    /// is on its way when this returns, and what it returns waits for the answer. So one caller can send many
    /// messages in their order and wait for all the answers at once.
    ///
    /// # Errors
    /// As [`Window::request`], in either step.
    pub async fn ask_by_name(
        &self,
        name: &str,
        params: Box<RawValue>,
    ) -> Result<impl Future<Output = Result<Box<RawValue>, LinkError>> + Send + use<>, LinkError>
    {
        let id = self.waiting.new_id();
        let name = name.to_owned();
        let message = encode_json(
            Kind::Message,
            &ToCore::Request {
                id,
                name: name.clone(),
                params,
            },
        )?;
        let (asker, answer) = oneshot::channel();
        lock(&self.waiting.answers)
            .as_mut()
            .ok_or(LinkError::ConnectionLost)?
            .insert(id, asker);
        // A caller that stops waiting leaves nothing behind.
        let forget = Forget {
            waiting: Arc::clone(&self.waiting),
            id,
        };
        self.queue
            .send(message)
            .await
            .map_err(|_| LinkError::ConnectionLost)?;
        Ok(async move {
            let _forget = forget;
            match answer.await.map_err(|_| LinkError::ConnectionLost)? {
                ToWindow::Answer { value, .. } => Ok(value),
                ToWindow::Failed { failure, .. } => Err(failure.into()),
                _ => Err(LinkError::UnknownName { name }),
            }
        })
    }

    /// Follow a state: whole first, then every change to it.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`]. A name nothing answers to comes from [`Follower::next`].
    pub async fn follow<T: Topic>(&self) -> Result<Follower<T>, LinkError> {
        Ok(Follower {
            by_name: self.follow_by_name(T::NAME).await?,
            topic: PhantomData,
        })
    }

    /// [`Window::follow`] for whoever passes a state on without knowing its type.
    ///
    /// # Errors
    /// As [`Window::follow`].
    pub async fn follow_by_name(&self, name: &str) -> Result<FollowerByName, LinkError> {
        let (id, updates) = self.waiting.follow()?;
        let follower = FollowerByName {
            id,
            name: name.to_owned(),
            updates,
            over: false,
            waiting: Arc::clone(&self.waiting),
            queue: self.queue.clone(),
        };
        self.queue
            .send(follow_message(id, name)?)
            .await
            .map_err(|_| LinkError::ConnectionLost)?;
        Ok(follower)
    }

    /// Join a terminal, on a connection of its own.
    ///
    /// # Errors
    /// [`LinkError::OtherRun`] and [`LinkError::UnknownTerminal`] when it is gone, and
    /// [`LinkError::PastEnd`] for an offset it has not reached.
    pub async fn join_terminal(
        &self,
        terminal: TerminalId,
        from: JoinFrom,
    ) -> Result<(TerminalView, TerminalInput), LinkError> {
        let purpose = Purpose::Terminal {
            run: self.run.clone(),
            terminal,
            from,
        };
        let (reader, writer, _, outcome) = open(&self.guard, self.role, purpose).await?;
        let position = match outcome {
            Outcome::Joined(position) => position,
            Outcome::PastEnd { end } => {
                let asked = if let JoinFrom::Offset(asked) = from {
                    asked
                } else {
                    end
                };
                return Err(LinkError::PastEnd { asked, end });
            }
            _ => {
                return Err(LinkError::Malformed(
                    "a terminal connection answered as something else",
                ));
            }
        };
        let (sender, typed) = mpsc::channel::<Vec<u8>>(QUEUED_FRAMES);
        let (here, left) = watch::channel(());
        tokio::spawn(write_typed(writer, typed, left));
        let view = TerminalView {
            reader,
            position,
            ended: false,
            _here: here,
        };
        Ok((view, TerminalInput { sender }))
    }
}

fn follow_message(id: u64, name: &str) -> Result<Vec<u8>, LinkError> {
    let name = name.to_owned();
    encode_json(Kind::Message, &ToCore::Follow { id, name })
}

/// Write what is typed until the view is dropped, which `left` tells, and then what was typed before.
async fn write_typed(
    mut writer: Writer,
    mut typed: mpsc::Receiver<Vec<u8>>,
    mut left: watch::Receiver<()>,
) {
    let mut also_left = left.clone();
    let writing = async {
        loop {
            // Only the wait for a frame is cut short, never the writing of one.
            let frame = tokio::select! {
                biased;
                _ = left.changed(), if !typed.is_closed() => {
                    typed.close();
                    continue;
                }
                frame = typed.recv() => frame,
            };
            let Some(frame) = frame else {
                // Every way to type is gone. The view may still read.
                let _ = left.changed().await;
                return;
            };
            if writer.write_all(&frame).await.is_err() {
                return;
            }
        }
    };
    // A program that takes no input does not keep the connection of a window that left.
    let too_long = async {
        // An error means that the window is gone too.
        let _ = also_left.changed().await;
        tokio::time::sleep(LEAVING_WAIT).await;
    };
    tokio::select! {
        () = writing => {}
        () = too_long => {}
    }
}

struct Forget {
    waiting: Arc<Waiting>,
    id: u64,
}

impl Drop for Forget {
    fn drop(&mut self) {
        if let Some(answers) = lock(&self.waiting.answers).as_mut() {
            answers.remove(&self.id);
        }
    }
}

/// Connect, say what for, and read the answer. Refusals that mean the same for every purpose end here.
async fn open(
    guard: &RunGuard,
    role: Role,
    purpose: Purpose,
) -> Result<(Reader, Writer, RunId, Outcome), LinkError> {
    let (reader, mut writer) = tokio::io::split(endpoint::connect(guard, role).await?);
    let mut reader = FrameReader::new(reader);
    let hello = Hello {
        protocol: u64::from(PROTOCOL_VERSION),
        purpose,
    };
    writer
        .write_all(&encode_json(Kind::Hello, &hello)?)
        .await
        .map_err(|_| LinkError::ConnectionLost)?;
    let welcome = tokio::time::timeout(WELCOME_WAIT, reader.next())
        .await
        .map_err(|_| LinkError::ConnectionLost)??
        .ok_or(LinkError::ConnectionLost)?;
    let AnyVersion { protocol } = serde_json::from_slice(&welcome.body)?;
    if protocol != u64::from(PROTOCOL_VERSION) {
        return Err(LinkError::OtherProtocol {
            role,
            theirs: protocol,
        });
    }
    let Welcome { run, outcome, .. } = serde_json::from_slice(&welcome.body)?;
    match outcome {
        Outcome::OtherProtocol => Err(LinkError::OtherProtocol {
            role,
            theirs: protocol,
        }),
        Outcome::OtherRun => Err(LinkError::OtherRun),
        Outcome::UnknownTerminal => Err(LinkError::UnknownTerminal),
        outcome => Ok((reader, writer, run, outcome)),
    }
}

/// A state as it reaches this window. Dropping it stops the updates.
pub struct Follower<T: Topic> {
    by_name: FollowerByName,
    topic: PhantomData<fn() -> T>,
}

impl<T: Topic> Follower<T> {
    /// The next update. Dropping an unfinished call loses nothing.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`] when no more can come, the window being dropped included. Follow
    /// again after a reconnect: the first update is the whole state. [`LinkError::UnknownName`], or
    /// [`LinkError::Failed`] for a state that cannot be sent, is the last thing a follower gets.
    pub async fn next(&mut self) -> Result<Update<T>, LinkError> {
        Ok(match self.by_name.next().await? {
            UpdateByName::Whole { revision, state } => Update::Whole {
                revision,
                state: serde_json::from_str(state.get())?,
            },
            UpdateByName::Change { revision, change } => Update::Change {
                revision,
                change: serde_json::from_str(change.get())?,
            },
        })
    }
}

/// [`Update`] before it has a type.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateByName {
    Whole {
        revision: u64,
        state: Box<RawValue>,
    },
    Change {
        revision: u64,
        change: Box<RawValue>,
    },
}

/// [`Follower`] of a state without a type.
pub struct FollowerByName {
    id: u64,
    name: String,
    updates: mpsc::Receiver<ToWindow>,
    /// It was told that no more will come.
    over: bool,
    waiting: Arc<Waiting>,
    queue: mpsc::Sender<Vec<u8>>,
}

impl FollowerByName {
    /// The next update, as [`Follower::next`].
    ///
    /// # Errors
    /// As [`Follower::next`].
    pub async fn next(&mut self) -> Result<UpdateByName, LinkError> {
        let update = loop {
            if let Some(update) = self.updates.recv().await {
                break update;
            }
            if self.over {
                return Err(LinkError::ConnectionLost);
            }
            self.follow_again().await?;
        };
        self.over = !matches!(update, ToWindow::Whole { .. } | ToWindow::Change { .. });
        match update {
            ToWindow::Whole {
                revision, state, ..
            } => Ok(UpdateByName::Whole { revision, state }),
            ToWindow::Change {
                revision, change, ..
            } => Ok(UpdateByName::Change { revision, change }),
            ToWindow::Failed { failure, .. } => Err(failure.into()),
            ToWindow::Answer { .. } | ToWindow::UnknownName { .. } => Err(LinkError::UnknownName {
                name: self.name.clone(),
            }),
        }
    }

    /// Start over with the whole state, after more updates came than this window read. The new number
    /// keeps out what is still on its way under the old one.
    async fn follow_again(&mut self) -> Result<(), LinkError> {
        let room = self.queue.reserve_many(2).await;
        // Nothing waits from here on, so a call that is dropped has done all of it or none.
        let room = room.map_err(|_| LinkError::ConnectionLost)?;
        let unfollow = encode_json(Kind::Message, &ToCore::Unfollow { id: self.id })?;
        (self.id, self.updates) = self.waiting.follow()?;
        let messages = [unfollow, follow_message(self.id, &self.name)?];
        for (place, message) in room.zip(messages) {
            place.send(message);
        }
        Ok(())
    }
}

impl Drop for FollowerByName {
    fn drop(&mut self) {
        let followed = lock(&self.waiting.followers)
            .as_mut()
            .and_then(|all| all.remove(&self.id));
        if followed.is_some()
            && let Ok(message) = encode_json(Kind::Message, &ToCore::Unfollow { id: self.id })
        {
            // With the queue full it stays followed, and its updates find nobody here.
            let _ = self.queue.try_send(message);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The next bytes, the first of them at `at`.
    Output { at: u64, bytes: Vec<u8> },
    /// What the terminal wrote from `from` up to `to` is no longer held. Take a screen snapshot, and
    /// join again from the offset it was taken at.
    Gap { from: u64, to: u64 },
    /// The terminal has ended, and every byte it wrote has been read.
    Ended,
}

/// A window's view of one terminal. Dropping it leaves, and the terminal goes on.
pub struct TerminalView {
    reader: Reader,
    position: u64,
    ended: bool,
    /// Dropped with the view, which tells the task that types.
    _here: watch::Sender<()>,
}

impl TerminalView {
    /// The first byte this window does not have. Join from here to come back.
    #[must_use]
    pub fn position(&self) -> u64 {
        self.position
    }

    /// The next thing the terminal did. Dropping an unfinished call loses nothing.
    ///
    /// Ask again only when the last bytes are drawn: a window that does not ask is what slows a fast
    /// terminal down.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`] when the process that owns the terminal went away.
    pub async fn next(&mut self) -> Result<TerminalEvent, LinkError> {
        if self.ended {
            return Ok(TerminalEvent::Ended);
        }
        let mut frame = self.reader.next().await?.ok_or(LinkError::ConnectionLost)?;
        let (at, rest) = frame.offset()?;
        if at != self.position {
            return Err(LinkError::Malformed(
                "terminal output that does not follow the last",
            ));
        }
        match frame.kind {
            Kind::Output => {
                let offset_bytes = frame.body.len() - rest.len();
                self.position += rest.len() as u64;
                frame.body.drain(..offset_bytes);
                Ok(TerminalEvent::Output {
                    at,
                    bytes: frame.body,
                })
            }
            Kind::Gap => {
                let to = <[u8; 8]>::try_from(rest)
                    .map(u64::from_be_bytes)
                    .map_err(|_| LinkError::Malformed("a gap without its end"))?;
                self.position = to;
                Ok(TerminalEvent::Gap { from: at, to })
            }
            Kind::Ended => {
                self.ended = true;
                Ok(TerminalEvent::Ended)
            }
            _ => Err(LinkError::Malformed("a terminal frame of the wrong kind")),
        }
    }
}

/// Types into one terminal, for as long as its [`TerminalView`] lives.
#[derive(Clone)]
pub struct TerminalInput {
    sender: mpsc::Sender<Vec<u8>>,
}

impl TerminalInput {
    /// Type. The program behind the terminal gets `bytes` as one piece, a long paste included.
    ///
    /// It returns once the bytes are queued. They still go out when the view is dropped right after, but
    /// are lost when the connection or this process ends first, and are not sent again.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`] when the view is gone, or the connection is known to be.
    pub async fn send(&self, bytes: &[u8]) -> Result<(), LinkError> {
        let frame = encode(Kind::Input, &[bytes])?;
        self.sender
            .send(frame)
            .await
            .map_err(|_| LinkError::ConnectionLost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::{Services, claim};

    /// `find_or_start` looks again on this error and gives up on any other.
    #[tokio::test]
    async fn a_core_that_ends_during_the_connect_is_a_lost_connection() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (_lock, mut listener) = endpoint::claim(&guard, Role::Core).unwrap();
        for wait in [0, 0, 0, 1, 1, 1] {
            let ending = async {
                let stream = listener.accept().await;
                tokio::time::sleep(Duration::from_millis(wait)).await;
                drop(stream);
            };
            let ((), lost) = tokio::join!(ending, Window::connect(&guard, Role::Core));
            let lost = lost.err();
            assert!(matches!(lost, Some(LinkError::ConnectionLost)), "{lost:?}");
        }
    }

    /// Else one silent connection after another would pile up in the core.
    #[tokio::test(start_paused = true)]
    async fn a_connection_that_says_nothing_is_hung_up_on() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let core = claim(&guard, Role::Core).unwrap();
        tokio::spawn(core.serve(Services::new(), std::future::pending()));
        let stream = endpoint::connect(&guard, Role::Core).await.unwrap();
        let mut reader = FrameReader::new(stream);
        // Far past what the core waits, on the held clock.
        let answer = tokio::time::timeout(Duration::from_secs(3600), reader.next()).await;
        let answer = answer.unwrap();
        assert!(matches!(answer, Ok(None) | Err(_)));
    }

    /// `find_or_start` looks again on this. Waiting for good would hang the window that starts.
    #[tokio::test(start_paused = true)]
    #[cfg(windows)]
    async fn a_core_that_claimed_and_does_not_serve_yet_is_a_lost_connection() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (_lock, _listener) = endpoint::claim(&guard, Role::Core).unwrap();
        // It takes the one end of the pipe that waits.
        let _first = endpoint::connect(&guard, Role::Core).await.unwrap();
        let second = endpoint::connect(&guard, Role::Core).await.err();
        assert!(
            matches!(second, Some(LinkError::ConnectionLost)),
            "{second:?}"
        );
    }

    /// Taken for "no core is running", it would have a second core started.
    #[tokio::test]
    #[cfg(windows)]
    async fn a_name_file_that_cannot_be_read_is_not_taken_for_no_core() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        std::fs::create_dir(guard.data_dir().join(format!("{}.pipe", Role::Core))).unwrap();
        let refused = endpoint::connect(&guard, Role::Core).await.err();
        assert!(
            matches!(refused, Some(ref error) if !matches!(error, LinkError::NotRunning { .. })),
            "{refused:?}"
        );
    }

    /// What a connection gets back after saying `first`, or `None` when the core just hangs up.
    async fn answer_to(guard: &RunGuard, first: &[u8]) -> Option<Kind> {
        let mut stream = endpoint::connect(guard, Role::Core).await.unwrap();
        stream.write_all(first).await.unwrap();
        let mut reader = FrameReader::new(stream);
        let answer = tokio::time::timeout(Duration::from_secs(30), reader.next()).await;
        answer.unwrap().unwrap().map(|frame| frame.kind)
    }

    #[tokio::test]
    async fn a_connection_that_does_not_begin_with_a_hello_is_hung_up_on() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let core = claim(&guard, Role::Core).unwrap();
        tokio::spawn(core.serve(Services::new(), std::future::pending()));
        let hello = format!(r#"{{"protocol":{PROTOCOL_VERSION},"purpose":"control"}}"#);
        let odd = format!(r#"{{"protocol":{PROTOCOL_VERSION},"purpose":"spy"}}"#);
        for (kind, body) in [
            (Kind::Message, hello.as_str()),
            (Kind::Hello, "not json"),
            (Kind::Hello, odd.as_str()),
        ] {
            let first = encode(kind, &[body.as_bytes()]).unwrap();
            assert_eq!(answer_to(&guard, &first).await, None, "{body}");
        }
        // A real hello is answered, so the silence above was a refusal.
        let first = encode(Kind::Hello, &[hello.as_bytes()]).unwrap();
        assert_eq!(answer_to(&guard, &first).await, Some(Kind::Hello));
    }

    /// Takes one connection and answers its hello with `outcome`, as a core of this version would.
    async fn welcomes(listener: &mut endpoint::Listener, outcome: &str) -> endpoint::ServerStream {
        let mut stream = listener.accept().await;
        FrameReader::new(&mut stream).next().await.unwrap().unwrap();
        let welcome =
            format!(r#"{{"protocol":{PROTOCOL_VERSION},"run":"r1","outcome":{outcome}}}"#);
        let frame = encode(Kind::Hello, &[welcome.as_bytes()]).unwrap();
        stream.write_all(&frame).await.unwrap();
        stream
    }

    #[tokio::test]
    async fn a_core_that_breaks_the_rules_is_a_failure_that_says_so() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (_lock, mut listener) = endpoint::claim(&guard, Role::Core).unwrap();

        // An answer to another question than the one that was asked.
        let (_stream, refused) = tokio::join!(
            welcomes(&mut listener, r#"{"joined":0}"#),
            Window::connect(&guard, Role::Core)
        );
        let refused = refused.err();
        assert!(
            matches!(refused, Some(LinkError::Malformed(_))),
            "{refused:?}"
        );

        let (mut control, window) = tokio::join!(
            welcomes(&mut listener, r#""control""#),
            Window::connect(&guard, Role::Core)
        );
        let window = window.unwrap();
        assert_eq!(window.run().to_string(), "r1");

        let terminal = TerminalId(1);
        let (_stream, joined) = tokio::join!(
            welcomes(&mut listener, r#""control""#),
            window.join_terminal(terminal, JoinFrom::Oldest)
        );
        let joined = joined.err();
        assert!(
            matches!(joined, Some(LinkError::Malformed(_))),
            "{joined:?}"
        );

        let at_zero = 0_u64.to_be_bytes();
        for (kind, rest) in [(Kind::Gap, &[1_u8, 2][..]), (Kind::Message, &[][..])] {
            let (mut stream, joined) = tokio::join!(
                welcomes(&mut listener, r#"{"joined":0}"#),
                window.join_terminal(terminal, JoinFrom::Oldest)
            );
            let (mut view, _input) = joined.unwrap();
            let frame = encode(kind, &[&at_zero, rest]).unwrap();
            stream.write_all(&frame).await.unwrap();
            let broken = view.next().await;
            assert!(matches!(broken, Err(LinkError::Malformed(_))), "{broken:?}");
        }

        // A message that cannot be read ends the connection, so nobody waits for good.
        let nonsense = encode(Kind::Message, &[b"nonsense"]).unwrap();
        control.write_all(&nonsense).await.unwrap();
        tokio::time::timeout(Duration::from_secs(30), window.lost())
            .await
            .unwrap();
    }

    /// The core outlives the window that started it, so after an update either end can be the older.
    #[tokio::test]
    async fn another_version_is_refused_by_name_at_both_ends() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        // Everything but the version may look different in another version.
        let other = encode(Kind::Hello, &[br#"{"protocol":999,"new":[]}"#]).unwrap();

        let (lock, mut listener) = endpoint::claim(&guard, Role::Core).unwrap();
        let old_core = async {
            let mut stream = listener.accept().await;
            stream.write_all(&other).await.unwrap();
            stream
        };
        let (_stream, refused) = tokio::join!(old_core, Window::connect(&guard, Role::Core));
        let refused = refused.err();
        assert!(
            matches!(refused, Some(LinkError::OtherProtocol { theirs: 999, .. })),
            "{refused:?}"
        );
        drop((lock, listener));

        let core = claim(&guard, Role::Core).unwrap();
        let mut services = Services::new();
        let refusals = Arc::<AtomicU64>::default();
        let count = Arc::clone(&refusals);
        services.on_other_protocol(move || {
            count.fetch_add(1, Ordering::Relaxed);
        });
        tokio::spawn(core.serve(services, std::future::pending()));
        let mut old_window = endpoint::connect(&guard, Role::Core).await.unwrap();
        old_window.write_all(&other).await.unwrap();
        let answer = FrameReader::new(old_window).next().await.unwrap().unwrap();
        let AnyVersion { protocol } = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!(protocol, u64::from(PROTOCOL_VERSION));
        // The core hears of it, and not of a window of its own version.
        assert!(Window::connect(&guard, Role::Core).await.is_ok());
        assert_eq!(refusals.load(Ordering::Relaxed), 1);
    }
}
