//! Adds up the memory of the user's processes when the computer runs low, by who they belong to.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::label::UNNAMED_LABEL;
use super::plan::{ByPid, index_by_pid, subtree_of};
use super::scan::{CommitRead, ScannedProcess};

/// How many of a task's largest processes are named.
pub const CENSUS_DETAIL_LIMIT: usize = 5;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMemoryCensusRequest {
    /// Kangentic's own processes.
    pub electron_pids: Vec<u32>,
    /// The program names of the agents, to count the ones an earlier session left.
    pub agent_process_names: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CensusSum {
    pub bytes: u64,
    pub count: u32,
}

impl CensusSum {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.count += 1;
    }
}

/// One of a task's largest processes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CensusDetail {
    pub label: String,
    pub bytes: u64,
    /// Older than the task's live terminal. `None` when it has none, or a time could not be read.
    pub predates_session: Option<bool>,
    /// The process that started it is gone.
    pub link_broken: bool,
}

/// What carries a task's tag outside its live terminals.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CensusTaggedSum {
    pub task_id: String,
    pub has_live_session: bool,
    pub bytes: u64,
    pub count: u32,
    /// Of these, what an earlier session of the task left.
    pub earlier_session: CensusSum,
    /// Of these, what is not from an earlier session and has no parent any more.
    pub parent_gone: CensusSum,
    pub earlier_agent: CensusSum,
    pub earlier_unlabeled: CensusSum,
    /// The copies of a label beyond its largest process.
    pub parent_gone_repeated: CensusSum,
    pub parent_gone_unlabeled: CensusSum,
    pub detail: Vec<CensusDetail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMemoryCensus {
    /// False where no reader measures memory.
    pub supported: bool,
    pub failed: bool,
    pub kangentic: CensusSum,
    pub live_pty: CensusSum,
    pub kangentic_children: CensusSum,
    pub tagged: Vec<CensusTaggedSum>,
    pub other_same_user: CensusSum,
    pub unmeasured_count: u32,
}

impl HostMemoryCensus {
    #[must_use]
    pub fn empty(supported: bool, failed: bool) -> Self {
        Self {
            supported,
            failed,
            ..Self::default()
        }
    }
}

/// The first process of a live terminal, and its task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CensusLiveRoot {
    pub pid: u32,
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Candidate<'a> {
    process: &'a ScannedProcess,
    bytes: u64,
    predates_session: Option<bool>,
    link_broken: bool,
}

#[derive(Debug, Clone, Default)]
struct TaggedCandidates<'a> {
    sum: CensusTaggedSum,
    /// The largest first.
    largest: Vec<Candidate<'a>>,
    earlier: Vec<Candidate<'a>>,
    parent_gone: Vec<Candidate<'a>>,
}

impl<'a> TaggedCandidates<'a> {
    fn keep_largest(&mut self, candidate: Candidate<'a>) {
        let smaller = self
            .largest
            .iter()
            .position(|kept| candidate.bytes > kept.bytes);
        self.largest
            .insert(smaller.unwrap_or(self.largest.len()), candidate);
        self.largest.truncate(CENSUS_DETAIL_LIMIT);
    }
}

/// The sums, before the processes in them have names.
#[derive(Debug, Clone)]
pub struct UnnamedCensus<'a> {
    totals: HostMemoryCensus,
    tagged: Vec<TaggedCandidates<'a>>,
}

fn is_parent_link_broken(scanned: &ScannedProcess, by_pid: &ByPid<'_>) -> bool {
    let Some(parent) = by_pid.get(&scanned.parent_pid) else {
        return true;
    };
    if parent.pid == scanned.pid {
        return true;
    }
    matches!((scanned.started_at_ms, parent.started_at_ms), (Some(own), Some(parents)) if own < parents)
}

/// Adds up one scan that read the committed memory.
#[must_use]
pub fn sum_census<'a>(
    processes: &'a [ScannedProcess],
    electron_pids: &HashSet<u32>,
    live_roots: &[CensusLiveRoot],
) -> UnnamedCensus<'a> {
    let by_pid = index_by_pid(processes);
    let mut under_live_pty = HashSet::new();
    let mut live_tasks = HashSet::new();
    let mut newest_root_start: HashMap<&str, i64> = HashMap::new();
    for root in live_roots {
        let task_id = root
            .task_id
            .as_deref()
            .filter(|task_id| !task_id.is_empty());
        live_tasks.extend(task_id);
        let Some(&process) = by_pid.get(&root.pid) else {
            continue;
        };
        if let (Some(task_id), Some(started_at)) = (task_id, process.started_at_ms) {
            let newest = newest_root_start.entry(task_id).or_insert(started_at);
            *newest = started_at.max(*newest);
        }
        let under = subtree_of(process, processes, electron_pids);
        under_live_pty.extend(under.iter().map(|scanned| scanned.pid));
    }
    let live_root_pids: HashSet<u32> = live_roots.iter().map(|root| root.pid).collect();
    let below_kangentic: HashSet<u32> = electron_pids
        .iter()
        .filter_map(|pid| by_pid.get(pid))
        .flat_map(|process| subtree_of(process, processes, &live_root_pids))
        .map(|scanned| scanned.pid)
        .collect();

    let mut totals = HostMemoryCensus::empty(true, false);
    let mut tagged: IndexMap<&str, TaggedCandidates> = IndexMap::new();
    for scanned in processes {
        let bytes = match scanned.commit {
            CommitRead::NotRead => continue,
            CommitRead::Unreadable => {
                totals.unmeasured_count += 1;
                continue;
            }
            CommitRead::Bytes(bytes) => bytes,
        };
        if electron_pids.contains(&scanned.pid) {
            totals.kangentic.add(bytes);
            continue;
        }
        if under_live_pty.contains(&scanned.pid) {
            totals.live_pty.add(bytes);
            continue;
        }
        if below_kangentic.contains(&scanned.pid) {
            totals.kangentic_children.add(bytes);
            continue;
        }
        let Some(tag) = scanned.tag.as_deref().filter(|tag| !tag.is_empty()) else {
            totals.other_same_user.add(bytes);
            continue;
        };
        let task = tagged.entry(tag).or_insert_with(|| TaggedCandidates {
            sum: CensusTaggedSum {
                task_id: tag.to_owned(),
                has_live_session: live_tasks.contains(tag),
                ..CensusTaggedSum::default()
            },
            ..TaggedCandidates::default()
        });
        task.sum.bytes += bytes;
        task.sum.count += 1;
        let candidate = Candidate {
            process: scanned,
            bytes,
            predates_session: newest_root_start
                .get(tag)
                .zip(scanned.started_at_ms)
                .map(|(root_start, started_at)| started_at < *root_start),
            link_broken: is_parent_link_broken(scanned, &by_pid),
        };
        if candidate.predates_session == Some(true) {
            task.sum.earlier_session.add(bytes);
            task.earlier.push(candidate);
        } else if candidate.link_broken {
            task.sum.parent_gone.add(bytes);
            if task.sum.has_live_session {
                task.parent_gone.push(candidate);
            }
        }
        task.keep_largest(candidate);
    }
    UnnamedCensus {
        totals,
        tagged: tagged.into_values().collect(),
    }
}

/// Whether a label names one of the agents, as the program or as the script it runs.
#[must_use]
pub fn label_is_agent(label: &str, agent_process_names: &[String]) -> bool {
    let label = label.to_lowercase();
    let script = label
        .rfind(" (")
        .filter(|start| *start > 0)
        .and_then(|start| label[start + 2..].strip_suffix(')'))
        .map(|script| script.strip_suffix(".exe").unwrap_or(script));
    agent_process_names.iter().any(|name| {
        let name = name.to_lowercase();
        name == label || Some(name.as_str()) == script
    })
}

impl<'a> UnnamedCensus<'a> {
    /// The processes whose names the census needs, each once.
    #[must_use]
    pub fn label_targets(&self) -> Vec<&'a ScannedProcess> {
        let largest = self.tagged.iter().flat_map(|task| &task.largest);
        let counted = self
            .tagged
            .iter()
            .flat_map(|task| task.earlier.iter().chain(&task.parent_gone));
        let targets: IndexMap<u32, &ScannedProcess> = largest
            .chain(counted)
            .map(|candidate| (candidate.process.pid, candidate.process))
            .collect();
        targets.into_values().collect()
    }

    /// Counts the labels, and names the largest processes. Every other label stays here.
    #[must_use]
    pub fn named(
        self,
        labels: &HashMap<u32, String>,
        agent_process_names: &[String],
    ) -> HostMemoryCensus {
        let label_of = |candidate: &Candidate| labels.get(&candidate.process.pid);
        let tagged = self.tagged.into_iter().map(|task| {
            let mut sum = task.sum;
            for candidate in &task.earlier {
                match label_of(candidate) {
                    None => sum.earlier_unlabeled.add(candidate.bytes),
                    Some(label) if label_is_agent(label, agent_process_names) => {
                        sum.earlier_agent.add(candidate.bytes);
                    }
                    Some(_) => {}
                }
            }
            let mut largest_by_label: HashMap<String, u64> = HashMap::new();
            for candidate in &task.parent_gone {
                let Some(label) = label_of(candidate) else {
                    sum.parent_gone_unlabeled.add(candidate.bytes);
                    continue;
                };
                // Every one but the largest counts, so the smaller of two is added as they come.
                match largest_by_label.get_mut(&label.to_lowercase()) {
                    Some(largest) => {
                        sum.parent_gone_repeated.add(candidate.bytes.min(*largest));
                        *largest = candidate.bytes.max(*largest);
                    }
                    None => {
                        largest_by_label.insert(label.to_lowercase(), candidate.bytes);
                    }
                }
            }
            let named = task.largest.iter().map(|candidate| CensusDetail {
                label: label_of(candidate)
                    .map_or(UNNAMED_LABEL, String::as_str)
                    .to_owned(),
                bytes: candidate.bytes,
                predates_session: candidate.predates_session,
                link_broken: candidate.link_broken,
            });
            sum.detail = named.collect();
            sum
        });
        HostMemoryCensus {
            tagged: tagged.collect(),
            ..self.totals
        }
    }
}
