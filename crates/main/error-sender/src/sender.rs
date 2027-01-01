//! The sink of a build that has an address.

use std::cell::Cell;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, SystemTime};

use kangentic_analytics::analytics::error_reporting::{
    Capture, Captured, ErrorReporting, ErrorSink, SdkOptions, is_ignored_error,
};
use kangentic_analytics::outside::BoxError;
use kangentic_crash_reports::{Build, Spool};
use kangentic_error_reporting::breadcrumbs::{Breadcrumb, filter_breadcrumb};
use sentry::protocol::{Context, DeviceContext, Event, OsContext, User};
use sentry::types::Dsn;
use sentry::{Client, ClientOptions, Envelope, Hub, Scope, Transport};
use serde_json::{Map, Value};
use thiserror::Error;
use tokio::sync::watch;

use crate::courier::{Courier, Work, bytes_of};
use crate::events::{Seen, app_context, of_capture, of_seen, release};
use crate::flood::Flood;
use crate::post::Post;
use crate::unsent::Unsent;

/// So many reports wait for the thread at most. A flood is held back only after it.
const MOST_WAITING: usize = 1000;
/// How long the end of the core waits until what is not sent is on the disk.
const TO_THE_DISK: Duration = Duration::from_secs(1);

thread_local! {
    /// When that happened which this thread reports now. None for something of this moment.
    static HAPPENED: Cell<Option<SystemTime>> = const { Cell::new(None) };
}

/// `report` reports something on this thread that happened at this time, and had to wait.
pub fn as_of(at: SystemTime, report: impl FnOnce()) {
    HAPPENED.set(Some(at));
    report();
    HAPPENED.set(None);
}

fn moment() -> SystemTime {
    HAPPENED.get().unwrap_or_else(SystemTime::now)
}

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

/// How long the sender waits for what.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
    /// How often the spool is looked at, for the programs that cannot tell the core, and how long a server that is not there
    /// is left alone. It is one look into a folder that is mostly missing.
    pub look_every: Duration,
    /// So long after a panic of the core it is known whether the core goes on.
    pub panic_settles: Duration,
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            look_every: Duration::from_secs(60),
            panic_settles: Duration::from_secs(3),
        }
    }
}

/// What a sender is made of.
pub struct Setup {
    /// Given by whoever builds a release.
    pub address: String,
    pub app_name: String,
    pub build: Build,
    /// A build that somebody else made is `development`, so its failures do not stand beside those of a release.
    pub is_release: bool,
    pub system: System,
    /// When this run started, in milliseconds since 1970.
    pub started_at: i64,
    pub spool: Spool,
    /// The number that ties the page of this build to its file with names. None when it has none.
    pub page: Option<String>,
    pub pace: Pace,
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
    /// Who uses the app. It can be known before the start.
    user: Mutex<Option<User>>,
    is_ending: watch::Sender<bool>,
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
        // report-ok: a thousand wait already, or the thread that sends has ended with the program.
        let _ = self.0.try_send(Work::Envelope(Box::new(envelope)));
    }

    fn flush(&self, timeout: Duration) -> bool {
        let (done, is_done) = mpsc::sync_channel(1);
        self.0.try_send(Work::Done(done)).is_ok() && is_done.recv_timeout(timeout).is_ok()
    }
}

/// Whether this is an address that reports can go to.
///
/// # Errors
/// When it is none.
pub fn check_address(address: &str) -> Result<(), SenderError> {
    address.parse::<Dsn>()?;
    Ok(())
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
            user: Mutex::default(),
            is_ending: watch::Sender::new(false),
        })))
    }

    /// Who decides what a report may say. Without one nothing is sent. Only the first counts.
    pub fn report_through(&self, reporting: ErrorReporting) {
        let _ = self.0.reporting.set(reporting);
    }

    /// Something ended or failed that nobody caught.
    pub fn report(&self, seen: Seen) {
        let Some(started) = self.0.started.get() else {
            return;
        };
        if let Seen::PageError(page) = &seen
            && is_ignored_error(&page.error.message)
        {
            return;
        }
        let event = of_seen(seen, moment(), self.0.setup.page.as_deref());
        started.hub.capture_event(event);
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

    /// Writes down what is not sent yet, and how often the failures of this run came again. For the end of the run. From then on
    /// nothing uses the network.
    pub fn end(&self) {
        self.0.is_ending.send_replace(true);
        if !self.flush(TO_THE_DISK) {
            tracing::warn!("[reports] the last ones may be lost");
        }
        let last = self.0.flood().last();
        for event in last {
            self.0.keep(&event);
        }
    }

    fn try_start(&self) -> Result<(), SenderError> {
        let Inner { setup, address, .. } = &*self.0;
        let (queue, work) = mpsc::sync_channel(MOST_WAITING);
        let environment = if setup.is_release {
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
        // Whoever sets it from here on finds the start done.
        self.0.name_user();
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

    fn user(&self) -> MutexGuard<'_, Option<User>> {
        self.user.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// From the start on each report has the user.
    fn name_user(&self) {
        if let Some(started) = self.started.get() {
            let user = self.user().clone();
            started.hub.configure_scope(|scope| scope.set_user(user));
        }
    }

    pub fn is_ending(&self) -> bool {
        *self.is_ending.borrow()
    }

    /// Returns when the core ends.
    pub async fn ends(&self) {
        // The sender of it lives as long as this.
        let _ = self
            .is_ending
            .subscribe()
            .wait_for(|is_ending| *is_ending)
            .await;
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
        // report-ok: the disk refused a report and would refuse one about it, or enough of them wait already.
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
        let user = User {
            id: Some(client_id.to_owned()),
            ..User::default()
        };
        *self.0.user() = Some(user);
        self.0.name_user();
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
        // Before the words of the system or of a server are replaced. Of what an error wraps nobody asks.
        if let Captured::Error(caught) = &capture.what
            && is_ignored_error(&caught.error().message)
        {
            return Ok(());
        }
        let mut event = of_capture(capture, self.0.setup.page.as_deref());
        event.timestamp = moment();
        started.hub.capture_event(event);
        Ok(())
    }
}
