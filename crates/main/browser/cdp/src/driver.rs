//! The driver of one page: connecting to it, and what it remembers while connected.

use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;

use crate::js;
use crate::page::{Machine, Page, PageEvent, Reply, Subscription};
use crate::session::{
    ConsoleEntry, DeviceMetrics, DialogEntry, DialogResponse, DialogType, NetworkEntry, Session,
};
use crate::started::{Started, start};

/// Drives one page. A clone drives the same one.
///
/// A call that waits hands back work already under way ([`Started`]): what it sends first went out inside
/// the call, and it runs to its end whether or not anybody waits. So a call given up on halfway through a
/// drag still lets the mouse button go.
#[derive(Clone)]
pub struct PageDriver {
    inner: Arc<Inner>,
}

struct Inner {
    page: Arc<dyn Page>,
    machine: Arc<dyn Machine>,
    runtime: Handle,
    connection: Mutex<Connection>,
}

#[derive(Default)]
struct Connection {
    current: Option<Arc<Session>>,
    /// Every session that hears events, oldest first.
    ///
    /// Usually that is the current one. The original never stops listening on a session the browser ended,
    /// so after the next attach the old one still hears everything, and hears it first. It answers each
    /// dialog the way it was armed, and sends a paused request on by its own rules. Kept as it is.
    listening: Vec<Arc<Session>>,
    /// Held after the connection ended too, until the next one, so it is never dropped inside an event.
    subscription: Option<Subscription>,
    /// Counts the connections. An event of an earlier one can still be on its way when the next begins.
    number: u64,
}

impl Inner {
    fn connection(&self) -> MutexGuard<'_, Connection> {
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn hear(&self, connection_number: u64, event: &PageEvent) {
        let mut connection = self.connection();
        if connection.number != connection_number {
            return;
        }
        match event {
            PageEvent::Message {
                session,
                method,
                params,
            } => {
                let listening = connection.listening.clone();
                drop(connection);
                for listener in &listening {
                    listener.handle(session, method, params);
                }
            }
            // All under the lock, so none of it can reach a connection made meanwhile.
            PageEvent::Detached => {
                for listener in &connection.listening {
                    listener.lock().connection_ended();
                }
                connection.current = None;
            }
        }
    }
}

impl PageDriver {
    /// A driver for `page`, connected to nothing yet. Its waits and timers run on `runtime`.
    pub fn new(page: Arc<dyn Page>, machine: Arc<dyn Machine>, runtime: Handle) -> Self {
        Self {
            inner: Arc::new(Inner {
                page,
                machine,
                runtime,
                connection: Mutex::default(),
            }),
        }
    }

    pub(crate) fn page(&self) -> &Arc<dyn Page> {
        &self.inner.page
    }

    pub(crate) fn machine(&self) -> &Arc<dyn Machine> {
        &self.inner.machine
    }

    pub(crate) fn runtime(&self) -> &Handle {
        &self.inner.runtime
    }

    pub(crate) fn session(&self) -> Option<Arc<Session>> {
        self.inner.connection().current.clone()
    }

    /// Sends a command on the page's own session.
    pub(crate) fn send(&self, method: &str, params: Option<Value>) -> Reply {
        self.inner.page.send("", method, params)
    }

    /// Runs `work` as a call of the original would run: up to its first wait right now, and then to its end.
    pub(crate) fn run<Work>(&self, work: impl FnOnce(Self) -> Work) -> Started<Work::Output>
    where
        Work: Future + Send + 'static,
        Work::Output: Send + 'static,
    {
        start(&self.inner.runtime, work(self.clone()))
    }

    /// Connects, or does nothing when connected already. `false` when the page refuses, as it does while the
    /// user has its developer tools open.
    pub fn attach(&self) -> bool {
        let mut connection = self.inner.connection();
        if connection.current.is_some() {
            return true;
        }
        connection.subscription = None;
        connection.number += 1;
        let number = connection.number;
        let listener = Arc::downgrade(&self.inner);
        let subscription = self.inner.page.listen(Box::new(move |event| {
            if let Some(inner) = listener.upgrade() {
                inner.hear(number, &event);
            }
        }));
        let Ok(subscription) = subscription else {
            return false;
        };
        // The lock is held to the end, so no event is heard before the session is in place.
        for domain in ["Console", "DOM", "Runtime", "CSS", "Network"] {
            // One the page refuses only leaves its own tool without an answer.
            drop(self.send(&format!("{domain}.enable"), None));
        }
        // This is what hands the page's dialogs to us, so callers wait for it before they touch the page.
        // Until it is acknowledged a dialog opens on screen, and nothing an agent does closes it.
        let enabled = self.send("Page.enable", None);
        let (ready, interception_ready) = watch::channel(false);
        self.inner.runtime.spawn(async move {
            // A refusal leaves dialogs where they were, which is no reason to fail every call.
            let _ = enabled.await;
            ready.send_replace(true);
        });
        let session = Session::new(
            Arc::clone(&self.inner.page),
            Arc::clone(&self.inner.machine),
            self.inner.runtime.clone(),
            interception_ready,
        );
        connection.current = Some(Arc::clone(&session));
        connection.listening.push(session);
        connection.subscription = Some(subscription);
        true
    }

    /// Ends when the page hands its dialogs to us. Every call that drives the page waits for this first.
    pub fn wait_for_dialog_interception(&self) -> Started<()> {
        let ready = self
            .session()
            .map(|session| session.interception_ready.clone());
        self.run(|_| async {
            if let Some(mut ready) = ready {
                // When the task that answers is gone, the call goes on and fails by itself.
                let _ = ready.wait_for(|is_ready| *is_ready).await;
            }
        })
    }

    /// Disconnects, and leaves the page as it is: for a page that is going away. A page its user goes on with
    /// is let go with [`Self::let_go`].
    pub fn detach(&self) {
        self.disconnect(|_| {});
    }

    /// Runs `last` on the session and disconnects. Nothing here waits, because it also runs while the program
    /// closes.
    pub(crate) fn disconnect(&self, last: impl FnOnce(&Session)) {
        if self.inner.page.is_destroyed() {
            return;
        }
        let mut connection = self.inner.connection();
        let Some(session) = connection.current.take() else {
            return;
        };
        // Still under the lock, so none of it can reach the next connection.
        last(&session);
        session.lock().cancel_hold_timers(None);
        connection
            .listening
            .retain(|listener| !Arc::ptr_eq(listener, &session));
        // Under the lock, because dropping it closes the connection, and that must not be a new one's.
        connection.subscription = None;
        // A session the browser ended earlier hears of this end too.
        for listener in &connection.listening {
            listener.lock().connection_ended();
        }
    }

    #[must_use]
    pub fn is_attached(&self) -> bool {
        self.inner.connection().current.is_some()
    }

    /// Makes the page behave as one that has the keyboard, once per session: a page that hides or pauses
    /// something when it loses focus keeps working while an agent drives it.
    ///
    /// It does not decide where keys go (see [`crate::keyboard_focus_is_in_host`]). [`Self::attach`] never
    /// does this, because the inspection bridge attaches to Kangentic's own window.
    pub fn ensure_focus_emulation(&self) {
        let Some(session) = self.session() else {
            return;
        };
        let mut state = session.lock();
        if !std::mem::replace(&mut state.focus_emulated, true) {
            let params = json!({ "enabled": true });
            session.send("", "Emulation.setFocusEmulationEnabled", Some(params));
        }
    }

    /// Lays the page out in a viewport of its own and leaves the pane as it is. It outlives a navigation.
    /// `false` when it is not in force.
    ///
    /// No `scale` is ever sent, because a click's coordinates carry no such factor. A caller that wants a
    /// large layout inside a small pane sets the page's zoom.
    pub fn set_device_metrics(&self, metrics: DeviceMetrics) -> Started<bool> {
        self.run(move |driver| async move {
            let Some(session) = driver.session() else {
                return false;
            };
            let params = json!({
                "width": js::number(metrics.width),
                "height": js::number(metrics.height),
                "deviceScaleFactor": js::number(metrics.device_scale_factor),
                "mobile": false,
            });
            let accepted = driver.send("Emulation.setDeviceMetricsOverride", Some(params));
            if accepted.await.is_err() {
                return false;
            }
            session.lock().device_metrics = Some(metrics);
            true
        })
    }

    /// The viewport in force on this session.
    #[must_use]
    pub fn device_metrics(&self) -> Option<DeviceMetrics> {
        self.session()?.lock().device_metrics
    }

    /// Lays the page out in its pane again. `false` when nothing was in force, or the page refused.
    pub fn clear_device_metrics(&self) -> Started<bool> {
        self.run(|driver| async move {
            let Some(session) = driver.session() else {
                return false;
            };
            let accepted = {
                let state = session.lock();
                if state.device_metrics.is_none() {
                    return false;
                }
                driver.send("Emulation.clearDeviceMetricsOverride", None)
            };
            if accepted.await.is_err() {
                return false;
            }
            session.lock().device_metrics = None;
            true
        })
    }

    /// The last 500 lines the page logged, oldest first.
    #[must_use]
    pub fn console_entries(&self) -> Vec<ConsoleEntry> {
        self.session()
            .map_or_else(Vec::new, |session| session.lock().console())
    }

    /// The last 20 dialogs, oldest first.
    #[must_use]
    pub fn dialog_entries(&self) -> Vec<DialogEntry> {
        self.session()
            .map_or_else(Vec::new, |session| session.lock().dialogs())
    }

    /// Whether the page kept itself open at or after `since`: it asked before leaving, and was told to stay.
    /// Asked by time, because the list of dialogs drops its oldest.
    #[must_use]
    pub fn dismissed_beforeunload_since(&self, since: Timestamp) -> bool {
        self.dialog_entries().iter().any(|entry| {
            entry.kind == DialogType::Beforeunload
                && !entry.accepted
                && entry.ts.as_millisecond() >= since.as_millisecond()
        })
    }

    /// Arms how the next dialog is answered, or every later one. It comes ahead of the action that opens the
    /// dialog, because an open one blocks the page and every call after it.
    pub fn set_dialog_response(&self, response: DialogResponse) -> bool {
        let Some(session) = self.session() else {
            return false;
        };
        session.lock().dialog_response = response;
        true
    }

    #[must_use]
    pub fn dialog_response(&self) -> Option<DialogResponse> {
        Some(self.session()?.lock().dialog_response.clone())
    }

    /// The page's requests, oldest first: up to 300 settled ones, and then those still under way.
    #[must_use]
    pub fn network_entries(&self) -> Vec<NetworkEntry> {
        self.session()
            .map_or_else(Vec::new, |session| session.lock().network())
    }
}
