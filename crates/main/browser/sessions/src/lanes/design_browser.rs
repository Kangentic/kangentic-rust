//! A Design agent's hidden page, which closes at the end of each piece of its work.
//!
//! Its address is kept, so the next turn starts where the last one drew from.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use kangentic_shared_domain::browser::design_agent_browser_owner;
use url::Url;

use crate::cookies::loopback::is_loopback_host;
use crate::host::outside::{FailureLevel, FailureSource, HandledFailure, Reports};
use crate::lanes::LaneManager;
use crate::pane::pane_reasons::PaneReasons;
use crate::registry::{PaneRegistry, PaneUnregisterReason, short};
use crate::sync::{caught, lock};

fn web_url(url: Option<&str>) -> Option<Url> {
    let url = Url::parse(url?).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

#[must_use]
pub fn is_web_url(url: Option<&str>) -> bool {
    web_url(url).is_some()
}

/// Whether the page comes from the server behind `served_url`. This computer's names are one host.
#[must_use]
pub fn is_on_server(page_url: Option<&str>, served_url: &str) -> bool {
    let (Some(page), Some(served)) = (web_url(page_url), web_url(Some(served_url))) else {
        return false;
    };
    if page.origin() == served.origin() {
        return true;
    }
    let is_here = |url: &Url| url.host_str().is_some_and(is_loopback_host);
    is_here(&page)
        && is_here(&served)
        && page.port_or_known_default() == served.port_or_known_default()
}

/// Called from the end of a session and from a move, which have more to do after it. So nothing here fails.
pub struct DesignBrowser {
    /// By task.
    last_urls: Mutex<HashMap<String, String>>,
    registry: Arc<PaneRegistry>,
    lanes: Arc<LaneManager>,
    reasons: Arc<PaneReasons>,
    reports: Arc<dyn Reports>,
}

impl DesignBrowser {
    #[must_use]
    pub fn new(
        registry: Arc<PaneRegistry>,
        lanes: Arc<LaneManager>,
        reasons: Arc<PaneReasons>,
        reports: Arc<dyn Reports>,
    ) -> Self {
        Self {
            last_urls: Mutex::default(),
            registry,
            lanes,
            reasons,
            reports,
        }
    }

    fn live_url(&self, owner: &str) -> Option<String> {
        let open = self
            .registry
            .list()
            .into_iter()
            .find(|surface| surface.task_id == owner && surface.alive)?;
        open.entry.url
    }

    /// 0 for work that failed, with a report of it.
    fn count(&self, stage: &'static str, work: impl FnOnce() -> usize) -> usize {
        caught(work).unwrap_or_else(|| {
            self.reports.failure(HandledFailure {
                source: FailureSource::DesignBrowser,
                name: "Panic".to_owned(),
                tags: vec![("stage", stage.to_owned())],
                detail_tags: Vec::new(),
                level: FailureLevel::Warning,
            });
            0
        })
    }

    /// Closes the page and keeps its address. Answers how many it closed.
    pub fn close(&self, task: &str, reason: PaneUnregisterReason) -> usize {
        let owner = design_agent_browser_owner(task);
        self.count("close", || {
            if let Some(url) = self.live_url(&owner).filter(|url| is_web_url(Some(url))) {
                lock(&self.last_urls).insert(task.to_owned(), url);
            }
            let closed = self.lanes.destroy_for_owner(&owner, reason);
            self.reasons.clear(&owner);
            if closed > 0 {
                tracing::info!(
                    "[design-browser] closed the Designer's page for task {}",
                    short(task)
                );
            }
            closed
        })
    }

    /// Closes the page and its address with it. After a move, another build may answer there.
    pub fn forget(&self, task: &str) -> usize {
        let closed = self.close(task, PaneUnregisterReason::LaneDestroyed);
        lock(&self.last_urls).remove(task);
        closed
    }

    /// The build served at this address stopped. A page or an address of another site stays.
    pub fn close_on_server(&self, task: &str, served_url: &str) -> usize {
        self.count("server_stopped", || {
            let live = self.live_url(&design_agent_browser_owner(task));
            if is_on_server(live.as_deref(), served_url) {
                return self.forget(task);
            }
            if is_on_server(self.remembered_url(task).as_deref(), served_url) {
                lock(&self.last_urls).remove(task);
            }
            0
        })
    }

    #[must_use]
    pub fn remembered_url(&self, task: &str) -> Option<String> {
        lock(&self.last_urls).get(task).cloned()
    }
}
