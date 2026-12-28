//! Which processes one scan lets a finished task stop.
//!
//! The tag alone reaches too far: a tmux server, a daemon or an editor the agent happened to start first
//! has it too, and goes on serving other work. So a process is stopped only when it carries the task's
//! tag, works in the task's folders, nothing under it or connected to it shows that other work uses it,
//! and it is not Kangentic's, a live terminal's, a visible app's or a tmux server's. Do not relax any of it.

use std::collections::{HashMap, HashSet, VecDeque};

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_types::LeftoverKeptReason as KeptReason;
use serde::{Deserialize, Serialize};

use super::scan::{LocalConnectionRead, ProcessIdentity, ProcessRole, ScannedProcess};

/// Windows keeps the lowest pids for itself, and pid 1 is the first process elsewhere.
const LOWEST_KILLABLE_PID: u32 = 4;
/// The first process of macOS, which takes in a process whose parent ended.
pub(super) const LAUNCHD_PID: u32 = 1;
const MAX_TREE_DEPTH: usize = 64;

/// Where a task's own processes work.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReapTaskScope {
    pub directories: Vec<String>,
    pub worktree_path: Option<String>,
}

/// The processes, and the ones among them that are Kangentic's.
#[derive(Debug, Clone, Copy)]
pub struct ProcessTable<'a> {
    pub processes: &'a [ScannedProcess],
    pub main_pid: u32,
    /// The first process of every live terminal.
    pub live_root_pids: &'a [u32],
}

/// What the first look decided, for the second one.
#[derive(Debug, Clone, Default)]
pub struct EarlierPass {
    /// What it kept. The second look keeps these too.
    pub kept: HashSet<ProcessIdentity>,
    /// Of those, what it kept only because a process of the task itself works elsewhere.
    pub kept_outside: HashSet<ProcessIdentity>,
    /// What it asked to stop.
    pub signalled: HashSet<ProcessIdentity>,
}

#[derive(Debug, Clone, Copy)]
pub struct ReapPlanInput<'a> {
    pub table: ProcessTable<'a>,
    /// The finished tasks, by id.
    pub tasks: &'a IndexMap<String, ReapTaskScope>,
    /// Windows and macOS compare paths without case.
    pub case_insensitive_paths: bool,
    pub connections: Option<&'a LocalConnectionRead>,
    pub earlier: Option<&'a EarlierPass>,
}

/// What the choice to keep a process rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeptBasis {
    /// What it is: a visible app, or a tmux server.
    Role,
    /// A process under it.
    Descendant,
    /// A client connected to it.
    Connection,
    /// Every process under it is kept.
    Children,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeptBecause {
    pub basis: KeptBasis,
    /// The process under it, or the client.
    pub evidence_pid: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReportedProcess<'a> {
    pub process: &'a ScannedProcess,
    pub task_id: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptProcess<'a> {
    pub process: &'a ScannedProcess,
    pub task_id: &'a str,
    pub reason: KeptReason,
    pub because: KeptBecause,
}

#[derive(Debug, Clone, Default)]
pub struct ReapPlan<'a> {
    /// Every process to stop.
    pub targets: Vec<&'a ScannedProcess>,
    /// The topmost of them, which is what the user is told about.
    pub roots: Vec<ReportedProcess<'a>>,
    /// The topmost processes of the task that go on running.
    pub kept: Vec<KeptProcess<'a>>,
    pub kept_identities: HashSet<ProcessIdentity>,
    pub kept_outside_identities: HashSet<ProcessIdentity>,
}

/// Takes `prefix` off the front, whatever its case.
fn strip_prefix_without_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// A folder in one form: forward slashes, no `\\?\` or `\\.\` prefix, no slash at the end.
#[must_use]
pub fn normalize_directory(directory: &str, case_insensitive: bool) -> String {
    let mut normalized = directory.replace('\\', "/");
    for prefix in ["//?/UNC/", "//./UNC/"] {
        if let Some(rest) = strip_prefix_without_case(&normalized, prefix) {
            normalized = format!("//{rest}");
            break;
        }
    }
    let rest = normalized
        .strip_prefix("//?/")
        .or_else(|| normalized.strip_prefix("//./"))
        .unwrap_or(&normalized)
        .trim_end_matches('/');
    if case_insensitive {
        rest.to_lowercase()
    } else {
        rest.to_owned()
    }
}

/// `C:`, which is a whole drive once its slash is off.
pub(super) fn is_drive_root(normalized: &str) -> bool {
    matches!(normalized.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// Whether `directory` is `root` or under it. Nothing is inside a whole drive.
#[must_use]
pub fn is_inside_directory(directory: &str, root: &str, case_insensitive: bool) -> bool {
    let root = normalize_directory(root, case_insensitive);
    if root.is_empty() || is_drive_root(&root) {
        return false;
    }
    let directory = normalize_directory(directory, case_insensitive);
    directory
        .strip_prefix(&root)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

fn is_inside_any(directory: Option<&str>, roots: &[String], case_insensitive: bool) -> bool {
    directory
        .filter(|directory| !directory.is_empty())
        .is_some_and(|directory| {
            roots
                .iter()
                .any(|root| is_inside_directory(directory, root, case_insensitive))
        })
}

/// Windows never updates a parent's pid, and hands the pid on. A real child was made after its parent.
fn is_real_child(parent: &ScannedProcess, child: &ScannedProcess) -> bool {
    match (parent.started_at_ms, child.started_at_ms) {
        (Some(parent), Some(child)) => child >= parent,
        _ => true,
    }
}

fn has_identity(scanned: &ScannedProcess) -> bool {
    !scanned.start_key.is_empty()
}

pub(super) type ByPid<'a> = HashMap<u32, &'a ScannedProcess>;

/// Who started whom.
struct Children<'a>(HashMap<u32, Vec<&'a ScannedProcess>>);

impl<'a> Children<'a> {
    fn of(processes: &'a [ScannedProcess]) -> Self {
        let mut children: HashMap<u32, Vec<&'a ScannedProcess>> = HashMap::new();
        for scanned in processes {
            children
                .entry(scanned.parent_pid)
                .or_default()
                .push(scanned);
        }
        Self(children)
    }

    fn under(&self, pid: u32) -> impl Iterator<Item = &'a ScannedProcess> + '_ {
        self.0.get(&pid).into_iter().flatten().copied()
    }

    /// The children that say something about their parent's use.
    fn telling(&self, parent: &ScannedProcess) -> Vec<&'a ScannedProcess> {
        self.under(parent.pid)
            .filter(|child| {
                child.pid != parent.pid
                    && is_real_child(parent, child)
                    && child.role != Some(ProcessRole::ConsoleHost)
            })
            .collect()
    }

    /// `root` and everything under it, without entering a process in `blocked` or one `admits` refuses.
    fn subtree(
        &self,
        root: &ScannedProcess,
        blocked: &HashSet<u32>,
        admits: impl Fn(&ScannedProcess) -> bool,
    ) -> IndexSet<u32> {
        let mut reached = IndexSet::new();
        let mut queue = VecDeque::from([root]);
        while let Some(parent) = queue.pop_front() {
            if !reached.insert(parent.pid) {
                continue;
            }
            for child in self.under(parent.pid) {
                if !reached.contains(&child.pid)
                    && !blocked.contains(&child.pid)
                    && is_real_child(parent, child)
                    && admits(child)
                {
                    queue.push_back(child);
                }
            }
        }
        reached
    }

    /// `root` and everything under it, but for `blocked`.
    fn whole_subtree(&self, root: &ScannedProcess, blocked: &HashSet<u32>) -> IndexSet<u32> {
        self.subtree(root, blocked, |_| true)
    }
}

pub(super) fn index_by_pid(processes: &[ScannedProcess]) -> ByPid<'_> {
    processes
        .iter()
        .map(|scanned| (scanned.pid, scanned))
        .collect()
}

fn ancestors_of<'a>(scanned: &'a ScannedProcess, by_pid: &ByPid<'a>) -> Vec<&'a ScannedProcess> {
    let mut ancestors = Vec::new();
    let mut cursor = scanned;
    while ancestors.len() < MAX_TREE_DEPTH {
        let Some(&parent) = by_pid.get(&cursor.parent_pid) else {
            break;
        };
        if parent.pid == cursor.pid || !is_real_child(parent, cursor) {
            break;
        }
        ancestors.push(parent);
        cursor = parent;
    }
    ancestors
}

/// `root` and everything under it that can be stopped by identity, but for `blocked`.
#[must_use]
pub fn subtree_of<'a>(
    root: &ScannedProcess,
    processes: &'a [ScannedProcess],
    blocked: &HashSet<u32>,
) -> Vec<&'a ScannedProcess> {
    let pids = Children::of(processes).subtree(root, blocked, has_identity);
    processes
        .iter()
        .filter(|scanned| pids.contains(&scanned.pid) && scanned.pid > LOWEST_KILLABLE_PID)
        .collect()
}

/// Kangentic's own processes and every live terminal, each with everything under it.
#[must_use]
pub fn safety_protected_pids(table: ProcessTable<'_>) -> HashSet<u32> {
    protected_pids_of(table, false)
}

/// The same, and every visible app and tmux server with everything under it.
#[must_use]
pub fn protected_pids(table: ProcessTable<'_>) -> HashSet<u32> {
    protected_pids_of(table, true)
}

fn protected_pids_of(table: ProcessTable<'_>, include_roles: bool) -> HashSet<u32> {
    let by_pid = index_by_pid(table.processes);
    let children = Children::of(table.processes);
    let own_pids = || std::iter::once(table.main_pid).chain(table.live_root_pids.iter().copied());
    let mut protected: HashSet<u32> = own_pids().collect();
    let mut cursor = by_pid.get(&table.main_pid).copied();
    for _ in 0..MAX_TREE_DEPTH {
        let Some(current) = cursor else { break };
        let Some(&parent) = by_pid.get(&current.parent_pid) else {
            break;
        };
        if parent.pid == current.pid
            || protected.contains(&parent.pid)
            || !is_real_child(parent, current)
        {
            break;
        }
        protected.insert(parent.pid);
        cursor = Some(parent);
    }
    let by_role = table.processes.iter().filter(|scanned| {
        include_roles
            && matches!(
                scanned.role,
                Some(ProcessRole::VisibleApp | ProcessRole::Multiplexer)
            )
    });
    let nothing = HashSet::new();
    for root in own_pids()
        .filter_map(|pid| by_pid.get(&pid).copied())
        .chain(by_role)
    {
        protected.extend(children.whole_subtree(root, &nothing));
    }
    protected
}

/// The process under a root that shows the root is in use, and what it shows.
struct ShareEvidence<'a> {
    process: &'a ScannedProcess,
    reason: KeptReason,
}

/// Why a process may be the task's, and where such a process works.
#[derive(Clone, Copy)]
struct RootScope<'a> {
    directories: &'a [String],
    /// The tag it carries, or `None` for a process macOS hides the tag of.
    tag: Option<&'a str>,
    owner: &'a str,
}

/// One look at the processes, with what the rules need to know about it.
struct Look<'a> {
    input: ReapPlanInput<'a>,
    children: Children<'a>,
    by_pid: ByPid<'a>,
    protected: HashSet<u32>,
}

impl<'a> Look<'a> {
    fn new(input: ReapPlanInput<'a>) -> Self {
        Self {
            input,
            children: Children::of(input.table.processes),
            by_pid: index_by_pid(input.table.processes),
            protected: protected_pids(input.table),
        }
    }

    fn is_inside(&self, directory: Option<&str>, roots: &[String]) -> bool {
        is_inside_any(directory, roots, self.input.case_insensitive_paths)
    }

    fn is_reaped(&self, tag: &str) -> bool {
        self.input.tasks.contains_key(tag)
    }

    /// Whether a process is one of the finished tasks' own.
    fn root_scope(&self, scanned: &'a ScannedProcess) -> Option<RootScope<'a>> {
        let directory = scanned.working_directory.as_deref();
        if let Some(tag) = scanned.tag.as_deref() {
            let task = self.input.tasks.get(tag)?;
            return self
                .is_inside(directory, &task.directories)
                .then_some(RootScope {
                    directories: &task.directories,
                    tag: Some(tag),
                    owner: tag,
                });
        }
        if !scanned.environment_withheld || scanned.parent_pid != LAUNCHD_PID {
            return None;
        }
        self.input.tasks.iter().find_map(|(task_id, task)| {
            let worktree = task
                .worktree_path
                .as_ref()
                .filter(|path| !path.is_empty())?;
            let directories = std::slice::from_ref(worktree);
            self.is_inside(directory, directories).then_some(RootScope {
                directories,
                tag: None,
                owner: task_id,
            })
        })
    }

    /// Something under `root` that shows other work uses it, or `None`.
    fn share_evidence(
        &self,
        root: &'a ScannedProcess,
        scope: RootScope<'a>,
    ) -> Option<ShareEvidence<'a>> {
        let shared = |process| {
            Some(ShareEvidence {
                process,
                reason: KeptReason::Shared,
            })
        };
        let mut visited = HashSet::from([root.pid]);
        let mut queue = VecDeque::from([root]);
        let mut own_outside = None;
        while let Some(parent) = queue.pop_front() {
            for child in self.children.under(parent.pid) {
                if visited.contains(&child.pid) || !is_real_child(parent, child) {
                    continue;
                }
                visited.insert(child.pid);
                if self.protected.contains(&child.pid) {
                    continue;
                }
                queue.push_back(child);
                let directory = child.working_directory.as_deref();
                if child.role == Some(ProcessRole::ConsoleHost)
                    || directory.is_none_or(str::is_empty)
                {
                    continue;
                }
                let environment_known =
                    !child.environment_unreadable && !child.environment_withheld;
                let has_own_tag = scope.tag.is_some_and(|tag| child.has_tag(tag));
                if !self.is_inside(directory, scope.directories) {
                    if !environment_known || !has_own_tag {
                        return shared(child);
                    }
                    own_outside.get_or_insert(child);
                    continue;
                }
                if !environment_known {
                    continue;
                }
                let is_other_work = match scope.tag {
                    Some(_) => !has_own_tag,
                    None => child.tag.as_deref().is_some_and(|tag| !self.is_reaped(tag)),
                };
                if is_other_work {
                    return shared(child);
                }
            }
        }
        own_outside.map(|process| ShareEvidence {
            process,
            reason: KeptReason::Outside,
        })
    }

    /// The live terminals' processes, and the rest of Kangentic's own.
    fn other_work(&self) -> OtherWork<'_, 'a> {
        let nothing = HashSet::new();
        let mut live_sessions = HashSet::new();
        for pid in self.input.table.live_root_pids {
            if let Some(root) = self.by_pid.get(pid) {
                live_sessions.extend(self.children.whole_subtree(root, &nothing));
            }
        }
        let kangentic = self
            .by_pid
            .get(&self.input.table.main_pid)
            .map(|main| self.children.whole_subtree(main, &live_sessions))
            .unwrap_or_default();
        OtherWork {
            look: self,
            live_sessions,
            kangentic,
        }
    }
}

/// Tells other Kangentic work from the finished tasks' own processes.
struct OtherWork<'look, 'a> {
    look: &'look Look<'a>,
    live_sessions: HashSet<u32>,
    kangentic: IndexSet<u32>,
}

impl OtherWork<'_, '_> {
    /// A process of a live terminal, or one with the tag of a task that is not finishing.
    fn includes(&self, scanned: &ScannedProcess) -> bool {
        self.live_sessions.contains(&scanned.pid)
            || (!self.kangentic.contains(&scanned.pid)
                && scanned
                    .tag
                    .as_deref()
                    .is_some_and(|tag| !self.look.is_reaped(tag)))
    }
}

/// The processes to read connections of, before the plan.
#[derive(Debug, Clone, Default)]
pub struct ConnectionQuery<'a> {
    pub listeners: Vec<&'a ScannedProcess>,
    pub clients: Vec<&'a ScannedProcess>,
}

/// Whose connections can change the plan: from other work, to what the tasks left.
#[must_use]
pub fn connection_query_of(input: ReapPlanInput<'_>) -> ConnectionQuery<'_> {
    if input.tasks.is_empty() {
        return ConnectionQuery::default();
    }
    let look = Look::new(input);
    let processes = input.table.processes;
    let mut listener_pids = HashSet::new();
    for scanned in processes {
        if look.protected.contains(&scanned.pid) || listener_pids.contains(&scanned.pid) {
            continue;
        }
        let has_reaped_tag = scanned
            .tag
            .as_deref()
            .is_some_and(|tag| look.is_reaped(tag));
        if has_reaped_tag
            || look
                .root_scope(scanned)
                .is_some_and(|scope| scope.tag.is_none())
        {
            listener_pids.extend(look.children.whole_subtree(scanned, &look.protected));
        }
    }
    if listener_pids.is_empty() {
        return ConnectionQuery::default();
    }
    let other_work = look.other_work();
    let is_listener = |scanned: &&ScannedProcess| listener_pids.contains(&scanned.pid);
    ConnectionQuery {
        listeners: processes.iter().filter(is_listener).collect(),
        clients: processes
            .iter()
            .filter(|scanned| is_listener(scanned) || other_work.includes(scanned))
            .collect(),
    }
}

/// A tree kept only because a process of the task itself works outside the task's folders.
struct OutsideTree {
    /// Its place in [`Planning::kept_roots`], or `None` when an earlier look kept it.
    entry: Option<usize>,
    pids: IndexSet<u32>,
}

/// The plan while it is made.
struct Planning<'look, 'a> {
    look: &'look Look<'a>,
    roots: Vec<(&'a ScannedProcess, RootScope<'a>)>,
    kept_roots: Vec<KeptProcess<'a>>,
    task_of_root: HashMap<u32, &'a str>,
    /// Kept, whatever else holds.
    spared: IndexSet<u32>,
    outside_trees: Vec<OutsideTree>,
    /// Of `spared`, what is no client of a listener.
    outside_only: IndexSet<u32>,
    targets: IndexSet<u32>,
    /// Kept because every process under it is.
    kept_ancestors: IndexSet<u32>,
}

impl<'look, 'a> Planning<'look, 'a> {
    fn new(look: &'look Look<'a>) -> Self {
        Self {
            look,
            roots: Vec::new(),
            kept_roots: Vec::new(),
            task_of_root: HashMap::new(),
            spared: IndexSet::new(),
            outside_trees: Vec::new(),
            outside_only: IndexSet::new(),
            targets: IndexSet::new(),
            kept_ancestors: IndexSet::new(),
        }
    }

    fn processes(&self) -> &'a [ScannedProcess] {
        self.look.input.table.processes
    }

    fn spare_what_an_earlier_look_kept(&mut self) {
        let Some(earlier) = self.look.input.earlier else {
            return;
        };
        for scanned in self.processes() {
            let identity = scanned.identity();
            if self.look.protected.contains(&scanned.pid) || !earlier.kept.contains(&identity) {
                continue;
            }
            let pids = self
                .look
                .children
                .whole_subtree(scanned, &self.look.protected);
            self.spared.extend(&pids);
            if earlier.kept_outside.contains(&identity) {
                self.outside_trees.push(OutsideTree { entry: None, pids });
            }
        }
    }

    /// Finds the tasks' own processes, and spares each that other work uses.
    fn find_roots(&mut self) {
        let look = self.look;
        let kept_earlier = self.spared.clone();
        let mut spared_as_shared = IndexSet::new();
        for scanned in self.processes() {
            if look.protected.contains(&scanned.pid) || kept_earlier.contains(&scanned.pid) {
                continue;
            }
            let Some(scope) = look.root_scope(scanned) else {
                continue;
            };
            self.task_of_root.insert(scanned.pid, scope.owner);
            let Some(evidence) = look.share_evidence(scanned, scope) else {
                self.roots.push((scanned, scope));
                continue;
            };
            let pids = look.children.whole_subtree(scanned, &look.protected);
            self.spared.extend(&pids);
            let entry = self.kept_roots.len();
            self.kept_roots.push(KeptProcess {
                process: scanned,
                task_id: scope.owner,
                reason: evidence.reason,
                because: KeptBecause {
                    basis: KeptBasis::Descendant,
                    evidence_pid: Some(evidence.process.pid),
                },
            });
            if evidence.reason == KeptReason::Shared {
                spared_as_shared.extend(pids);
            } else {
                self.outside_trees.push(OutsideTree {
                    entry: Some(entry),
                    pids,
                });
            }
        }
        let outside = self.outside_trees.iter().flat_map(|tree| &tree.pids);
        self.outside_only = outside
            .filter(|pid| !spared_as_shared.contains(*pid))
            .copied()
            .collect();
    }

    fn collect_targets(&mut self) {
        let look = self.look;
        let blocked: HashSet<u32> = look.protected.iter().chain(&self.spared).copied().collect();
        let mut collected = HashSet::new();
        for &(scanned, scope) in &self.roots {
            if self.spared.contains(&scanned.pid) {
                continue;
            }
            collected.extend(look.children.subtree(scanned, &blocked, |child| {
                let is_the_tasks = match scope.tag {
                    Some(tag) => {
                        child.has_tag(tag)
                            || child.environment_unreadable
                            || child.environment_withheld
                    }
                    None => child.tag.as_deref().is_none_or(|tag| look.is_reaped(tag)),
                };
                has_identity(child)
                    && look.is_inside(child.working_directory.as_deref(), scope.directories)
                    && is_the_tasks
            }));
        }
        self.targets = self
            .processes()
            .iter()
            .map(|scanned| scanned.pid)
            .filter(|pid| {
                collected.contains(pid) && !blocked.contains(pid) && *pid > LOWEST_KILLABLE_PID
            })
            .collect();
    }

    /// Spares each listener that other work is connected to, with everything under it, until nothing changes.
    fn spare_what_other_work_is_connected_to(&mut self, connections: &LocalConnectionRead) {
        if connections.pairs.is_empty() {
            return;
        }
        let look = self.look;
        let other_work = look.other_work();
        let mut changed = true;
        while changed {
            changed = false;
            for connection in &connections.pairs {
                let is_outside_only = self.outside_only.contains(&connection.listener_pid);
                if !is_outside_only && !self.targets.contains(&connection.listener_pid) {
                    continue;
                }
                let Some(&listener) = look.by_pid.get(&connection.listener_pid) else {
                    continue;
                };
                let Some(&client) = look.by_pid.get(&connection.client_pid) else {
                    continue;
                };
                let is_evidence = other_work.includes(client)
                    || (self.spared.contains(&client.pid)
                        && !self.outside_only.contains(&client.pid));
                if !is_evidence {
                    continue;
                }
                changed = true;
                let because = KeptBecause {
                    basis: KeptBasis::Connection,
                    evidence_pid: Some(client.pid),
                };
                if is_outside_only {
                    self.share_outside_trees_with(listener.pid, because);
                    continue;
                }
                for pid in look.children.whole_subtree(listener, &look.protected) {
                    self.spared.insert(pid);
                    self.targets.shift_remove(&pid);
                }
                if let Some(task_id) = self.owning_task(listener) {
                    self.kept_roots.push(KeptProcess {
                        process: listener,
                        task_id,
                        reason: KeptReason::Shared,
                        because,
                    });
                }
            }
        }
    }

    fn share_outside_trees_with(&mut self, listener_pid: u32, because: KeptBecause) {
        for tree in &self.outside_trees {
            if !tree.pids.contains(&listener_pid) {
                continue;
            }
            for pid in &tree.pids {
                self.outside_only.shift_remove(pid);
            }
            if let Some(kept) = tree.entry.and_then(|entry| self.kept_roots.get_mut(entry)) {
                kept.reason = KeptReason::Shared;
                kept.because = because;
            }
        }
    }

    /// Keeps a process whose every child is kept, unless it listens itself or was asked to stop already.
    fn keep_parents_of_what_is_kept(&mut self, connections: &LocalConnectionRead) {
        let look = self.look;
        let signalled = look.input.earlier.map(|earlier| &earlier.signalled);
        let mut grew = true;
        while grew {
            grew = false;
            for pid in self.targets.clone() {
                let Some(&target) = look.by_pid.get(&pid) else {
                    continue;
                };
                if connections.listening_pids.contains(&pid)
                    || signalled.is_some_and(|signalled| signalled.contains(&target.identity()))
                {
                    continue;
                }
                let children = look.children.telling(target);
                let is_kept = |child: &&ScannedProcess| {
                    look.protected.contains(&child.pid)
                        || self.spared.contains(&child.pid)
                        || self.kept_ancestors.contains(&child.pid)
                };
                if !children.is_empty() && children.iter().all(is_kept) {
                    self.kept_ancestors.insert(pid);
                    self.targets.shift_remove(&pid);
                    grew = true;
                }
            }
        }
    }

    fn owning_task(&self, scanned: &'a ScannedProcess) -> Option<&'a str> {
        std::iter::once(scanned)
            .chain(ancestors_of(scanned, &self.look.by_pid))
            .find_map(|candidate| self.task_of_root.get(&candidate.pid).copied())
    }

    fn reported_roots(&self) -> Vec<ReportedProcess<'a>> {
        let mut reported = HashSet::new();
        let mut roots = Vec::new();
        for &(scanned, scope) in &self.roots {
            if !self.targets.contains(&scanned.pid) || reported.contains(&scanned.pid) {
                continue;
            }
            let parent = self.look.by_pid.get(&scanned.parent_pid);
            if parent.is_some_and(|parent| {
                self.targets.contains(&parent.pid) && is_real_child(parent, scanned)
            }) {
                continue;
            }
            reported.insert(scanned.pid);
            roots.push(ReportedProcess {
                process: scanned,
                task_id: scope.owner,
            });
        }
        roots
    }

    /// Every process of the tasks that goes on running, by pid.
    fn kept_by_pid(&self) -> IndexMap<u32, KeptProcess<'a>> {
        let look = self.look;
        let safety = safety_protected_pids(look.input.table);
        let mut kept = IndexMap::new();
        for scanned in self.processes() {
            if safety.contains(&scanned.pid) || self.targets.contains(&scanned.pid) {
                continue;
            }
            let reason = match scanned.role {
                Some(ProcessRole::VisibleApp) => KeptReason::Window,
                Some(ProcessRole::Multiplexer) => KeptReason::Multiplexer,
                _ => continue,
            };
            let Some(task_id) = scanned.tag.as_deref() else {
                continue;
            };
            let Some(task) = look.input.tasks.get(task_id) else {
                continue;
            };
            if look.is_inside(scanned.working_directory.as_deref(), &task.directories) {
                let because = KeptBecause {
                    basis: KeptBasis::Role,
                    evidence_pid: None,
                };
                kept.insert(
                    scanned.pid,
                    KeptProcess {
                        process: scanned,
                        task_id,
                        reason,
                        because,
                    },
                );
            }
        }
        for root in &self.kept_roots {
            if !safety.contains(&root.process.pid) {
                kept.entry(root.process.pid).or_insert(*root);
            }
        }
        for &pid in &self.kept_ancestors {
            let Some(&process) = look.by_pid.get(&pid) else {
                continue;
            };
            let Some(task_id) = self.owning_task(process) else {
                continue;
            };
            if !safety.contains(&pid) {
                let reason = self
                    .reason_of(process, &kept, 0)
                    .unwrap_or(KeptReason::Shared);
                let because = KeptBecause {
                    basis: KeptBasis::Children,
                    evidence_pid: None,
                };
                kept.insert(
                    pid,
                    KeptProcess {
                        process,
                        task_id,
                        reason,
                        because,
                    },
                );
            }
        }
        kept
    }

    /// Why a process is kept, looking through the ones kept only for what is under them.
    fn reason_of(
        &self,
        scanned: &ScannedProcess,
        kept: &IndexMap<u32, KeptProcess<'a>>,
        depth: usize,
    ) -> Option<KeptReason> {
        if let Some(entry) = kept.get(&scanned.pid) {
            return Some(entry.reason);
        }
        if self.look.protected.contains(&scanned.pid) {
            match scanned.role {
                Some(ProcessRole::VisibleApp) => return Some(KeptReason::Window),
                Some(ProcessRole::Multiplexer) => return Some(KeptReason::Multiplexer),
                _ => {}
            }
        }
        if self.spared.contains(&scanned.pid) {
            return Some(if self.outside_only.contains(&scanned.pid) {
                KeptReason::Outside
            } else {
                KeptReason::Shared
            });
        }
        if !self.kept_ancestors.contains(&scanned.pid) || depth >= MAX_TREE_DEPTH {
            return None;
        }
        let reasons: Vec<KeptReason> = self
            .look
            .children
            .telling(scanned)
            .into_iter()
            .filter_map(|child| self.reason_of(child, kept, depth + 1))
            .collect();
        KeptReason::ALL
            .iter()
            .copied()
            .find(|reason| reasons.contains(reason))
    }

    fn identities<'pids>(
        &self,
        pids: impl Iterator<Item = &'pids u32>,
    ) -> HashSet<ProcessIdentity> {
        pids.filter_map(|pid| Some(self.look.by_pid.get(pid)?.identity()))
            .collect()
    }

    fn finish(self) -> ReapPlan<'a> {
        let kept_by_pid = self.kept_by_pid();
        let is_topmost = |entry: &&KeptProcess<'a>| {
            !ancestors_of(entry.process, &self.look.by_pid)
                .iter()
                .any(|ancestor| kept_by_pid.contains_key(&ancestor.pid))
        };
        ReapPlan {
            targets: self
                .processes()
                .iter()
                .filter(|scanned| self.targets.contains(&scanned.pid))
                .collect(),
            roots: self.reported_roots(),
            kept: kept_by_pid.values().filter(is_topmost).copied().collect(),
            kept_identities: self.identities(self.spared.iter().chain(&self.kept_ancestors)),
            kept_outside_identities: self.identities(self.outside_only.iter()),
        }
    }
}

/// What to stop, what to tell the user of, and what to keep for the next look.
#[must_use]
pub fn plan_reap(input: ReapPlanInput<'_>) -> ReapPlan<'_> {
    if input.tasks.is_empty() {
        return ReapPlan::default();
    }
    let look = Look::new(input);
    let mut planning = Planning::new(&look);
    planning.spare_what_an_earlier_look_kept();
    planning.find_roots();
    planning.collect_targets();
    if let Some(connections) = input.connections {
        planning.spare_what_other_work_is_connected_to(connections);
        planning.keep_parents_of_what_is_kept(connections);
    }
    planning.finish()
}
