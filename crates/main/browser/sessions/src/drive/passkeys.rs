//! Sends passkey requests to a virtual authenticator while an agent has a page.
//!
//! Otherwise the system draws its own "Choose a passkey" box, on a page nobody is there to answer. A request
//! the browser has handed to the system never comes back, so the authenticator has to be in place before the
//! page's first load. That is why an owner is marked before its page exists.

use std::sync::{Arc, Mutex};

use kangentic_shared_domain::browser::{
    browser_partition_for_owner, is_design_agent_browser_owner,
};

use crate::drive::agent_input::AgentInputSignal;
use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use crate::registry::guests::Guest;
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
    /// The cookie jars of the owners an agent has.
    jars: Mutex<Vec<String>>,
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
            jars: Mutex::default(),
            input,
            reports,
        }
    }

    /// An agent has this owner's pages now. A Design agent is never marked: its page uses the task's jar, so a
    /// mark would reach the pane the user opens to sign in.
    pub fn mark_agent_control(&self, project: Option<&str>, owner: Option<&str>) {
        let (Some(project), Some(owner)) = (given(project), given(owner)) else {
            return;
        };
        if is_design_agent_browser_owner(owner) {
            return;
        }
        let jar = browser_partition_for_owner(Some(project), Some(owner));
        let mut jars = lock(&self.jars);
        if !jars.contains(&jar) {
            jars.push(jar);
        }
    }

    /// The owner's work ended.
    pub fn forget_agent_control(&self, project: Option<&str>, owner: &str) {
        if let Some(project) = given(project) {
            let jar = browser_partition_for_owner(Some(project), Some(owner));
            lock(&self.jars).retain(|marked| *marked != jar);
        }
    }

    /// Whether a page with this cookie jar belongs to a marked owner.
    #[must_use]
    pub fn is_under_agent_control(&self, jar: &str) -> bool {
        lock(&self.jars).iter().any(|marked| marked == jar)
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
        lock(&self.jars).retain(|marked| *marked != guest.jar);
    }
}
