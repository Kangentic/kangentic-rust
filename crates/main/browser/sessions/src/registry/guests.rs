//! The pages the app holds, each under a number of its own.
//!
//! The original asks Electron for a page by its number. Here the app adds each page it makes and takes it out
//! when it is gone.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_browser_cdp::{
    CommandError, DialogResponse, Machine, Page, PageDriver, Subscription,
};
use tokio::runtime::Handle;

use crate::registry::guest_stores::GuestId;
use crate::sync::lock;

/// Ends when the page has loaded, or says why it did not.
pub type LoadReply = Pin<Box<dyn Future<Output = Result<(), CommandError>> + Send>>;

/// What the app asks of a page beside the driver's [`Page`]. The same rules hold: the plain questions answer
/// at once, and nothing here calls a listener from inside the call.
pub trait GuestPage: Page {
    /// The address it shows now.
    ///
    /// # Errors
    /// When the page is being torn down.
    fn url(&self) -> Result<String, CommandError>;

    /// Its process is gone, and it shows nothing until it loads again.
    fn is_crashed(&self) -> bool;

    fn set_zoom_factor(&self, factor: f64);

    /// Goes to an address. It starts at the call.
    fn load(&self, url: &str) -> LoadReply;

    /// # Errors
    /// When the page cannot be asked.
    fn reload(&self) -> Result<(), CommandError>;

    /// Calls `listener` each time a document's own content is there (`dom-ready`).
    fn on_dom_ready(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription;

    /// Calls `listener` with Electron's word for the reason each time the page's process goes away
    /// (`render-process-gone`).
    fn on_crash(&self, listener: Box<dyn Fn(&str) + Send + Sync>) -> Subscription;

    /// Calls `listener` once the page is gone for good (`destroyed`), also when it was gone already.
    fn on_gone(&self, listener: Box<dyn Fn() + Send + Sync>) -> Subscription;

    /// Until it is dropped, the page may be left once although it asks to stay (`will-prevent-unload`).
    fn allow_unload(&self) -> Subscription;

    /// How the page's next dialog is answered. [`Guest::set_dialog_response`] sets it, together with the
    /// driver's own.
    fn arm_dialog(&self, response: DialogResponse);

    /// An agent begins to drive. When the page has the keyboard, the app takes it back first, so that what the
    /// user types meanwhile does not reach the page.
    fn give_keyboard_back(&self);
    /// Whether the page's own history has one before this, or one after it.
    fn can_go(&self, is_back: bool) -> bool;
    /// Starts to go there.
    fn go(&self, is_back: bool);
}

/// Where a page is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestKind {
    /// In a pane inside one of the app's windows.
    Pane,
    /// In a hidden window of its own.
    HiddenWindow,
    /// It is the app's own page, in a window of the app. Only the tools for developers drive one.
    OwnWindow,
}

/// Whose page a pane shows: a task or a Command Terminal of a project.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GuestOwner {
    pub project_id: String,
    pub key: String,
}

impl GuestOwner {
    #[must_use]
    pub fn new(project_id: &str, key: &str) -> Self {
        Self {
            project_id: project_id.to_owned(),
            key: key.to_owned(),
        }
    }
}

/// One page.
pub struct Guest {
    pub id: GuestId,
    pub kind: GuestKind,
    /// The name of its cookie jar.
    pub jar: String,
    pub page: Arc<dyn GuestPage>,
    pub driver: PageDriver,
    /// Held while a call waits for the driver, so that calls go on in the order they came.
    pub(crate) entering: tokio::sync::Mutex<()>,
    /// The same for the calls that wait for the stand-in for passkeys. One that only watches does not.
    pub(crate) arming: tokio::sync::Mutex<()>,
    /// None for a page that is no pane's, such as a hidden one or the artifact viewer's.
    owner: Mutex<Option<GuestOwner>>,
    machine: Arc<dyn Machine>,
    /// What listens to the page for as long as it is there.
    kept: Mutex<Vec<Subscription>>,
}

impl Guest {
    #[must_use]
    pub fn is_destroyed(&self) -> bool {
        self.page.is_destroyed()
    }

    #[must_use]
    pub fn owner(&self) -> Option<GuestOwner> {
        lock(&self.owner).clone()
    }

    /// Says whose page this is: when the pane is made, and again when it registers. By then the core knows the
    /// project of its session, and a call marks the owner under that one.
    pub fn bind_owner(&self, owner: GuestOwner) {
        *lock(&self.owner) = Some(owner);
    }

    /// Arms how the next dialog is answered, or every later one. `false` when no agent drives the page.
    ///
    /// The driver writes down what it was armed with, and the page answers with its own copy, because the
    /// driver hears of a dialog too late. So set it here, never on the driver alone.
    pub fn set_dialog_response(&self, response: DialogResponse) -> bool {
        let is_armed = self.driver.set_dialog_response(response.clone());
        if is_armed {
            self.page.arm_dialog(response);
        }
        is_armed
    }

    pub(crate) fn now(&self) -> Timestamp {
        self.machine.now()
    }

    /// A zoom that cannot be read counts as none.
    pub(crate) fn zoom(&self) -> f64 {
        let factor = self.page.zoom_factor();
        if factor == 0.0 || factor.is_nan() {
            1.0
        } else {
            factor
        }
    }

    pub(crate) fn keep(&self, listening: Subscription) {
        lock(&self.kept).push(listening);
    }
}

pub struct Guests {
    machine: Arc<dyn Machine>,
    runtime: Handle,
    last_id: AtomicU32,
    by_id: Mutex<BTreeMap<GuestId, Arc<Guest>>>,
}

impl Guests {
    #[must_use]
    pub fn new(machine: Arc<dyn Machine>, runtime: Handle) -> Self {
        Self {
            machine,
            runtime,
            last_id: AtomicU32::new(0),
            by_id: Mutex::default(),
        }
    }

    pub fn add(&self, kind: GuestKind, jar: &str, page: Arc<dyn GuestPage>) -> Arc<Guest> {
        let guest = Arc::new(Guest {
            id: self.last_id.fetch_add(1, Ordering::Relaxed) + 1,
            kind,
            jar: jar.to_owned(),
            driver: PageDriver::new(
                Arc::clone(&page) as Arc<dyn Page>,
                Arc::clone(&self.machine),
                self.runtime.clone(),
            ),
            page,
            entering: tokio::sync::Mutex::default(),
            arming: tokio::sync::Mutex::default(),
            owner: Mutex::default(),
            machine: Arc::clone(&self.machine),
            kept: Mutex::default(),
        });
        lock(&self.by_id).insert(guest.id, Arc::clone(&guest));
        guest
    }

    /// The page is gone.
    pub fn remove(&self, id: GuestId) {
        lock(&self.by_id).remove(&id);
    }

    /// A page that is still there.
    #[must_use]
    pub fn live(&self, id: GuestId) -> Option<Arc<Guest>> {
        let guest = lock(&self.by_id).get(&id).cloned();
        guest.filter(|guest| !guest.is_destroyed())
    }

    #[must_use]
    pub fn all_live(&self) -> Vec<Arc<Guest>> {
        let guests: Vec<_> = lock(&self.by_id).values().cloned().collect();
        guests
            .into_iter()
            .filter(|guest| !guest.is_destroyed())
            .collect()
    }

    /// `Date.now()`, in milliseconds since 1970.
    pub(crate) fn now(&self) -> i64 {
        self.machine.now().as_millisecond()
    }
}
