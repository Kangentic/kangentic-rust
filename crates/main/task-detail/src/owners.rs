//! `detail-owner-registry.ts`: which window shows a task's detail, so that it is never shown twice.
//!
//! Each window reports the complete set of details it has mounted, and the registry works the changes out.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::clock::Clock;
use kangentic_shared_types::{Number, TaskDetailDestination, TaskDetailHost, TaskDetailOwner};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const OWNERSHIP_LOG_SIZE: usize = 200;

/// The task of one project.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedDetail {
    pub project_id: String,
    pub task_id: String,
}

impl OwnedDetail {
    #[must_use]
    pub fn new(project_id: impl Into<String>, task_id: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            task_id: task_id.into(),
        }
    }

    /// `detailKey(projectId, taskId)`
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}:{}", self.project_id, self.task_id)
    }
}

/// A detail that another window reported while `previous` still had it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DisplacedDetail {
    #[serde(flatten)]
    pub detail: OwnedDetail,
    pub previous: TaskDetailOwner,
}

/// What a report changed. The keys are [`OwnedDetail::key`].
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SyncOwnedResult {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub displaced: Vec<DisplacedDetail>,
}

/// What happened to the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum OwnershipAction {
    Resolve,
    Sync,
    ReleaseAll,
}

/// One line of the log a development build keeps.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnershipEvent {
    pub ts: i64,
    pub action: OwnershipAction,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub web_contents_id: Number,
    pub host: Option<TaskDetailHost>,
    pub detail: Value,
}

/// One owner in a [`RegistrySnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OwnerSnapshot {
    #[serde(flatten)]
    pub detail: OwnedDetail,
    #[serde(flatten)]
    pub owner: TaskDetailOwner,
}

/// The registry as the development tools show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RegistrySnapshot {
    pub owners: Vec<OwnerSnapshot>,
    pub recent: Vec<OwnershipEvent>,
}

struct OwnershipLog {
    clock: Arc<dyn Clock>,
    events: VecDeque<OwnershipEvent>,
}

/// The app has one.
#[derive(Default)]
pub struct DetailOwnerRegistry {
    owners: IndexMap<OwnedDetail, TaskDetailOwner>,
    log: Option<OwnershipLog>,
}

impl DetailOwnerRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps the last 200 events for [`Self::snapshot`]. The original does so only in a development build.
    #[must_use]
    pub fn with_log(clock: Arc<dyn Clock>) -> Self {
        let events = VecDeque::new();
        Self {
            owners: IndexMap::new(),
            log: Some(OwnershipLog { clock, events }),
        }
    }

    fn record(
        &mut self,
        action: OwnershipAction,
        about: Option<&OwnedDetail>,
        web_contents_id: Number,
        host: Option<TaskDetailHost>,
        detail: impl FnOnce() -> Value,
    ) {
        let Some(log) = &mut self.log else { return };
        log.events.push_back(OwnershipEvent {
            ts: log.clock.now_ms(),
            action,
            project_id: about.map(|about| about.project_id.clone()),
            task_id: about.map(|about| about.task_id.clone()),
            web_contents_id,
            host,
            detail: detail(),
        });
        while log.events.len() > OWNERSHIP_LOG_SIZE {
            log.events.pop_front();
        }
    }

    #[must_use]
    pub fn snapshot(&self) -> RegistrySnapshot {
        let owners = self.owners.iter().map(|(detail, owner)| OwnerSnapshot {
            detail: detail.clone(),
            owner: *owner,
        });
        let events = self.log.iter().flat_map(|log| &log.events);
        RegistrySnapshot {
            owners: owners.collect(),
            recent: events.cloned().collect(),
        }
    }

    /// Where the detail opens when `requester` asks for it. It changes nothing: the window reports what it
    /// mounts through [`Self::sync_owned`].
    pub fn resolve_open(
        &mut self,
        detail: &OwnedDetail,
        requester: TaskDetailOwner,
    ) -> TaskDetailDestination {
        let existing = self.owners.get(detail).copied();
        let focused = existing
            .filter(|owner| *owner == requester || owner.host == TaskDetailHost::TaskPopOut);
        let (web_contents_id, host) = (requester.web_contents_id, Some(requester.host));
        if let Some(owner) = focused {
            self.record(
                OwnershipAction::Resolve,
                Some(detail),
                web_contents_id,
                host,
                || json!({ "kind": "focused-existing" }),
            );
            return TaskDetailDestination::FocusedExisting { owner };
        }
        self.record(
            OwnershipAction::Resolve,
            Some(detail),
            web_contents_id,
            host,
            || json!({ "kind": "open-here", "closedElsewhere": existing }),
        );
        TaskDetailDestination::OpenHere {
            owner: requester,
            closed_elsewhere: existing,
        }
    }

    /// Takes over the complete set of details `reporter` has mounted.
    pub fn sync_owned(
        &mut self,
        reporter: TaskDetailOwner,
        entries: &[OwnedDetail],
    ) -> SyncOwnedResult {
        let reported: HashSet<&OwnedDetail> = entries.iter().collect();
        let mut result = SyncOwnedResult::default();
        self.owners.retain(|detail, owner| {
            let stays = *owner != reporter || reported.contains(detail);
            if !stays {
                result.removed.push(detail.key());
            }
            stays
        });
        for entry in entries {
            let owner = self.owners.get(entry).copied();
            if owner == Some(reporter) {
                continue;
            }
            if let Some(previous) = owner {
                result.displaced.push(DisplacedDetail {
                    detail: entry.clone(),
                    previous,
                });
            }
            self.owners.insert(entry.clone(), reporter);
            result.added.push(entry.key());
        }
        if result.added.is_empty() && result.removed.is_empty() {
            return result;
        }
        self.record(
            OwnershipAction::Sync,
            None,
            reporter.web_contents_id,
            Some(reporter.host),
            || {
                let displaced: Vec<String> = result
                    .displaced
                    .iter()
                    .map(|entry| entry.detail.key())
                    .collect();
                let mut seen = HashSet::new();
                let reported = entries.iter().filter(|entry| seen.insert(*entry));
                json!({
                    "added": result.added,
                    "removed": result.removed,
                    "displaced": displaced,
                    "reported": reported.map(OwnedDetail::key).collect::<Vec<_>>(),
                })
            },
        );
        result
    }

    /// Forgets a window that is gone.
    pub fn release_all_for(&mut self, web_contents_id: Number) {
        let mut dropped = Vec::new();
        self.owners.retain(|detail, owner| {
            let stays = owner.web_contents_id != web_contents_id;
            if !stays {
                dropped.push(detail.key());
            }
            stays
        });
        self.record(
            OwnershipAction::ReleaseAll,
            None,
            web_contents_id,
            None,
            || json!({ "dropped": dropped }),
        );
    }

    #[must_use]
    pub fn owner_of(&self, detail: &OwnedDetail) -> Option<TaskDetailOwner> {
        self.owners.get(detail).copied()
    }

    /// The details every other window has.
    #[must_use]
    pub fn owned_elsewhere(&self, web_contents_id: Number) -> Vec<OwnedDetail> {
        let elsewhere = self
            .owners
            .iter()
            .filter(|(_, owner)| owner.web_contents_id != web_contents_id);
        elsewhere.map(|(detail, _)| detail.clone()).collect()
    }

    /// How many details are open.
    #[must_use]
    pub fn len(&self) -> usize {
        self.owners.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.owners.is_empty()
    }
}
