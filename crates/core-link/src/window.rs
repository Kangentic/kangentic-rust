//! The window's end.

use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use kangentic_run_guard::RunGuard;
use serde_json::value::to_raw_value;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::endpoint::{self, ClientStream};
use crate::error::LinkError;
use crate::frame::{
    AnyVersion, FrameReader, Hello, Kind, Outcome, Purpose, ToCore, ToWindow, Welcome, encode, encode_json,
};
use crate::message::{JoinFrom, PROTOCOL_VERSION, Request, Role, RunId, TerminalId, Topic, Update};

/// A process that is there but does not answer the first message for this long is not usable.
const WELCOME_WAIT: Duration = Duration::from_secs(10);
/// Frames queued to be written before a caller waits.
const QUEUED_FRAMES: usize = 64;

type Reader = FrameReader<ReadHalf<ClientStream>>;
type Writer = WriteHalf<ClientStream>;

/// A connection to one long-lived process. Dropping it leaves that process and its work running.
pub struct Window {
    guard: RunGuard,
    role: Role,
    run: RunId,
    waiting: Arc<Waiting>,
    queue: mpsc::Sender<Vec<u8>>,
    next: AtomicU64,
    open: watch::Receiver<bool>,
    _link: Task,
}

/// A task that ends with whoever holds this.
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Who gets what arrives next. `None` once the connection is lost, so nobody waits for good.
#[derive(Default)]
struct Waiting {
    answers: Mutex<Option<HashMap<u64, oneshot::Sender<ToWindow>>>>,
    followers: Mutex<Option<HashMap<u64, mpsc::UnboundedSender<ToWindow>>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Waiting {
    fn deliver(&self, message: ToWindow) {
        match message {
            ToWindow::Answer { id, .. } | ToWindow::Failed { id, .. } | ToWindow::UnknownName { id } => {
                let asker = lock(&self.answers)
                    .as_mut()
                    .and_then(|answers| answers.remove(&id));
                if let Some(asker) = asker {
                    // It fails when the caller stopped waiting.
                    let _ = asker.send(message);
                } else if let Some(follower) = lock(&self.followers).as_mut().and_then(|all| all.remove(&id))
                {
                    let _ = follower.send(message);
                }
            }
            ToWindow::Whole { id, .. } | ToWindow::Change { id, .. } => {
                if let Some(follower) = lock(&self.followers).as_ref().and_then(|all| all.get(&id)) {
                    let _ = follower.send(message);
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
            next: AtomicU64::new(1),
            open,
            _link: Task(link),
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
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let message = encode_json(
            Kind::Message,
            &ToCore::Request {
                id,
                name: R::NAME.to_owned(),
                params: to_raw_value(request)?,
            },
        )?;
        let (asker, answer) = oneshot::channel();
        lock(&self.waiting.answers)
            .as_mut()
            .ok_or(LinkError::ConnectionLost)?
            .insert(id, asker);
        // A caller that stops waiting leaves nothing behind.
        let _forget = Forget {
            waiting: &self.waiting,
            id,
        };
        self.queue
            .send(message)
            .await
            .map_err(|_| LinkError::ConnectionLost)?;
        match answer.await.map_err(|_| LinkError::ConnectionLost)? {
            ToWindow::Answer { value, .. } => Ok(serde_json::from_str(value.get())?),
            ToWindow::Failed { failure, .. } => Err(failure.into()),
            _ => Err(LinkError::UnknownName {
                name: R::NAME.to_owned(),
            }),
        }
    }

    /// Follow a state: whole first, then every change to it.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`]. A name nothing answers to comes from [`Follower::next`].
    pub async fn follow<T: Topic>(&self) -> Result<Follower<T>, LinkError> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, updates) = mpsc::unbounded_channel();
        lock(&self.waiting.followers)
            .as_mut()
            .ok_or(LinkError::ConnectionLost)?
            .insert(id, sender);
        let follower = Follower {
            id,
            updates,
            waiting: Arc::clone(&self.waiting),
            queue: self.queue.clone(),
            topic: PhantomData,
        };
        let message = encode_json(
            Kind::Message,
            &ToCore::Follow {
                id,
                name: T::NAME.to_owned(),
            },
        )?;
        self.queue
            .send(message)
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
        let (reader, mut writer, _, outcome) = open(&self.guard, self.role, purpose).await?;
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
        let (sender, mut typed) = mpsc::channel::<Vec<u8>>(QUEUED_FRAMES);
        let typing = tokio::spawn(async move {
            while let Some(frame) = typed.recv().await {
                if writer.write_all(&frame).await.is_err() {
                    return;
                }
            }
            // Every way to type was dropped, and the view still reads.
            std::future::pending::<()>().await;
        });
        let view = TerminalView {
            reader,
            position,
            ended: false,
            _typing: Task(typing),
        };
        Ok((view, TerminalInput { sender }))
    }
}

struct Forget<'window> {
    waiting: &'window Waiting,
    id: u64,
}

impl Drop for Forget<'_> {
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
    id: u64,
    updates: mpsc::UnboundedReceiver<ToWindow>,
    waiting: Arc<Waiting>,
    queue: mpsc::Sender<Vec<u8>>,
    topic: PhantomData<fn() -> T>,
}

impl<T: Topic> Follower<T> {
    /// The next update. Dropping an unfinished call loses nothing.
    ///
    /// # Errors
    /// [`LinkError::ConnectionLost`] when no more can come. Follow again after a reconnect: the first
    /// update is the whole state.
    pub async fn next(&mut self) -> Result<Update<T>, LinkError> {
        match self.updates.recv().await.ok_or(LinkError::ConnectionLost)? {
            ToWindow::Whole { revision, state, .. } => Ok(Update::Whole {
                revision,
                state: serde_json::from_str(state.get())?,
            }),
            ToWindow::Change { revision, change, .. } => Ok(Update::Change {
                revision,
                change: serde_json::from_str(change.get())?,
            }),
            ToWindow::Failed { failure, .. } => Err(failure.into()),
            ToWindow::Answer { .. } | ToWindow::UnknownName { .. } => Err(LinkError::UnknownName {
                name: T::NAME.to_owned(),
            }),
        }
    }
}

impl<T: Topic> Drop for Follower<T> {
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
    _typing: Task,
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
        let frame = self.reader.next().await?.ok_or(LinkError::ConnectionLost)?;
        let (at, rest) = frame.offset()?;
        if at != self.position {
            return Err(LinkError::Malformed(
                "terminal output that does not follow the last",
            ));
        }
        match frame.kind {
            Kind::Output => {
                self.position += rest.len() as u64;
                Ok(TerminalEvent::Output {
                    at,
                    bytes: rest.to_vec(),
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
    /// # Errors
    /// [`LinkError::ConnectionLost`] when the view is gone or the connection is. What was typed is not
    /// sent again.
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
        tokio::spawn(core.serve(Services::new(), std::future::pending()));
        let mut old_window = endpoint::connect(&guard, Role::Core).await.unwrap();
        old_window.write_all(&other).await.unwrap();
        let answer = FrameReader::new(old_window).next().await.unwrap().unwrap();
        let AnyVersion { protocol } = serde_json::from_slice(&answer.body).unwrap();
        assert_eq!(protocol, u64::from(PROTOCOL_VERSION));
    }
}
