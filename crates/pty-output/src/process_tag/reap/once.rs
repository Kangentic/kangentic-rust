//! One reap: ask, wait, force what is left, and check that it went.

use std::collections::{BTreeSet, HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_types::{LeftoverProcessOutcome as Outcome, LeftoverProcessPlace as Place};
use serde::{Deserialize, Serialize};

use super::{
    KeptExplanation, LeftoverEntry, REAP_GRACE_MS, ReapError, ReapFailureCode, ReapPass, SURVIVOR_CHECK_MS,
    Surroundings, TaggedReapTask, UNNAMED_LABEL, describe, kill_all, live_root_pids, running_identities,
    scan, scopes_of,
};
use crate::process_tag::plan::{
    EarlierPass, KeptBecause, ProcessTable, ReapPlan, ReapPlanInput, ReapTaskScope, connection_query_of,
    is_inside_directory, plan_reap,
};
use crate::process_tag::scan::{
    KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ScanOptions, ScannedProcess,
    ToolFailureCause,
};

/// How far up a tree a survivor is followed to the process it is reported under.
const PARENT_LIMIT: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggedReapRequest {
    pub tasks: Vec<TaggedReapTask>,
    pub main_pid: u32,
    /// False when the user turned stopping off, and then the answer only says what runs.
    pub stop: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaggedReapResult {
    pub killed_pids: Vec<u32>,
    pub unreadable_count: u32,
    pub failure_reason: Option<String>,
    pub failure_code: Option<ReapFailureCode>,
    pub failure_pass: Option<ReapPass>,
    pub failure_cause: Option<ToolFailureCause>,
    pub entries: Vec<LeftoverEntry>,
}

/// Stops what the tasks left running in their folders.
pub fn reap_tagged_once(
    request: &TaggedReapRequest,
    reader: &impl ProcessReader,
    surroundings: &impl Surroundings,
) -> TaggedReapResult {
    let failed_before = |code: ReapFailureCode, error: &ReapError| TaggedReapResult {
        failure_reason: Some(error.to_string()),
        failure_code: Some(code),
        ..TaggedReapResult::default()
    };
    let tasks = match scopes_of(&request.tasks, surroundings) {
        Ok(tasks) => tasks,
        Err(error) => return failed_before(ReapFailureCode::ReapError, &error),
    };
    if tasks.is_empty() {
        return TaggedReapResult::default();
    }
    if let Err(error) = reader.ready() {
        return failed_before(ReapFailureCode::ReaderLoad, &error.into());
    }
    let mut reap = Reap {
        reader,
        surroundings,
        tasks: &tasks,
        main_pid: request.main_pid,
        pass: ReapPass::First,
        killed: BTreeSet::new(),
        entries_if_it_fails: Vec::new(),
    };
    match reap.run(request.stop) {
        Ok((unreadable_count, entries)) => TaggedReapResult {
            killed_pids: reap.killed.into_iter().collect(),
            unreadable_count,
            entries,
            ..TaggedReapResult::default()
        },
        Err(error) => TaggedReapResult {
            killed_pids: reap.killed.into_iter().collect(),
            failure_reason: Some(error.to_string()),
            failure_code: Some(error.code()),
            failure_pass: Some(reap.pass),
            failure_cause: error.cause(),
            entries: reap.entries_if_it_fails,
            ..TaggedReapResult::default()
        },
    }
}

type ByPid<'a> = HashMap<u32, &'a ScannedProcess>;

fn by_pid(processes: &[ScannedProcess]) -> ByPid<'_> {
    processes.iter().map(|scanned| (scanned.pid, scanned)).collect()
}

/// The process, its parent, and so on up, as far as a survivor is followed.
fn lineage<'a>(scanned: &'a ScannedProcess, by_pid: &ByPid<'a>) -> impl Iterator<Item = &'a ScannedProcess> {
    std::iter::successors(Some(scanned), |scanned| {
        let parent = by_pid.get(&scanned.parent_pid).copied();
        parent.filter(|parent| parent.pid != scanned.pid)
    })
}

/// A process that outlived the forced stop, and hangs under no process the first look reported.
struct Orphan<'a> {
    process: &'a ScannedProcess,
    task_id: &'a str,
}

/// Leaves out each orphan that hangs under another of the same task.
fn top_orphans<'a>(orphans: Vec<Orphan<'a>>, by_pid: &ByPid<'a>) -> Vec<Orphan<'a>> {
    let task_by_pid: HashMap<u32, &str> = orphans
        .iter()
        .map(|orphan| (orphan.process.pid, orphan.task_id))
        .collect();
    let is_under_another = |orphan: &Orphan<'a>| {
        lineage(orphan.process, by_pid)
            .skip(1)
            .take(PARENT_LIMIT)
            .any(|parent| task_by_pid.get(&parent.pid) == Some(&orphan.task_id))
    };
    orphans
        .into_iter()
        .filter(|orphan| !is_under_another(orphan))
        .collect()
}

/// What the first look found, ready to be told with whatever came of it.
struct Report<'a> {
    plan: ReapPlan<'a>,
    labels: HashMap<u32, String>,
    tasks: &'a IndexMap<String, ReapTaskScope>,
    case_insensitive_paths: bool,
}

impl<'a> Report<'a> {
    fn entry(&self, scanned: &ScannedProcess, task_id: &str, outcome: Outcome) -> LeftoverEntry {
        let label = self.labels.get(&scanned.pid);
        LeftoverEntry {
            task_id: task_id.to_owned(),
            pid: scanned.pid,
            start_key: scanned.start_key.clone(),
            label: label.map_or(UNNAMED_LABEL, String::as_str).to_owned(),
            outcome,
            reason: None,
            because: None,
            place: self.place_of(scanned, task_id),
        }
    }

    fn place_of(&self, scanned: &ScannedProcess, task_id: &str) -> Place {
        let worktree = self
            .tasks
            .get(task_id)
            .and_then(|scope| scope.worktree_path.as_deref());
        let directory = scanned.working_directory.as_deref();
        match worktree.zip(directory.filter(|directory| !directory.is_empty())) {
            Some((worktree, directory))
                if is_inside_directory(directory, worktree, self.case_insensitive_paths) =>
            {
                Place::Worktree
            }
            _ => Place::Project,
        }
    }

    /// The top of each tree, then the orphans, then what was kept.
    fn entries(
        &self,
        outcome_of: impl Fn(u32) -> Outcome,
        orphans: Vec<LeftoverEntry>,
    ) -> Vec<LeftoverEntry> {
        let roots = self.plan.roots.iter().map(|root| {
            let outcome = outcome_of(root.process.pid);
            self.entry(root.process, root.task_id, outcome)
        });
        let kept = self.plan.kept.iter().map(|kept| LeftoverEntry {
            reason: Some(kept.reason),
            because: Some(self.explain(kept.because)),
            ..self.entry(kept.process, kept.task_id, Outcome::Kept)
        });
        roots.chain(orphans).chain(kept).collect()
    }

    fn explain(&self, because: KeptBecause) -> KeptExplanation {
        let evidence_label = because.evidence_pid.and_then(|pid| self.labels.get(&pid));
        KeptExplanation {
            basis: because.basis,
            evidence_pid: because.evidence_pid,
            evidence_label: evidence_label.cloned(),
        }
    }
}

struct Reap<'a, Reader, Around> {
    reader: &'a Reader,
    surroundings: &'a Around,
    tasks: &'a IndexMap<String, ReapTaskScope>,
    main_pid: u32,
    pass: ReapPass,
    killed: BTreeSet<u32>,
    /// What to say when a later look fails: a process that was asked to stop counts as still running.
    entries_if_it_fails: Vec<LeftoverEntry>,
}

impl<'a, Reader: ProcessReader, Around: Surroundings> Reap<'a, Reader, Around> {
    fn run(&mut self, stop: bool) -> Result<(u32, Vec<LeftoverEntry>), ReapError> {
        let first_scan = scan(self.reader, ScanOptions::default())?;
        let live_roots = live_root_pids(self.surroundings);
        let input = self.input(&first_scan.processes, &live_roots, None);
        let connections = self.connections_for(input)?;
        let plan = plan_reap(ReapPlanInput {
            connections: Some(&connections),
            ..input
        });
        let report = Report {
            labels: self.labels_of(&plan, &first_scan.processes),
            plan,
            tasks: self.tasks,
            case_insensitive_paths: self.case_insensitive_paths(),
        };
        let first = &report.plan;
        if !stop || first.targets.is_empty() {
            let entries = report.entries(|_| Outcome::Kept, Vec::new());
            return Ok((first_scan.unreadable_count, entries));
        }
        self.entries_if_it_fails = report.entries(|_| Outcome::Failed, Vec::new());
        self.killed
            .extend(kill_all(self.reader, &first.targets, KillStrength::Graceful));
        self.surroundings.wait(REAP_GRACE_MS);

        self.pass = ReapPass::Second;
        let second_scan = scan(self.reader, ScanOptions::default())?;
        let live_roots = live_root_pids(self.surroundings);
        let earlier = EarlierPass {
            kept: first.kept_identities.clone(),
            kept_outside: first.kept_outside_identities.clone(),
            signalled: identities_of(first.targets.iter().copied()),
        };
        let input = self.input(&second_scan.processes, &live_roots, Some(&earlier));
        let connections = self.connections_for(input)?;
        let second = plan_reap(ReapPlanInput {
            connections: Some(&connections),
            ..input
        });
        self.killed
            .extend(kill_all(self.reader, &second.targets, KillStrength::Force));
        let running = running_identities(&second_scan);
        let is_listed = first
            .roots
            .iter()
            .any(|root| running.contains(&root.process.identity()));
        if second.targets.is_empty() && !is_listed {
            let entries = report.entries(|_| Outcome::Stopped, Vec::new());
            return Ok((second_scan.unreadable_count, entries));
        }
        self.surroundings.wait(SURVIVOR_CHECK_MS);

        self.pass = ReapPass::Last;
        let last_scan = scan(self.reader, ScanOptions::default())?;
        let survivors = Survivors::of(
            first,
            &second,
            &second_scan.processes,
            &running_identities(&last_scan),
        );
        let outcome_of = |pid| {
            if survivors.failed_roots.contains(&pid) {
                Outcome::Failed
            } else {
                Outcome::Stopped
            }
        };
        let entries = report.entries(outcome_of, self.orphan_entries(&report, &survivors.orphans));
        Ok((last_scan.unreadable_count, entries))
    }

    fn case_insensitive_paths(&self) -> bool {
        self.surroundings.platform().has_case_insensitive_paths()
    }

    fn input<'scan>(
        &self,
        processes: &'scan [ScannedProcess],
        live_root_pids: &'scan [u32],
        earlier: Option<&'scan EarlierPass>,
    ) -> ReapPlanInput<'scan>
    where
        'a: 'scan,
    {
        ReapPlanInput {
            table: ProcessTable {
                processes,
                main_pid: self.main_pid,
                live_root_pids,
            },
            tasks: self.tasks,
            case_insensitive_paths: self.case_insensitive_paths(),
            connections: None,
            earlier,
        }
    }

    /// Who is connected to what the task runs. It decides what is shared with somebody else.
    fn connections_for(&self, input: ReapPlanInput<'_>) -> Result<LocalConnectionRead, ReapError> {
        let query = connection_query_of(input);
        if query.listeners.is_empty() {
            return Ok(LocalConnectionRead::default());
        }
        Ok(self.reader.connections(&query.listeners, &query.clients)?)
    }

    /// Names everything the report mentions, in one question, while it still runs.
    fn labels_of(&self, plan: &ReapPlan<'_>, processes: &[ScannedProcess]) -> HashMap<u32, String> {
        let by_pid = by_pid(processes);
        let roots = plan.roots.iter().map(|root| root.process);
        let kept = plan.kept.iter().map(|kept| kept.process);
        let evidence_pids = plan.kept.iter().filter_map(|kept| kept.because.evidence_pid);
        let evidence = evidence_pids.filter_map(|pid| by_pid.get(&pid).copied());
        let mentioned: IndexMap<u32, &ScannedProcess> = roots
            .chain(kept)
            .chain(evidence)
            .map(|scanned| (scanned.pid, scanned))
            .collect();
        let mentioned: Vec<&ScannedProcess> = mentioned.into_values().collect();
        describe(self.reader, &mentioned)
    }

    /// An orphan's pid may have been another process's in the first look, so it is named again.
    fn orphan_entries(&self, report: &Report<'_>, orphans: &[Orphan<'_>]) -> Vec<LeftoverEntry> {
        let processes: Vec<&ScannedProcess> = orphans.iter().map(|orphan| orphan.process).collect();
        let mut labels = describe(self.reader, &processes);
        orphans
            .iter()
            .map(|orphan| LeftoverEntry {
                label: labels
                    .remove(&orphan.process.pid)
                    .unwrap_or_else(|| UNNAMED_LABEL.to_owned()),
                ..report.entry(orphan.process, orphan.task_id, Outcome::Failed)
            })
            .collect()
    }
}

/// What the last look still found.
struct Survivors<'a> {
    /// The reported processes that run, or that have something under them that does.
    failed_roots: HashSet<u32>,
    orphans: Vec<Orphan<'a>>,
}

impl<'a> Survivors<'a> {
    fn of(
        first: &ReapPlan<'_>,
        second: &ReapPlan<'a>,
        second_processes: &'a [ScannedProcess],
        running: &HashSet<ProcessIdentity>,
    ) -> Self {
        let is_running = |scanned: &ScannedProcess| running.contains(&scanned.identity());
        let reported = identities_of(first.roots.iter().map(|root| root.process));
        let reported_and_running = first.roots.iter().filter(|root| is_running(root.process));
        let mut failed_roots: HashSet<u32> = reported_and_running.map(|root| root.process.pid).collect();
        let second_by_pid = by_pid(second_processes);
        let second_roots = second.roots.iter().map(|root| (root.process.pid, root.task_id));
        let task_by_root: HashMap<u32, &str> = second_roots.collect();
        let mut orphans = Vec::new();
        for &survivor in second.targets.iter().filter(|target| is_running(target)) {
            let reported_root = lineage(survivor, &second_by_pid)
                .take(PARENT_LIMIT + 1)
                .find(|scanned| reported.contains(&scanned.identity()));
            if let Some(root) = reported_root {
                failed_roots.insert(root.pid);
                continue;
            }
            let task_id = lineage(survivor, &second_by_pid)
                .take(PARENT_LIMIT)
                .find_map(|scanned| task_by_root.get(&scanned.pid).copied());
            orphans.extend(task_id.map(|task_id| Orphan {
                process: survivor,
                task_id,
            }));
        }
        Self {
            failed_roots,
            orphans: top_orphans(orphans, &second_by_pid),
        }
    }
}

fn identities_of<'a>(processes: impl Iterator<Item = &'a ScannedProcess>) -> HashSet<ProcessIdentity> {
    processes.map(ScannedProcess::identity).collect()
}
