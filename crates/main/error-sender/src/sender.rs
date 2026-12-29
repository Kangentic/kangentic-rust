//! The sink of a build that has an address.

use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use kangentic_analytics::analytics::error_reporting::{
    Capture, ErrorReporting, ErrorSink, SdkOptions,
};
use kangentic_analytics::outside::BoxError;
use kangentic_crash_reports::{Build, Spool};
use kangentic_shared_content::error_reporting::breadcrumbs::{Breadcrumb, filter_breadcrumb};
use sentry::protocol::{Context, DeviceContext, Event, OsContext, User};
use sentry::types::Dsn;
use sentry::{Client, ClientOptions, Envelope, Hub, Scope, Transport};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::courier::{Courier, Work, bytes_of};
use crate::events::{Seen, app_context, of_capture, of_seen, release};
use crate::flood::Flood;
use crate::post::Post;
use crate::unsent::Unsent;

/// So many reports wait for the thread at most. A flood is held back only after it.
const MOST_WAITING: usize = 1000;

/// Why nothing can be sent.
#[derive(Debug, Error)]
pub enum SenderError {
    #[error("the address for reports is not one: {0}")]
    Address(#[from] sentry::types::ParseDsnError),
    #[error("the connection could not be set up: {0}")]
    Connection(#[from] reqwest::Error),
    #[error("the thread for reports did not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("reports were not started")]
    NotStarted,
}

/// The computer, as far as a report says it.
#[derive(Debug, Clone)]
pub struct System {
    /// `Windows`
    pub name: String,
    /// `10.0.26100`
    pub version: String,
    /// `x86_64`
    pub processor: String,
}

/// What a sender is made of.
pub struct Setup {
    /// Given by whoever builds a release.
    pub address: String,
    pub app_name: String,
    pub build: Build,
    pub is_packaged: bool,
    pub system: System,
    /// When this run started, in milliseconds since 1970.
    pub started_at: i64,
    pub spool: Spool,
    /// The number that ties the page of this build to its file with names. None when it has none.
    pub page: Option<String>,
}

/// See the crate. A clone is the same one.
#[derive(Clone)]
pub struct Sender(Arc<Inner>);

pub struct Inner {
    pub setup: Setup,
    address: Dsn,
    pub reporting: OnceLock<ErrorReporting>,
    pub started: OnceLock<Started>,
    flood: Mutex<Flood>,
    pub unsent: Unsent,
}

pub struct Started {
    pub hub: Hub,
    pub client: Arc<Client>,
    queue: SyncSender<Work>,
}

/// What the SDK hands its envelopes to.
struct Queue(SyncSender<Work>);

impl Transport for Queue {
    fn send_envelope(&self, envelope: Envelope) {
        // report-ok: a thousand wait already, so this one says nothing new.
        let _ = self.0.try_send(Work::Envelope(Box::new(envelope)));
    }

    fn flush(&self, timeout: Duration) -> bool {
        let (done, is_done) = mpsc::sync_channel(1);
        self.0.try_send(Work::Done(done)).is_ok() && is_done.recv_timeout(timeout).is_ok()
    }
}

impl Sender {
    /// Checks the address, and starts nothing.
    ///
    /// # Errors
    /// When the address is none.
    pub fn new(setup: Setup) -> Result<Self, SenderError> {
        Ok(Self(Arc::new(Inner {
            address: setup.address.parse()?,
            unsent: Unsent::beside(setup.spool.folder()),
            setup,
            reporting: OnceLock::new(),
            started: OnceLock::new(),
            flood: Mutex::default(),
        })))
    }

    /// Who decides what a report may say. Without one nothing is sent. Only the first counts.
    pub fn report_through(&self, reporting: ErrorReporting) {
        let _ = self.0.reporting.set(reporting);
    }

    /// Something ended or failed that nobody caught.
    pub fn report(&self, seen: Seen) {
        if let Some(started) = self.0.started.get() {
            started
                .hub
                .capture_event(of_seen(seen, self.0.setup.page.as_deref()));
        }
    }

    /// Where the programs of the app write their records.
    #[must_use]
    pub fn spool(&self) -> &Spool {
        &self.0.setup.spool
    }

    /// A program wrote a record. Without this call it is found within a minute.
    pub fn look_at_records(&self) {
        if let Some(started) = self.0.started.get() {
            // report-ok: when the queue is full, the next look finds it.
            let _ = started.queue.try_send(Work::LookAtRecords);
        }
    }

    /// Waits until all that was reported so far is sent or kept. Says whether it was in time.
    #[must_use]
    pub fn flush(&self, timeout: Duration) -> bool {
        let started = self.0.started.get();
        started.is_none_or(|started| started.client.flush(Some(timeout)))
    }

    /// Writes down how often the failures of this run came again. For the end of the run. It uses no network.
    pub fn end(&self) {
        let last = self.0.flood().last();
        for event in last {
            self.0.keep(&event);
        }
    }

    fn try_start(&self) -> Result<(), SenderError> {
        let Inner { setup, address, .. } = &*self.0;
        let (queue, work) = mpsc::sync_channel(MOST_WAITING);
        let environment = if setup.is_packaged {
            "production"
        } else {
            "development"
        };
        let options = ClientOptions::new()
            .dsn(&setup.address)
            .release(release(&setup.app_name, &setup.build))
            .environment(environment)
            .attach_stacktrace(false)
            .send_default_pii(false)
            .default_integrations(false)
            .transport(Arc::new(Queue(queue.clone())));
        let post = Post::new(address, &options.user_agent)?;
        let client = Arc::new(Client::with_options(options));
        let hub = Hub::new(Some(Arc::clone(&client)), Arc::new(Scope::default()));
        let app = app_context(&setup.app_name, &setup.build, Some(setup.started_at));
        hub.configure_scope(|scope| {
            scope.set_context("app", app);
            self.0.describe(scope, &setup.build);
        });
        let started = Started { hub, client, queue };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        if self.0.started.set(started).is_err() {
            return Ok(());
        }
        let mut courier = Courier::new(Arc::clone(&self.0), runtime, post);
        thread::Builder::new()
            .name("error-sender".to_owned())
            .spawn(move || courier.run(&work))?;
        Ok(())
    }
}

impl Inner {
    pub fn flood(&self) -> MutexGuard<'_, Flood> {
        self.flood.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The computer, and the source `build` was made of.
    pub fn describe(&self, scope: &mut Scope, build: &Build) {
        let System {
            name,
            version,
            processor,
        } = &self.setup.system;
        let system = OsContext {
            name: Some(name.clone()),
            version: Some(version.clone()),
            ..OsContext::default()
        };
        let device = DeviceContext {
            arch: Some(processor.clone()),
            ..DeviceContext::default()
        };
        scope.set_context("os", Context::Os(Box::new(system)));
        scope.set_context("device", Context::Device(Box::new(device)));
        if let Some(commit) = &build.commit {
            scope.set_tag("commit", commit);
        }
    }

    /// Writes a report down for the next start, over one of the same number.
    pub fn keep(&self, event: &Event<'static>) {
        let bytes = bytes_of(&event.clone().into());
        // report-ok: the disk refused a report, and would refuse one about it.
        let _ = self.unsent.keep(event.event_id, &bytes);
    }
}

impl ErrorSink for Sender {
    fn has_destination(&self) -> bool {
        true
    }

    /// The options ask that nothing about the user is added, and no stack. This sink adds neither.
    fn start(&self, _options: &SdkOptions) -> Result<(), BoxError> {
        self.try_start()?;
        self.look_at_records();
        Ok(())
    }

    fn set_user(&self, client_id: &str) {
        if let Some(started) = self.0.started.get() {
            let user = User {
                id: Some(client_id.to_owned()),
                ..User::default()
            };
            started
                .hub
                .configure_scope(|scope| scope.set_user(Some(user)));
        }
    }

    fn set_context(&self, name: &str, context: Map<String, Value>) {
        if let Some(started) = self.0.started.get() {
            let context = Context::Other(context.into_iter().collect());
            started
                .hub
                .configure_scope(|scope| scope.set_context(name, context));
        }
    }

    fn add_breadcrumb(&self, crumb: Breadcrumb) {
        let Some(started) = self.0.started.get() else {
            return;
        };
        if let Some(crumb) = filter_breadcrumb(crumb) {
            let level = crumb.level.as_deref();
            started.hub.add_breadcrumb(sentry::Breadcrumb {
                category: crumb.category,
                message: crumb.message,
                level: level
                    .and_then(|level| level.parse().ok())
                    .unwrap_or(sentry::Level::Info),
                data: crumb.data.unwrap_or_default().into_iter().collect(),
                ..sentry::Breadcrumb::default()
            });
        }
    }

    fn capture(&self, capture: Capture) -> Result<(), BoxError> {
        let started = self.0.started.get().ok_or(SenderError::NotStarted)?;
        started
            .hub
            .capture_event(of_capture(capture, self.0.setup.page.as_deref()));
        Ok(())
    }
}
