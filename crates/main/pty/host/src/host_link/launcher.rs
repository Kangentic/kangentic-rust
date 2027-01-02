//! The app's end: starts the host and talks with it.

use std::io;
use std::mem;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::utility_process::stderr_tail::StderrTail;
use kangentic_core_link::{LinkError, Role, Window};
use kangentic_remote_link::error::RemoteError;
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep, timeout_at};

use super::handover::{LeaveHost, WaitingHost};
use super::{HostPid, NextNews, OutboxItem, TellHost};
use crate::host_transport::{HearHost, HostLauncher, HostNews, HostProcess, Leaving};
use crate::lock;
use crate::protocol::{FromHost, ToHost};

/// How long a host may take until it can be reached. It ends by itself when the app never reaches it.
pub(crate) const CONNECT_WAIT: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_millis(20);
/// How many messages go out at once.
const MOST_TOLD: usize = 1_024;

/// What a [`LinkLauncher`] is made of.
pub struct LauncherParts {
    pub guard: RunGuard,
    /// Where the conversations run.
    pub runtime: Handle,
    /// Starts the program of the host with `core-link`'s `start_watched`, and gives its process id.
    pub start: Box<dyn Fn() -> io::Result<u32> + Send + Sync>,
    pub is_alive: Arc<dyn Fn(u32) -> bool + Send + Sync>,
    /// What the host with this number ended with, asked once its link is lost. It may wait a moment for the end.
    pub exit_code: Arc<dyn Fn(u32) -> Option<i64> + Send + Sync>,
}

/// Starts hosts, each a process that the app reaches through `core-link`.
pub struct LinkLauncher {
    parts: Arc<LauncherParts>,
    /// The first host, when an earlier app left one.
    waiting: Mutex<Option<WaitingHost>>,
}

/// What goes to the host, in order.
enum Outgoing {
    Message(ToHost),
    Leave(LeaveHost, oneshot::Sender<Result<(), LinkError>>),
}

impl LinkLauncher {
    #[must_use]
    pub fn new(parts: LauncherParts) -> Self {
        Self {
            parts: Arc::new(parts),
            waiting: Mutex::default(),
        }
    }

    /// Goes on with the host that an earlier app left, and starts one only when that one has ended.
    #[must_use]
    pub fn going_on_with(self, waiting: Option<WaitingHost>) -> Self {
        Self {
            waiting: Mutex::new(waiting),
            ..self
        }
    }
}

impl HostLauncher for LinkLauncher {
    fn start(&self, stderr: &StderrTail, hear: HearHost) -> io::Result<Arc<dyn HostProcess>> {
        let waiting = lock(&self.waiting).take();
        let pid = match &waiting {
            Some(host) => host.pid,
            None => (self.parts.start)()?,
        };
        stderr.mark_stream_open();
        let (messages, queue) = mpsc::unbounded_channel();
        let (wanted, mut is_wanted) = watch::channel(true);
        let (parts, stderr) = (Arc::clone(&self.parts), stderr.clone());
        self.parts.runtime.spawn(async move {
            let is_lost = tokio::select! {
                () = converse(&parts, (pid, waiting), queue, &stderr, &hear) => true,
                // An error means that the app let go of the host.
                _ = is_wanted.wait_for(|is_wanted| !is_wanted) => false,
            };
            let code = if is_lost {
                let exit_code = Arc::clone(&parts.exit_code);
                // A panic there says nothing about the host.
                spawn_blocking(move || exit_code(pid)).await.ok().flatten()
            } else {
                None
            };
            stderr.mark_stream_ended();
            hear(HostNews::Exited(code));
        });
        Ok(Arc::new(LinkedHost {
            pid,
            messages,
            wanted,
        }))
    }
}

struct LinkedHost {
    pid: u32,
    messages: mpsc::UnboundedSender<Outgoing>,
    wanted: watch::Sender<bool>,
}

impl HostProcess for LinkedHost {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn post(&self, message: ToHost) -> io::Result<()> {
        let gone = |_| io::Error::new(io::ErrorKind::BrokenPipe, "the pty host is gone");
        self.messages.send(Outgoing::Message(message)).map_err(gone)
    }

    fn leave(&self, left: LeaveHost) -> Leaving {
        let (answer, answered) = oneshot::channel();
        // One that is gone drops the answer.
        let _ = self.messages.send(Outgoing::Leave(left, answer));
        Box::pin(async move { answered.await.unwrap_or(Err(LinkError::ConnectionLost)) })
    }

    /// Hangs up. The host ends when the app is gone, see [`run_host`](crate::entry::run_host).
    fn kill(&self) {
        self.wanted.send_replace(false);
    }
}

/// Talks with the host until it is gone.
async fn converse(
    parts: &LauncherParts,
    (pid, waiting): (u32, Option<WaitingHost>),
    queue: mpsc::UnboundedReceiver<Outgoing>,
    stderr: &StderrTail,
    hear: &HearHost,
) {
    let (window, news_from) = match waiting {
        Some(host) => (host.window, host.news_from),
        None => match reach(parts, pid).await {
            Some(window) => (window, 0),
            None => return,
        },
    };
    let told = tokio::select! {
        error = hear_news(&window, news_from, stderr, hear) => error,
        error = tell(&window, queue, hear) => error,
    };
    if !matches!(told, LinkError::ConnectionLost) {
        tracing::warn!("[pty-host] the link to the host ended: {told}");
    }
}

/// Connects to the host that was started. The one before it can still be ending, and is left alone.
async fn reach(parts: &LauncherParts, pid: u32) -> Option<Window> {
    let deadline = Instant::now() + CONNECT_WAIT;
    let ask = async || {
        let window = Window::connect(&parts.guard, Role::Terminals).await?;
        let found = window.request(&HostPid).await?;
        Ok::<_, LinkError>((found == pid).then_some(window))
    };
    loop {
        let why = match timeout_at(deadline, ask()).await {
            Ok(Ok(Some(window))) => return Some(window),
            Ok(Ok(None)) => "another host answers".to_owned(),
            Ok(Err(error)) => error.to_string(),
            Err(_) => "it did not answer in time".to_owned(),
        };
        if Instant::now() >= deadline || !(parts.is_alive)(pid) {
            tracing::warn!("[pty-host] the host could not be reached: {why}");
            return None;
        }
        sleep(LOOK_AGAIN).await;
    }
}

/// Passes on what the host says after the first `after` items. Returns when it can say no more.
async fn hear_news(
    window: &Window,
    mut after: u64,
    stderr: &StderrTail,
    hear: &HearHost,
) -> LinkError {
    loop {
        let news = match window.request(&NextNews { after }).await {
            Ok(news) => news,
            Err(error) => return error,
        };
        after += news.len() as u64;
        for item in news {
            match serde_json::from_str(item.get()) {
                Ok(OutboxItem::Message(message)) => hear(HostNews::Message(message)),
                Ok(OutboxItem::Stderr(text)) => stderr.append_text(&text),
                Err(error) => {
                    tracing::warn!("[pty-host] a message of the host cannot be read: {error}")
                }
            }
        }
    }
}

/// Tells the host what the app says. Returns when the host refuses to hear it.
async fn tell(
    window: &Window,
    mut queue: mpsc::UnboundedReceiver<Outgoing>,
    hear: &HearHost,
) -> LinkError {
    let (mut outgoing, mut messages) = (Vec::new(), Vec::new());
    while queue.recv_many(&mut outgoing, MOST_TOLD).await > 0 {
        // The app says nothing more while it leaves, so this is the last of them.
        let mut leaving = None;
        for item in outgoing.drain(..) {
            match item {
                Outgoing::Message(message) => messages.push(message),
                Outgoing::Leave(left, answer) => leaving = Some((left, answer)),
            }
        }
        if let Some((left, answer)) = leaving {
            let told = TellHost(mem::take(&mut messages));
            let heard = async {
                if !told.0.is_empty() {
                    window.request(&told).await?;
                }
                window.request(&left).await
            };
            // The app may have waited long enough.
            let _ = answer.send(heard.await);
            continue;
        }
        let told = TellHost(mem::take(&mut messages));
        let outcome = match window.request(&told).await {
            Err(LinkError::TooLarge { .. }) => tell_each(window, told.0, hear).await,
            outcome => outcome,
        };
        match outcome {
            Ok(()) => {}
            // What the host said last may not be read yet, and the reader of it sees the same loss.
            Err(LinkError::ConnectionLost) => break,
            Err(error) => return error,
        }
    }
    std::future::pending().await
}

/// One at a time, so that only the message that is too large is not sent.
async fn tell_each(
    window: &Window,
    messages: Vec<ToHost>,
    hear: &HearHost,
) -> Result<(), LinkError> {
    for message in messages {
        let told = TellHost(vec![message]);
        match window.request(&told).await {
            Err(error @ LinkError::TooLarge { .. }) => {
                tracing::warn!("[pty-host] a message to the host was dropped: {error}");
                if let [ToHost::Request { id, .. }] = told.0[..] {
                    let answer = Err(RemoteError::named("RangeError", error.to_string()));
                    hear(HostNews::Message(FromHost::Reply { id, answer }));
                }
            }
            outcome => outcome?,
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
