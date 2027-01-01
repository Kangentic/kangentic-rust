//! Sends passkey requests to a virtual authenticator while an agent has a page.
//!
//! Otherwise the system draws its own "Choose a passkey" box, on a page nobody is there to answer. A request
//! the browser has handed to the system never comes back, so the authenticator has to be in place before the
//! page's first load. That is why an owner is marked before its page exists.
//!
//! A page that only its user has is driven by nobody: no authenticator, no focus that is not there, no list of
//! its requests. The user's press ends all that, and so does the end of a call that only watched.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use kangentic_shared_domain::browser::is_design_agent_browser_owner;

use crate::drive::agent_input::AgentInputSignal;
use crate::drive::drive_queue::GuestDriveQueues;
use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use crate::registry::guest_stores::{ThrottleOwners, ViewportMechanism, ViewportOverrides};
use crate::registry::guests::{Guest, GuestOwner};
use crate::sync::lock;

/// Where an authenticator was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasskeyGuardSurface {
    /// A hidden page, before its first load.
    Lane,
    /// A call that takes the pane.
    Drive,
    /// A new page of a marked owner.
    Created,
}

impl PasskeyGuardSurface {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Lane => "lane",
            Self::Drive => "drive",
            Self::Created => "created",
        }
    }
}

/// The parts a [`PasskeyGuard`] works with.
pub struct PasskeyGuardParts {
    pub input: Arc<AgentInputSignal>,
    pub queues: Arc<GuestDriveQueues>,
    pub throttles: Arc<ThrottleOwners>,
    pub sizes: Arc<ViewportOverrides>,
    pub reports: Arc<dyn Reports>,
}

pub struct PasskeyGuard {
    /// Whose pages an agent had since the user last pressed in one. Never by cookie jar, because the Command
    /// Terminals of a project share one.
    marked: Mutex<HashSet<GuestOwner>>,
    parts: PasskeyGuardParts,
}

fn given(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

impl PasskeyGuard {
    #[must_use]
    pub fn new(parts: PasskeyGuardParts) -> Self {
        Self {
            marked: Mutex::default(),
            parts,
        }
    }

    /// An agent has this owner's pages now. A Design agent is never marked: its page is a hidden one, which has
    /// its authenticator before the first load and which nobody presses in.
    pub fn mark_agent_control(&self, project: Option<&str>, owner: Option<&str>) {
        let (Some(project), Some(owner)) = (given(project), given(owner)) else {
            return;
        };
        if is_design_agent_browser_owner(owner) {
            return;
        }
        lock(&self.marked).insert(GuestOwner::new(project, owner));
    }

    /// The owner's page or its work ended, so the next page it opens is the user's.
    pub fn forget_agent_control(&self, project: Option<&str>, owner: &str) {
        if let Some(project) = given(project) {
            lock(&self.marked).remove(&GuestOwner::new(project, owner));
        }
    }

    /// Whether an agent had this owner's pages since the user last pressed in one.
    #[must_use]
    pub fn is_under_agent_control(&self, project: Option<&str>, owner: &str) -> bool {
        given(project)
            .is_some_and(|project| lock(&self.marked).contains(&GuestOwner::new(project, owner)))
    }

    /// The same for the owner of a page. False for a page without one.
    #[must_use]
    pub fn is_page_under_agent_control(&self, guest: &Guest) -> bool {
        let owner = guest.owner();
        owner.is_some_and(|owner| lock(&self.marked).contains(&owner))
    }

    /// Whether this is a pane's page that no agent has. Never a Design agent's, nor a page without an owner.
    #[must_use]
    pub fn is_users_page(&self, guest: &Guest) -> bool {
        guest.owner().is_some_and(|owner| {
            !is_design_agent_browser_owner(&owner.key) && !lock(&self.marked).contains(&owner)
        })
    }

    /// Connects to the page first when nothing is connected. False when no authenticator is in place.
    pub async fn arm(&self, guest: &Guest, surface: PasskeyGuardSurface) -> bool {
        if guest.is_destroyed() || !guest.driver.attach() {
            return false;
        }
        self.arm_attached(guest, surface).await
    }

    pub async fn arm_attached(&self, guest: &Guest, surface: PasskeyGuardSurface) -> bool {
        let is_installed = guest.driver.ensure_virtual_authenticator().await;
        // One that ended because the driver let go is no failure. The user has the page, unguarded on purpose.
        if !is_installed && !guest.is_destroyed() && guest.driver.is_attached() {
            self.parts.reports.failure(HandledFailure {
                source: FailureSource::PasskeyGuard,
                name: "VirtualAuthenticatorInstallFailed".to_owned(),
                tags: vec![("surface", surface.as_str().to_owned())],
                detail_tags: Vec::new(),
                level: FailureLevel::Error,
            });
        }
        is_installed
    }

    /// The user pressed a key or a button in the page. Outside a drive the page is theirs again, and the
    /// authenticator goes inside this call, ahead of the click that may ask for a passkey.
    pub fn release_agent_control(self: &Arc<Self>, guest: &Arc<Guest>) {
        if guest.is_destroyed() || self.parts.input.is_driving(guest.id) {
            return;
        }
        if let Some(owner) = guest.owner() {
            lock(&self.marked).remove(&owner);
        }
        if !self.let_go_of_users_page(guest) {
            // The driver stays for now, and the authenticator must not. It goes on by itself.
            drop(guest.driver.remove_virtual_authenticator());
        }
    }

    /// Takes the driver off a page that no agent has. `false` when it stays, or was not there.
    ///
    /// Asked when a page can have become the user's alone: at their press, at the end of the last call that
    /// waited for the page, and when an agent's size comes off it. A call that runs or waits keeps the driver,
    /// and its end asks again.
    pub fn let_go_of_users_page(self: &Arc<Self>, guest: &Arc<Guest>) -> bool {
        let (parts, id) = (&self.parts, guest.id);
        if guest.is_destroyed() || !self.is_users_page(guest) || !guest.driver.is_attached() {
            return false;
        }
        // A call that gave up before it took the page is over, and its burst is not.
        let (asks_again, page) = (Arc::clone(self), Arc::clone(guest));
        let after = move || {
            asks_again.let_go_of_users_page(&page);
        };
        if parts.input.after_burst(id, after) {
            return false;
        }
        let let_go = parts.queues.while_idle(id, || {
            // The size would go with the driver, between the user's press and their release, and the page would
            // move under the click. The pane shows a button that takes it off, and that asks again.
            let is_sized = parts
                .sizes
                .get(id)
                .is_some_and(|size| size.mechanism == ViewportMechanism::DeviceEmulation);
            if is_sized {
                return false;
            }
            parts.throttles.forget(id);
            guest.driver.let_go();
            guest.was_let_go.store(true, Ordering::SeqCst);
            true
        });
        let_go == Some(true)
    }

    /// Whether the driver let go of the page since an agent was last told. True once for each time.
    pub(crate) fn take_let_go_notice(&self, guest: &Guest) -> bool {
        guest.was_let_go.swap(false, Ordering::SeqCst)
    }
}
