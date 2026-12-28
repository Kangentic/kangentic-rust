//! `InProcessPtyHostTransport`: the core inside the app, for when no process of its own can be kept running.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::transport::{HearEvent, HostTransport, RequestOptions, TakeAnswer};
use crate::core::handle::PtyHostCore;
use crate::handled_errors::EmitEvent;
use crate::lock;
use crate::protocol::{HostCommand, HostRequest};

pub struct InProcessTransport {
    core: PtyHostCore,
    listener: Arc<Mutex<Option<HearEvent>>>,
}

impl InProcessTransport {
    /// `start` starts the core, which tells its events to what it is given.
    ///
    /// # Errors
    /// When the core did not start.
    pub fn new(start: impl FnOnce(EmitEvent) -> io::Result<PtyHostCore>) -> io::Result<Self> {
        let listener: Arc<Mutex<Option<HearEvent>>> = Arc::default();
        let heard = Arc::clone(&listener);
        let core = start(Arc::new(move |event| {
            let listener = lock(&heard).clone();
            if let Some(listener) = listener {
                listener(event);
            }
        }))?;
        Ok(Self { core, listener })
    }

    /// For the windows, which connect to it as they do to the core of the host.
    #[must_use]
    pub const fn core(&self) -> &PtyHostCore {
        &self.core
    }
}

impl HostTransport for InProcessTransport {
    fn post(&self, command: HostCommand) {
        self.core.command(command);
    }

    /// Without a time to answer in, as in the original.
    fn request(&self, request: HostRequest, _options: RequestOptions, take: TakeAnswer) {
        self.core.request(
            request,
            Box::new(move |answer| take(answer.map_err(Into::into))),
        );
    }

    fn set_event_listener(&self, listener: HearEvent) {
        *lock(&self.listener) = Some(listener);
    }

    fn host_pid(&self) -> Option<u32> {
        None
    }

    fn shut_down(&self, _exit_wait: Option<Duration>) {
        self.core.finalize_transcripts();
    }
}
