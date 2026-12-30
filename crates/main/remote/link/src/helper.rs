//! The host's end: what runs on the remote computer, beside the agents.

use std::sync::Mutex;
use std::time::Duration;

use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::lock;
use crate::protocol::messages::PtyEvent;

pub mod file_tail;
pub mod helper_server;
pub mod home_files;
pub mod hook_watcher;
pub mod host_command;
pub mod host_files;
pub mod host_program;
pub mod json_patch;
pub mod listening_ports;
pub mod program_versions;
pub mod socket_connection;
#[cfg(target_os = "linux")]
pub mod system_host;

/// Where the file tail and the hook watcher send what they read.
pub trait EventSink: Send + Sync {
    /// Send an event to the app, and give where on the stream to it, in bytes, the event begins. It is called
    /// with a lock of the caller held, so it must not call back.
    fn emit(&self, event: PtyEvent) -> u64;

    /// After an `emit`, with no lock held: the place to handle what that send brought about.
    fn settle(&self) {}

    /// Whether the link has room for more of what can wait.
    fn may_send(&self) -> bool;
}

/// A piece of work that is under way at most once. Whoever asks for it meanwhile waits for that one.
#[derive(Default)]
pub(crate) struct OneAtATime {
    /// Closed once the work under way is done.
    current: Mutex<Option<watch::Receiver<()>>>,
}

impl OneAtATime {
    /// Start the work, unless it is under way. Awaiting the answer waits for the end of whichever it is.
    /// The work goes on when nobody waits.
    pub(crate) fn run<Work>(&self, work: Work) -> impl Future<Output = ()> + use<Work>
    where
        Work: Future<Output = ()> + Send + 'static,
    {
        let mut current = lock(&self.current);
        let done = match current.as_ref().filter(|done| done.has_changed().is_ok()) {
            Some(done) => done.clone(),
            None => {
                let (running, done) = watch::channel(());
                tokio::spawn(async move {
                    work.await;
                    drop(running);
                });
                current.insert(done).clone()
            }
        };
        until_closed(done)
    }

    /// Wait for the work that is under way now, if any is.
    pub(crate) fn finished(&self) -> impl Future<Output = ()> + use<> {
        let done = lock(&self.current).clone();
        async move {
            if let Some(done) = done {
                until_closed(done).await;
            }
        }
    }
}

async fn until_closed(mut done: watch::Receiver<()>) {
    while done.changed().await.is_ok() {}
}

/// `setInterval`: the tick runs every `every`, first after one of it, until the handle is dropped.
pub(crate) struct Repeating(AbortHandle);

impl Repeating {
    pub(crate) fn start(every: Duration, mut tick: impl FnMut() + Send + 'static) -> Self {
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let task = tokio::spawn(async move {
            loop {
                interval.tick().await;
                tick();
            }
        });
        Self(task.abort_handle())
    }
}

impl Drop for Repeating {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two scans of one file at once would send the same lines twice.
    #[tokio::test]
    async fn work_asked_for_while_it_runs_is_not_started_again() {
        let one = OneAtATime::default();
        let (let_go, waits) = tokio::sync::oneshot::channel::<()>();
        let first = one.run(async move {
            // An end of the sender lets the work go too.
            let _ = waits.await;
        });
        let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let second = {
            let started = std::sync::Arc::clone(&started);
            one.run(async move { started.store(true, std::sync::atomic::Ordering::SeqCst) })
        };
        assert!(let_go.send(()).is_ok());
        second.await;
        first.await;
        assert!(!started.load(std::sync::atomic::Ordering::SeqCst));
    }
}
