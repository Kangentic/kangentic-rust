//! Sends passkey requests to a virtual authenticator while an agent has a page.
//!
//! Otherwise the system draws its own "Choose a passkey" box, on a page nobody is there to answer. A request
//! the browser has handed to the system never comes back, so the authenticator has to be in place before the
//! page's first load. That is why an owner is marked before its page exists.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use kangentic_shared_domain::browser::is_design_agent_browser_owner;

use crate::drive::agent_input::AgentInputSignal;
use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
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

pub struct PasskeyGuard {
    /// Whose pages an agent had since the user last pressed in one. Never by cookie jar, because the Command
    /// Terminals of a project share one.
    marked: Mutex<HashSet<GuestOwner>>,
    input: Arc<AgentInputSignal>,
    reports: Arc<dyn Reports>,
}

fn given(value: Option<&str>) -> Option<&str> {
    value.filter(|value| !value.is_empty())
}

impl PasskeyGuard {
    #[must_use]
    pub fn new(input: Arc<AgentInputSignal>, reports: Arc<dyn Reports>) -> Self {
        Self {
            marked: Mutex::default(),
            input,
            reports,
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

    /// Connects to the page first when nothing is connected. False when no authenticator is in place.
    pub async fn arm(&self, guest: &Guest, surface: PasskeyGuardSurface) -> bool {
        if guest.is_destroyed() || !guest.driver.attach() {
            return false;
        }
        self.arm_attached(guest, surface).await
    }

    pub async fn arm_attached(&self, guest: &Guest, surface: PasskeyGuardSurface) -> bool {
        let is_installed = guest.driver.ensure_virtual_authenticator().await;
        if !is_installed && !guest.is_destroyed() {
            self.reports.failure(HandledFailure {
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
    pub fn release_agent_control(&self, guest: &Guest) {
        if guest.is_destroyed() || self.input.is_driving(guest.id) {
            return;
        }
        // Goes on by itself.
        drop(guest.driver.remove_virtual_authenticator());
        if let Some(owner) = guest.owner() {
            lock(&self.marked).remove(&owner);
        }
    }
}
