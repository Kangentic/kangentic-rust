//! The app's end: starts the host and talks with it.

use std::io;
use std::mem;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::utility_process::stderr_tail::StderrTail;
use kangentic_core_link::{LinkError, Role, Window};
use kangentic_remote_link::error::RemoteError;
use kangentic_run_guard::RunGuard;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::spawn_blocking;
use tokio::time::{Instant, sleep, timeout_at};

use super::{HostPid, NextNews, OutboxItem, TellHost};
use crate::host_transport::{HearHost, HostLauncher, HostNews, HostProcess};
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
}

impl LinkLauncher {
    #[must_use]
    pub fn new(parts: LauncherParts) -> Self {
        Self {
            parts: Arc::new(parts),
        }
    }
}

impl HostLauncher for LinkLauncher {
    fn start(&self, stderr: &StderrTail, hear: HearHost) -> io::Result<Arc<dyn HostProcess>> {
        let pid = (self.parts.start)()?;
        stderr.mark_stream_open();
        let (messages, queue) = mpsc::unbounded_channel();
        let (wanted, mut is_wanted) = watch::channel(true);
        let (parts, stderr) = (Arc::clone(&self.parts), stderr.clone());
        self.parts.runtime.spawn(async move {
            let is_lost = tokio::select! {
                () = converse(&parts, pid, queue, &stderr, &hear) => true,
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
    messages: mpsc::UnboundedSender<ToHost>,
    wanted: watch::Sender<bool>,
}

impl HostProcess for LinkedHost {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    fn post(&self, message: ToHost) -> io::Result<()> {
        let gone = |_| io::Error::new(io::ErrorKind::BrokenPipe, "the pty host is gone");
        self.messages.send(message).map_err(gone)
    }

    /// Hangs up. The host ends when the app is gone, see [`run_host`](crate::entry::run_host).
    fn kill(&self) {
        self.wanted.send_replace(false);
    }
}

/// Talks with the host until it is gone.
async fn converse(
    parts: &LauncherParts,
    pid: u32,
    queue: mpsc::UnboundedReceiver<ToHost>,
    stderr: &StderrTail,
    hear: &HearHost,
) {
    let Some(window) = reach(parts, pid).await else {
        return;
    };
    let told = tokio::select! {
        error = hear_news(&window, stderr, hear) => error,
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

/// Passes on what the host says. Returns when it can say no more.
async fn hear_news(window: &Window, stderr: &StderrTail, hear: &HearHost) -> LinkError {
    let mut after = 0;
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
    mut queue: mpsc::UnboundedReceiver<ToHost>,
    hear: &HearHost,
) -> LinkError {
    let mut messages = Vec::new();
    while queue.recv_many(&mut messages, MOST_TOLD).await > 0 {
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
