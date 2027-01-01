//! `src/main/remote/port-forward-plan.ts`: which ports of a host answer on this computer, worked out from the
//! ports the tasks hold and the projects they are in.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::SharedAnswer;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{PortForwardStatus, RemoteHostRequest};
use kangentic_shared_domain::js::first_units;

use crate::error::{HostError, Result};
use crate::hosting::remote_host_service::SendToLinks;
use crate::report::{ReportSource, Reporter};
use crate::timers::Timers;
use crate::{Log, lock, share};

/// How long a change waits for others.
const DEBOUNCE: Duration = Duration::from_millis(100);

/// A port a task of a project holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortLease {
    pub port: u16,
    pub project_id: String,
}

/// A project, and the host it is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectHost {
    pub project_id: String,
    pub host_id: Option<String>,
}

pub type ListLeases = Arc<dyn Fn() -> Result<Vec<PortLease>> + Send + Sync>;
pub type ListProjectHosts = Arc<dyn Fn() -> Result<Vec<ProjectHost>> + Send + Sync>;

pub struct PortForwardPlanDeps {
    pub leases: ListLeases,
    /// The projects in use. A removed host's are hidden, and its ports are not wanted.
    pub projects: ListProjectHosts,
    pub send: SendToLinks,
    pub log: Log,
    pub reporter: Arc<dyn Reporter>,
}

struct Shared {
    deps: PortForwardPlanDeps,
    /// What each host was told last.
    sent: Mutex<IndexMap<String, BTreeSet<u16>>>,
    timer: Timers,
    /// One pass at a time, in the order they were asked for.
    turn: tokio::sync::Mutex<()>,
}

/// A clone is the same plan.
#[derive(Clone)]
pub struct PortForwardPlan(Arc<Shared>);

impl PortForwardPlan {
    #[must_use]
    pub fn new(deps: PortForwardPlanDeps) -> Self {
        Self(Arc::new(Shared {
            deps,
            sent: Mutex::default(),
            timer: Timers::default(),
            turn: tokio::sync::Mutex::default(),
        }))
    }

    /// Tell the hosts soon, once for a burst of changes.
    pub fn schedule(&self) {
        if self.0.timer.is_armed("") {
            return;
        }
        let plan = Arc::downgrade(&self.0);
        self.0.timer.arm("", DEBOUNCE, move || {
            if let Some(plan) = plan.upgrade() {
                drop(Self(plan).sync_now());
            }
        });
    }

    /// The process that holds the links is a new one, and knows nothing.
    pub fn resend(&self) {
        lock(&self.0.sent).clear();
        self.schedule();
    }

    /// The host's link is a new one, and knows nothing.
    pub fn resend_host(&self, host_id: &str) {
        lock(&self.0.sent).shift_remove(host_id);
        self.schedule();
    }

    /// Tell each host what changed for it. It goes on when nobody waits.
    pub fn sync_now(&self) -> SharedAnswer<()> {
        let plan = self.0.clone();
        share(async move {
            let _turn = plan.turn.lock().await;
            if let Err(error) = plan.send().await {
                let reporter = &plan.deps.reporter;
                reporter.report(ReportSource::Host, &error, "port_forward_plan", None);
            }
        })
    }

    /// The host a project is on.
    ///
    /// # Errors
    /// When the projects cannot be read.
    pub fn host_of_project(&self, project_id: &str) -> Result<Option<String>> {
        let projects = (self.0.deps.projects)()?;
        let project = projects
            .into_iter()
            .find(|project| project.project_id == project_id);
        Ok(project.and_then(|project| project.host_id))
    }

    /// How each forwarded port of a host is. None of them when it cannot be told.
    pub fn status_of(&self, host_id: &str) -> Later<Vec<PortForwardStatus>> {
        let host_id = host_id.to_owned();
        let answer = (self.0.deps.send)(RemoteHostRequest::ListForwards {
            host_id: host_id.clone(),
        });
        let log = self.0.deps.log.clone();
        Box::pin(async move {
            let statuses = answer.await.and_then(|answer| {
                serde_json::from_value(answer.unwrap_or_default())
                    .map_err(|error| HostError::new(error.to_string()))
            });
            statuses.unwrap_or_else(|error| {
                let host = first_units(&host_id, 8);
                log(&format!(
                    "could not read the forwarded ports of {host}: {error}"
                ));
                Vec::new()
            })
        })
    }
}

impl Shared {
    fn wanted(&self) -> Result<IndexMap<String, BTreeSet<u16>>> {
        let projects = (self.deps.projects)()?.into_iter();
        let host_of: HashMap<String, String> = projects
            .filter_map(|project| Some((project.project_id, project.host_id?)))
            .collect();
        let mut by_host: IndexMap<String, BTreeSet<u16>> = IndexMap::new();
        for lease in (self.deps.leases)()? {
            if let Some(host_id) = host_of.get(&lease.project_id) {
                by_host
                    .entry(host_id.clone())
                    .or_default()
                    .insert(lease.port);
            }
        }
        Ok(by_host)
    }

    async fn send(&self) -> Result<()> {
        let mut wanted = self.wanted()?;
        for host_id in lock(&self.sent).keys() {
            wanted.entry(host_id.clone()).or_default();
        }
        for (host_id, ports) in wanted {
            if lock(&self.sent).get(&host_id) == Some(&ports) {
                continue;
            }
            let request = RemoteHostRequest::SetForwards {
                host_id: host_id.clone(),
                ports: ports.iter().copied().collect(),
            };
            match (self.deps.send)(request).await {
                Ok(_) => {
                    lock(&self.sent).insert(host_id, ports);
                }
                Err(error) => {
                    let host = first_units(&host_id, 8);
                    (self.deps.log)(&format!(
                        "could not send the forwarded ports of {host}: {error}"
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
