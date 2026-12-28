//! `spare-worktree.ts`: one worktree per project that is made before a task needs it, with the Post-Worktree
//! Script already run.
//!
//! A task takes one with a script where it is and never moves it: pnpm links packages with absolute targets, so a
//! moved one has every link dangling.
//!
//! 0.74.0 makes one only for a project with a Post-Worktree Script. Here every project that uses worktrees has
//! one, which saves the checkout. Without a script it moves to the folder that the task's own worktree would have,
//! unless a git hook installed packages in it.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_agent_common::files::EntryKind;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_diagnostics::project_log::carry_project_log;
use kangentic_git_core::base_branch::WorktreeBaseResolution;
use kangentic_git_core::error::Cause;
use kangentic_git_core::fetch_throttle::FetchIfStaleOutcome;
use kangentic_git_core::task_worktree_folder::worktrees_root_for;
use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::Value;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::disk::{DiskError, WorktreeDisk};
use crate::error::{WorktreeError, throw_if_aborted};
use crate::git_queue::GitLockOptions;
use crate::worktree_creation_registry::{CreationHold, path_key};
use crate::worktree_manager::{
    CreationOptions, WorktreeCreateResult, WorktreeManager, WorktreeSetup, auto_branch_name,
    revisions_of_start,
};
use crate::worktree_removal::{
    WorktreeRemovalCaller, WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use crate::worktrees::{Worktrees, blocking, lock, random_hex};

/// `NO_SAVING_RATIO`: a spare whose second run of the script takes this share of the first saved nothing.
pub const NO_SAVING_RATIO: f64 = 0.5;

const SPARE_FOLDER_PREFIX: &str = "spare_";
const NO_SAVING_VERDICT_FILE: &str = "no-saving.json";
const MOVE_ASIDE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// `SpareInputs`: what a spare is made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpareInputs {
    /// The project's base.
    pub base_branch: String,
    /// `git.initScript`. Empty for a project without one.
    pub init_script: String,
    /// `git.linkNodeModules`
    pub link_node_modules: bool,
    /// `git.copyFiles`
    pub copy_files: Vec<String>,
    /// `git.linkFolders`
    pub link_folders: Vec<String>,
}

impl SpareInputs {
    fn setup(&self) -> WorktreeSetup {
        WorktreeSetup {
            copy_files: self.copy_files.clone(),
            link_node_modules: Some(self.link_node_modules),
            link_folders: self.link_folders.clone(),
            init_script: Some(self.init_script.clone()),
        }
    }
}

/// `SpareRecord`: says that a spare is ready.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpareRecord {
    /// What it was made from.
    #[serde(flatten)]
    pub inputs: SpareInputs,
    /// Its folder.
    pub folder: String,
    /// When.
    pub built_at: String,
    /// How long its script ran, in milliseconds. `None` without a script.
    pub install_ms: Option<f64>,
}

/// `NoSavingVerdict`: a spare saves nothing for this script.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoSavingVerdict {
    /// The script.
    pub init_script: String,
    /// How long it ran in the spare.
    pub build_install_ms: f64,
    /// How long it ran again for the task.
    pub catch_up_ms: f64,
    /// When this was found.
    pub decided_at: String,
}

/// `ReferencedFolders`: every worktree folder a task names, read when it is called. It may block.
pub type ReferencedFolders = Arc<dyn Fn() -> Result<HashSet<String>, Cause> + Send + Sync>;

/// `SpareProjectHooks`: what the pool asks a project, each time anew. Both may block.
pub trait SpareProjectHooks: Send + Sync {
    /// What a spare is made from now, or `None` when the project has none.
    ///
    /// # Errors
    /// When the settings cannot be read.
    fn inputs(&self) -> Result<Option<SpareInputs>, Cause>;

    /// See [`ReferencedFolders`].
    ///
    /// # Errors
    /// When the tasks cannot be read.
    fn referenced_folders(&self) -> Result<HashSet<String>, Cause>;
}

/// `isSpareWorktreeFolder(folderName)`: whether only a spare worktree has such a name.
#[must_use]
pub fn is_spare_worktree_folder(folder_name: &str) -> bool {
    folder_name
        .strip_prefix(SPARE_FOLDER_PREFIX)
        .is_some_and(|random| {
            random.len() == 8
                && random
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// `spareInputsMatch(record, inputs)`: whether a spare made from the one is what the other makes.
#[must_use]
pub fn spare_inputs_match(record: &SpareInputs, inputs: &SpareInputs) -> bool {
    record == inputs
}

/// `firstLineOf(error)`
#[must_use]
pub fn first_line_of(error: &dyn Error) -> String {
    let message = error.to_string();
    js::trim(message.split('\n').next().unwrap_or_default()).to_owned()
}

/// A list that has only text in it.
fn texts_of(value: Option<&Value>) -> Option<Vec<String>> {
    let texts = value?.as_array()?.iter();
    texts
        .map(|entry| entry.as_str().map(str::to_owned))
        .collect()
}

fn text_of(record: &Value, key: &str) -> Option<String> {
    record.get(key)?.as_str().map(str::to_owned)
}

fn spare_record_from(record: &Value, folder: &str) -> Option<SpareRecord> {
    if record.get("folder")?.as_str() != Some(folder) {
        return None;
    }
    Some(SpareRecord {
        inputs: SpareInputs {
            base_branch: text_of(record, "baseBranch")?,
            init_script: text_of(record, "initScript")?,
            link_node_modules: record.get("linkNodeModules")?.as_bool()?,
            copy_files: texts_of(record.get("copyFiles"))?,
            // One from before the setting was made without linked folders.
            link_folders: match record.get("linkFolders") {
                None => Vec::new(),
                folders => texts_of(folders)?,
            },
        },
        folder: folder.to_owned(),
        built_at: text_of(record, "builtAt")?,
        install_ms: record.get("installMs").and_then(Value::as_f64),
    })
}

fn verdict_from(verdict: &Value) -> Option<NoSavingVerdict> {
    Some(NoSavingVerdict {
        init_script: text_of(verdict, "initScript")?,
        build_install_ms: verdict.get("buildInstallMs")?.as_f64()?,
        catch_up_ms: verdict.get("catchUpMs")?.as_f64()?,
        decided_at: text_of(verdict, "decidedAt")?,
    })
}

/// `fs.promises.rm(path, { force: true })`, for a file.
fn remove_file_if_there(disk: &dyn WorktreeDisk, path: &str) -> Result<(), DiskError> {
    match disk.unlink_path(path) {
        Err(error) if !error.is("ENOENT") => Err(error),
        _ => Ok(()),
    }
}

impl Worktrees {
    /// `spareRecordsRootFor(projectPath)`
    #[must_use]
    pub fn spare_records_root_for(&self, project_path: &str) -> String {
        self.platform()
            .join(&[project_path, ".kangentic", "spare-worktrees"])
    }

    fn spare_file(&self, project_path: &str, file_name: &str) -> String {
        let root = self.spare_records_root_for(project_path);
        self.platform().join(&[&root, file_name])
    }

    fn spare_record_path(&self, project_path: &str, folder: &str) -> String {
        self.spare_file(project_path, &format!("{folder}.json"))
    }

    fn spare_path(&self, project_path: &str, folder: &str) -> String {
        let root = worktrees_root_for(project_path, self.platform());
        self.platform().join(&[&root, folder])
    }

    fn iso_now(&self) -> String {
        js::to_iso_string(Timestamp::from_millisecond(self.now_ms()).unwrap_or_default())
    }

    async fn read_json(&self, path: String) -> Option<Value> {
        let text = self.on_disk(move |disk| disk.read_utf8(&path)).await.ok()?;
        serde_json::from_str(&text).ok()
    }

    /// `readSpareRecord(projectPath, folder)`: `None` too when it cannot be read.
    pub async fn read_spare_record(&self, project_path: &str, folder: &str) -> Option<SpareRecord> {
        let record = self
            .read_json(self.spare_record_path(project_path, folder))
            .await?;
        spare_record_from(&record, folder)
    }

    /// `readNoSavingVerdict(projectPath)`: `None` too when it cannot be read.
    pub async fn read_no_saving_verdict(&self, project_path: &str) -> Option<NoSavingVerdict> {
        let path = self.spare_file(project_path, NO_SAVING_VERDICT_FILE);
        verdict_from(&self.read_json(path).await?)
    }

    /// `writeJsonAtomically(projectPath, finalPath, value)`: nobody ever reads half of it.
    async fn write_spare_json(
        &self,
        project_path: &str,
        final_path: String,
        value: Result<Value, serde_json::Error>,
    ) -> Result<(), WorktreeError> {
        let text =
            js::stringify_pretty(&value.map_err(|error| WorktreeError::plain(error.to_string()))?);
        let root = self.spare_records_root_for(project_path);
        let temporary_path = format!("{final_path}.{}.tmp", random_hex(6));
        self.on_disk(move |disk| {
            disk.mkdir_all(&root)?;
            disk.write_file(&temporary_path, text.as_bytes())?;
            disk.rename_path(&temporary_path, &final_path)
        })
        .await?;
        Ok(())
    }

    /// `writeSpareRecord(projectPath, record)`
    ///
    /// # Errors
    /// When the disk refuses.
    pub async fn write_spare_record(
        &self,
        project_path: &str,
        record: &SpareRecord,
    ) -> Result<(), WorktreeError> {
        let path = self.spare_record_path(project_path, &record.folder);
        self.write_spare_json(project_path, path, serde_json::to_value(record))
            .await
    }

    async fn delete_spare_record(&self, project_path: &str, folder: &str) -> Result<(), DiskError> {
        let path = self.spare_record_path(project_path, folder);
        self.on_disk(move |disk| remove_file_if_there(disk, &path))
            .await
    }

    /// `listSpareFolders(projectPath)`
    async fn list_spare_folders(&self, project_path: &str) -> Vec<String> {
        let root = worktrees_root_for(project_path, self.platform());
        let entries = self.on_disk(move |disk| disk.entries_in(&root)).await;
        // Without that folder there are none.
        let folders = entries.unwrap_or_default().into_iter();
        let mut spares: Vec<String> = folders
            .filter(|(name, kind)| *kind == EntryKind::Directory && is_spare_worktree_folder(name))
            .map(|(name, _)| name)
            .collect();
        // As `readdir` of Node has them there. Windows has an order of its own.
        if !self.platform().is_windows() {
            spares.sort_unstable();
        }
        spares
    }

    async fn new_spare_folder_name(&self, project_path: &str) -> String {
        loop {
            let folder = format!("{SPARE_FOLDER_PREFIX}{}", random_hex(8));
            let is_taken = self.exists(&self.spare_path(project_path, &folder)).await
                || self
                    .exists(&self.spare_record_path(project_path, &folder))
                    .await;
            if !is_taken {
                return folder;
            }
        }
    }
}

/// An observer the claim keeps for as long as it runs.
pub type Observer<Told> = Arc<dyn Fn(&Told) + Send + Sync>;

/// What [`SpareWorktreePool::claim`] gets.
pub struct SpareClaim {
    /// The project.
    pub project_path: String,
    /// The task that takes the spare.
    pub task_id: String,
    /// Its title, which names the branch.
    pub task_title: String,
    /// Where its own worktree would be. The caller keeps others off it.
    pub worktree_path: String,
    /// What the project makes a spare from now.
    pub inputs: SpareInputs,
    /// See [`ReferencedFolders`].
    pub referenced_folders: ReferencedFolders,
    /// Calls it off.
    pub signal: Option<CancellationToken>,
    /// Told what it does now, as [`CreationOptions::on_progress`] is.
    pub on_progress: Option<Observer<str>>,
    /// Told how the fetch of the base went.
    pub on_fetch_outcome: Option<Observer<FetchIfStaleOutcome>>,
}

/// `ClaimedSpare`: a spare that is a task's now.
pub struct ClaimedSpare {
    /// The task's worktree.
    pub result: WorktreeCreateResult,
    /// Keeps others off the folder until the claim is settled. Dropping it lets them on.
    pub hold: CreationHold,
    /// How long the script ran when the spare was made, in milliseconds.
    pub build_install_ms: Option<f64>,
}

struct ReadySpare {
    folder: String,
    path: String,
    record: SpareRecord,
}

/// What came of one spare that a claim looked at.
enum Taken {
    /// It was made from other settings, and is gone.
    Stale,
    /// The task gets a new worktree instead.
    LeftAlone,
    Spare(WorktreeCreateResult),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopReason {
    /// A task's own script is about to run.
    Yield,
    Stop,
}

struct Build {
    signal: CancellationToken,
    stop_reason: Option<StopReason>,
}

impl Build {
    fn stop(&mut self, reason: StopReason) {
        if !self.signal.is_cancelled() {
            self.stop_reason = Some(reason);
            self.signal.cancel();
        }
    }
}

/// `ProjectSpareState`
#[derive(Default)]
struct ProjectSpares {
    /// Somebody asked for a spare since the loop last looked.
    wanted: bool,
    hooks: Option<Arc<dyn SpareProjectHooks>>,
    /// The loop has the other end, and drops it when it ends.
    running: Option<watch::Receiver<()>>,
    /// Ends the loop, also while it waits for a script.
    stop_loop: CancellationToken,
    build: Option<Build>,
}

impl ProjectSpares {
    fn is_running(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.has_changed().is_ok())
    }

    fn stop(&mut self) {
        self.wanted = false;
        self.stop_loop.cancel();
        if let Some(build) = &mut self.build {
            build.stop(StopReason::Stop);
        }
    }
}

type SharedSpares = Arc<Mutex<ProjectSpares>>;

/// `SpareWorktreePool`: the spares of every project. A clone is the same one.
#[derive(Clone)]
pub struct SpareWorktreePool {
    worktrees: Worktrees,
    projects: Arc<Mutex<HashMap<String, SharedSpares>>>,
}

impl SpareWorktreePool {
    /// One for the whole app.
    #[must_use]
    pub fn new(worktrees: Worktrees) -> Self {
        Self {
            worktrees,
            projects: Arc::default(),
        }
    }

    fn key(&self, project_path: &str) -> String {
        path_key(self.worktrees.platform(), project_path)
    }

    fn known(&self, project_path: &str) -> Option<SharedSpares> {
        lock(&self.projects).get(&self.key(project_path)).cloned()
    }

    fn all(&self) -> Vec<SharedSpares> {
        lock(&self.projects).values().cloned().collect()
    }

    fn report(&self, error: &WorktreeError, stage: &'static str) {
        self.worktrees.report(error, stage, ReportLevel::Error);
    }

    /// A discard that failed. One that still waited when its project closed is no failure, because the next
    /// open discards the spare.
    fn report_discard(&self, error: &WorktreeError) {
        if !matches!(error, WorktreeError::QueueCleared(_)) {
            self.report(error, "spare_discard");
        }
    }

    /// `claim(input)`: takes the newest ready spare for a task. `None` when there is none to take, or when that
    /// failed, and then nothing is left half taken.
    ///
    /// # Errors
    /// When it is called off, when the project closed while it waited, or when the tasks cannot be read.
    pub async fn claim(&self, claim: SpareClaim) -> Result<Option<ClaimedSpare>, WorktreeError> {
        let manager = self.worktrees.manager(&claim.project_path).await?;
        let label = format!("claim-spare:{}", js::first_units(&claim.task_id, 8));
        let pool = self.clone();
        let queue = manager.clone();
        queue
            .with_lock(GitLockOptions::labeled(label), move || async move {
                pool.claim_in_queue(&manager, &claim).await
            })
            .await
    }

    async fn claim_in_queue(
        &self,
        manager: &WorktreeManager,
        claim: &SpareClaim,
    ) -> Result<Option<ClaimedSpare>, WorktreeError> {
        let options = CreationOptions {
            on_progress: claim.on_progress.as_deref().map(|told| told as _),
            signal: claim.signal.as_ref(),
            on_fetch_outcome: claim.on_fetch_outcome.as_deref().map(|told| told as _),
            ..CreationOptions::default()
        };
        options.progress("fetching");
        options.throw_if_aborted()?;
        let short_id = js::first_units(&claim.task_id, 8);
        for spare in self
            .ready_spares(&claim.project_path, &claim.referenced_folders)
            .await?
        {
            let Some(hold) = self.worktrees.try_hold_worktree_creation(&spare.path) else {
                continue;
            };
            let mut is_spent = false;
            match self
                .take(manager, claim, &spare, options, &mut is_spent)
                .await
            {
                Ok(Taken::Stale) => {}
                Ok(Taken::LeftAlone) => return Ok(None),
                Ok(Taken::Spare(result)) => {
                    return Ok(Some(ClaimedSpare {
                        result,
                        hold,
                        build_install_ms: spare.record.install_ms,
                    }));
                }
                Err(error) => {
                    if is_spent {
                        self.discard_in_queue(manager, &spare.path, &spare.folder)
                            .await;
                        // It was made by this claim, and may be at an older commit than the task has to start at.
                        let branch_name = auto_branch_name(&claim.task_title, &claim.task_id);
                        manager.remove_branch(&branch_name).await;
                    }
                    drop(hold);
                    if error.is_abort() || options.throw_if_aborted().is_err() {
                        return Err(error);
                    }
                    let (folder, reason) = (&spare.folder, first_line_of(&error));
                    tracing::warn!("[SPARE] task {short_id} could not take {folder}: {reason}");
                    return Ok(None);
                }
            }
        }
        Ok(None)
    }

    /// Puts the task's branch on one spare. `is_spent` says that it can no longer be left as a spare.
    async fn take(
        &self,
        manager: &WorktreeManager,
        claim: &SpareClaim,
        spare: &ReadySpare,
        options: CreationOptions<'_>,
        is_spent: &mut bool,
    ) -> Result<Taken, WorktreeError> {
        let (project_path, folder) = (&claim.project_path, &spare.folder);
        if !spare_inputs_match(&spare.record.inputs, &claim.inputs) {
            tracing::info!(
                "[SPARE] {folder} was built from other settings than the project's now; discarding it"
            );
            self.discard_in_queue(manager, &spare.path, folder).await;
            return Ok(Taken::Stale);
        }
        let branch_name = auto_branch_name(&claim.task_title, &claim.task_id);
        let refs = self.worktrees.git().ref_reader(project_path);
        let everything = revisions_of_start(&claim.inputs.base_branch, &branch_name);
        let (workers_config, ()) = tokio::join!(
            manager.workers_config_at(&spare.path),
            refs.read_ahead(everything)
        );
        // The new worktree goes on with the branch an earlier one left.
        if refs
            .peel(&format!("refs/heads/{branch_name}"))
            .await
            .is_some()
        {
            return Ok(Taken::LeftAlone);
        }
        let resolution = refs
            .resolve_worktree_base(None, &claim.inputs.base_branch, options.signal)
            .await?;
        let WorktreeBaseResolution::Resolved {
            base_branch,
            start_point: verified,
        } = resolution
        else {
            return Ok(Taken::LeftAlone);
        };
        let from_base = CreationOptions {
            verified_start_point: Some(&verified),
            refs: Some(&refs),
            ..options
        };
        let fetching = manager.resolve_creation_start_point(&base_branch, from_base);
        let switch_to = async |start_point: &str| {
            options.progress("creating-worktree");
            self.worktrees
                .delete_spare_record(project_path, folder)
                .await?;
            manager
                .switch_spare_to_new_branch(
                    &spare.path,
                    &branch_name,
                    start_point,
                    &refs,
                    &workers_config,
                )
                .await
        };
        // If the app ends after the record is gone, the next start discards the spare.
        let start_point = match manager.start_point_before_fetch(&base_branch, &refs).await {
            // It goes to the start that is known while origin is asked, and on to another if that brings one.
            Some(known) => {
                *is_spent = true;
                let (switched, start_point) = tokio::join!(switch_to(&known.name), fetching);
                switched?;
                let start_point = match start_point {
                    Ok(start_point) => start_point,
                    Err(called_off) => {
                        *is_spent = !self.give_back(manager, spare, &branch_name).await;
                        return Err(called_off);
                    }
                };
                manager
                    .move_to_start(
                        &spare.path,
                        &branch_name,
                        &known,
                        &start_point,
                        &refs,
                        &workers_config,
                    )
                    .await?;
                start_point
            }
            None => {
                let start_point = fetching.await?;
                *is_spent = true;
                switch_to(&start_point).await?;
                start_point
            }
        };
        let has_script = !claim.inputs.init_script.is_empty();
        let (fork_point_sha, has_packages) = tokio::join!(
            manager.finish_spare(&spare.path, &branch_name, &base_branch),
            async { !has_script && self.has_packages(&spare.path).await }
        );
        let fork_point_sha = fork_point_sha?;
        let short_id = js::first_units(&claim.task_id, 8);
        tracing::info!("[SPARE] task {short_id} took {folder} on {branch_name} at {start_point}");
        let worktree_path = if has_script {
            spare.path.clone()
        } else {
            self.move_to_task(manager, &spare.path, &claim.worktree_path, has_packages)
                .await
        };
        Ok(Taken::Spare(WorktreeCreateResult {
            worktree_folder: self
                .worktrees
                .platform()
                .basename(&worktree_path)
                .to_owned(),
            worktree_path,
            branch_name,
            base_branch: Some(base_branch),
            fork_point_sha,
        }))
    }

    /// Makes the spare one again that the next task can take, as if this claim had not been. The start was called off
    /// before anybody saw the folder. Whether that worked. The record comes last, because it is what makes it a spare.
    async fn give_back(
        &self,
        manager: &WorktreeManager,
        spare: &ReadySpare,
        branch_name: &str,
    ) -> bool {
        let given_back = async {
            manager.undo_new_branch(&spare.path, branch_name).await?;
            self.worktrees
                .write_spare_record(&manager.project_path, &spare.record)
                .await
        };
        let given_back = given_back.await;
        if let Err(error) = &given_back {
            let (folder, reason) = (&spare.folder, first_line_of(error));
            tracing::warn!("[SPARE] {folder} cannot be a spare again: {reason}");
        }
        given_back.is_ok()
    }

    /// Whether a `node_modules` that is no link to the project's is in the spare. Without a script only a hook of git can
    /// have installed one, so the folders below are looked through only when there is a hook.
    async fn has_packages(&self, spare_path: &str) -> bool {
        let platform = self.worktrees.platform();
        if self
            .has_folder_of_packages(vec![spare_path.to_owned()])
            .await
        {
            return true;
        }
        let hook = ["rev-parse", "--git-path", "hooks/post-checkout"];
        let Ok(hook) = self.worktrees.raw(spare_path, &hook).await else {
            return true;
        };
        let hook = platform.resolve(&[spare_path, js::trim(&hook)]);
        if !self.worktrees.exists(&hook).await {
            return false;
        }
        // Git names a folder it does not know as one line, and does not go into it.
        let unknown = ["ls-files", "--others", "--directory", "-z"];
        let Ok(unknown) = self.worktrees.raw(spare_path, &unknown).await else {
            return true;
        };
        let paths = unknown.split('\0').map(|path| path.trim_end_matches('/'));
        let parents = paths.filter_map(|path| path.strip_suffix("/node_modules"));
        let parents = parents.map(|parent| platform.join(&[spare_path, parent]));
        self.has_folder_of_packages(parents.collect()).await
    }

    /// Whether a `node_modules` in one of these folders is a folder itself, and no link.
    async fn has_folder_of_packages(&self, parents: Vec<String>) -> bool {
        let is_in = |entries: Vec<(String, EntryKind)>| {
            entries
                .iter()
                .any(|(name, kind)| name == "node_modules" && *kind == EntryKind::Directory)
        };
        // What cannot be read may have one.
        let look = move |disk: &dyn WorktreeDisk| {
            parents
                .iter()
                .any(|parent| disk.entries_in(parent).map_or(true, is_in))
        };
        self.worktrees.on_disk(look).await
    }

    /// Moves a spare to the folder the task's worktree would have, and answers where it is now. It stays when that
    /// folder is taken, when a git hook installed packages, whose links name the folder, or when git or the system
    /// refuses: git moves no worktree with submodules, and Windows no folder with an open file in it.
    async fn move_to_task(
        &self,
        manager: &WorktreeManager,
        spare_path: &str,
        worktree_path: &str,
        has_packages: bool,
    ) -> String {
        // Git would move it into a folder that is there.
        let refused = if self.worktrees.exists(worktree_path).await {
            "the folder is taken".to_owned()
        } else if has_packages {
            "it has packages of its own".to_owned()
        } else {
            let project_path = &manager.project_path;
            let args = ["worktree", "move", spare_path, worktree_path];
            match self.worktrees.raw(project_path, &args).await {
                Ok(_) => return worktree_path.to_owned(),
                Err(error) => first_line_of(&error),
            }
        };
        tracing::info!("[SPARE] {spare_path} stays where it is: {refused}");
        spare_path.to_owned()
    }

    /// `discard(projectPath, sparePath)`: for a claim that failed after it took the spare. The caller still
    /// holds the path.
    ///
    /// # Errors
    /// When the project's folder is gone. A discard that fails is only reported.
    pub async fn discard(&self, project_path: &str, spare_path: &str) -> Result<(), WorktreeError> {
        let manager = self.worktrees.manager(project_path).await?;
        let folder = self.worktrees.platform().basename(spare_path).to_owned();
        let options = GitLockOptions::labeled(format!("discard-spare:{folder}"));
        if let Err(error) = self
            .queue_discard(&manager, options, spare_path, &folder)
            .await
        {
            self.report_discard(&error);
            tracing::warn!(
                "[SPARE] Could not discard {spare_path}: {}",
                first_line_of(&error)
            );
        }
        Ok(())
    }

    async fn queue_discard(
        &self,
        manager: &WorktreeManager,
        options: GitLockOptions,
        spare_path: &str,
        folder: &str,
    ) -> Result<(), WorktreeError> {
        let (pool, in_queue) = (self.clone(), manager.clone());
        let (spare_path, folder) = (spare_path.to_owned(), folder.to_owned());
        manager
            .with_lock(options, move || async move {
                pool.discard_in_queue(&in_queue, &spare_path, &folder).await;
                Ok(())
            })
            .await
    }

    /// `discardInQueue(manager, projectPath, sparePath)`
    async fn discard_in_queue(&self, manager: &WorktreeManager, spare_path: &str, folder: &str) {
        let project_path = &manager.project_path;
        // A claim may have the task's branch checked out here. If the removal fails, no new worktree could
        // have that branch.
        let git_file = self.worktrees.platform().join(&[spare_path, ".git"]);
        if self.worktrees.exists(&git_file).await
            && let Err(error) = self
                .worktrees
                .raw(spare_path, &["switch", "--detach"])
                .await
        {
            tracing::warn!(
                "[SPARE] Could not detach {folder} before discarding it: {}",
                first_line_of(&error)
            );
        }
        let options = WorktreeRemovalOptions {
            own_creation: true,
            timeout: Some(MOVE_ASIDE_TIMEOUT),
            ..WorktreeRemovalOptions::default()
        };
        let mut removed = match manager.move_worktree_aside(spare_path, &options).await {
            Ok(removed) => removed,
            Err(error) => {
                self.report(&error, "spare_discard");
                tracing::warn!(
                    "[SPARE] Could not move {folder} aside: {}",
                    first_line_of(&error)
                );
                false
            }
        };
        if !removed {
            let options = WorktreeRemovalOptions {
                own_creation: true,
                profile: WorktreeRemovalProfile::Fast,
                caller: Some(WorktreeRemovalCaller::Spare),
                ..WorktreeRemovalOptions::default()
            };
            match manager.remove_worktree(spare_path, &options).await {
                Ok(is_gone) => removed = is_gone,
                Err(error) => {
                    self.report(&error, "spare_discard");
                    tracing::warn!(
                        "[SPARE] Could not remove {folder}: {}",
                        first_line_of(&error)
                    );
                }
            }
        }
        // The next start deletes a record that is left, or discards the spare once more.
        let _ = self
            .worktrees
            .delete_spare_record(project_path, folder)
            .await;
        self.worktrees
            .schedule_removed_worktree_deletion(project_path);
        tracing::info!("[SPARE] discarded {folder} (removed={removed})");
    }

    /// `readySpares(projectPath, referencedFolders)`: the ones nobody has, the newest first.
    async fn ready_spares(
        &self,
        project_path: &str,
        referenced_folders: &ReferencedFolders,
    ) -> Result<Vec<ReadySpare>, WorktreeError> {
        let folders = self.worktrees.list_spare_folders(project_path).await;
        if folders.is_empty() {
            return Ok(Vec::new());
        }
        let referenced = read_folders(referenced_folders).await?;
        let mut ready = Vec::new();
        for folder in folders {
            let path = self.worktrees.spare_path(project_path, &folder);
            if referenced.contains(&folder) || self.worktrees.is_worktree_creation_in_flight(&path)
            {
                continue;
            }
            if let Some(record) = self
                .worktrees
                .read_spare_record(project_path, &folder)
                .await
            {
                ready.push(ReadySpare {
                    folder,
                    path,
                    record,
                });
            }
        }
        // The original compares with `localeCompare`, which orders the times this app writes the same.
        ready.sort_by(|first, second| second.record.built_at.cmp(&first.record.built_at));
        Ok(ready)
    }

    /// `build(projectPath, inputs, signal)`: makes one spare. False when that failed, and then nothing is left
    /// of it.
    ///
    /// # Errors
    /// When it is called off, or the project's folder is gone.
    pub async fn build(
        &self,
        project_path: &str,
        inputs: &SpareInputs,
        signal: &CancellationToken,
    ) -> Result<bool, WorktreeError> {
        let folder = self.worktrees.new_spare_folder_name(project_path).await;
        let spare_path = self.worktrees.spare_path(project_path, &folder);
        let Some(_hold) = self.worktrees.try_hold_worktree_creation(&spare_path) else {
            return Ok(false);
        };
        let manager = self.worktrees.manager(project_path).await?;
        let started_at = self.worktrees.now_ms();
        let elapsed = || self.worktrees.now_ms() - started_at;
        let Err(error) = self
            .build_in(&manager, &folder, &spare_path, inputs, signal)
            .await
        else {
            tracing::info!("[SPARE] {folder} is ready, built in {}ms", elapsed());
            return Ok(true);
        };
        // Before the discard, because a stop during that is no stop of the build.
        let is_aborted = signal.is_cancelled() || error.is_abort();
        // When the app ends, the next start discards the folder, because it has no record.
        if !self.worktrees.is_shutting_down() && self.worktrees.exists(&spare_path).await {
            let options = GitLockOptions::background(format!("discard-spare:{folder}"));
            let discarded = self
                .queue_discard(&manager, options, &spare_path, &folder)
                .await;
            if let Err(error) = discarded {
                self.report_discard(&error);
                tracing::warn!(
                    "[SPARE] Could not discard {folder}: {}",
                    first_line_of(&error)
                );
            }
        }
        if is_aborted {
            tracing::info!("[SPARE] build of {folder} stopped after {}ms", elapsed());
            return Err(error);
        }
        tracing::warn!(
            "[SPARE] build of {folder} failed after {}ms: {}",
            elapsed(),
            first_line_of(&error)
        );
        Ok(false)
    }

    async fn build_in(
        &self,
        manager: &WorktreeManager,
        folder: &str,
        spare_path: &str,
        inputs: &SpareInputs,
        signal: &CancellationToken,
    ) -> Result<(), WorktreeError> {
        let started_at = self.worktrees.now_ms();
        let check_out = {
            let (manager, signal) = (manager.clone(), signal.clone());
            let (folder, default_base) = (folder.to_owned(), inputs.base_branch.clone());
            move || async move { check_out_spare(&manager, &folder, &default_base, &signal).await }
        };
        let options = GitLockOptions::background(format!("build-spare:{folder}"));
        manager.with_lock(options, check_out).await?;
        let now_ms = || self.worktrees.now_ms();
        tracing::info!(
            "[SPARE] build step=git done in {}ms ({folder})",
            now_ms() - started_at
        );
        // A task's script may have started since.
        self.no_script_runs(signal).await?;
        let setup_started_at = now_ms();
        let options = CreationOptions {
            signal: Some(signal),
            ..CreationOptions::default()
        };
        manager
            .prepare_worktree_files(spare_path, &inputs.setup(), Some(signal))
            .await?;
        let script_started_at = now_ms();
        manager
            .run_worktree_init_script(spare_path, Some(&inputs.init_script), options)
            .await?;
        let install_ms = now_ms() - script_started_at;
        tracing::info!(
            "[SPARE] build step=setup done in {}ms ({folder})",
            now_ms() - setup_started_at
        );
        throw_if_aborted(Some(signal))?;
        let record = SpareRecord {
            inputs: inputs.clone(),
            folder: folder.to_owned(),
            built_at: self.worktrees.iso_now(),
            // Two times of nothing would say that a spare saves nothing.
            install_ms: (!inputs.init_script.is_empty()).then(|| milliseconds(install_ms)),
        };
        self.worktrees
            .write_spare_record(&manager.project_path, &record)
            .await
    }

    /// `whenNoInitScriptRunsOrAborted(signal)`
    async fn no_script_runs(&self, signal: &CancellationToken) -> Result<(), WorktreeError> {
        tokio::select! {
            biased;
            () = signal.cancelled() => Ok(throw_if_aborted(Some(signal))?),
            () = self.worktrees.when_no_init_script_runs() => Ok(()),
        }
    }

    /// `request(projectPath, hooks)`: asks for a spare in this project, once no script runs. A build that fails
    /// is tried again only at the next request. Has to be called inside the runtime.
    pub fn request(&self, project_path: &str, hooks: Arc<dyn SpareProjectHooks>) {
        let spares = Arc::clone(
            lock(&self.projects)
                .entry(self.key(project_path))
                .or_default(),
        );
        let (stop, alive) = {
            let mut state = lock(&spares);
            state.hooks = Some(hooks);
            state.wanted = true;
            if state.is_running() {
                return;
            }
            let (alive, running) = watch::channel(());
            state.running = Some(running);
            state.stop_loop = CancellationToken::new();
            (state.stop_loop.clone(), alive)
        };
        let (pool, project_path) = (self.clone(), project_path.to_owned());
        tokio::spawn(carry_project_log(async move {
            pool.run_loops(&project_path, &spares, stop, alive).await;
        }));
    }

    /// `startLoop(projectPath, state)`: again for a request that came after the loop last looked. One that came
    /// after a stop, while the loop still ended, is lost, as in the original.
    async fn run_loops(
        &self,
        project_path: &str,
        spares: &SharedSpares,
        mut stop: CancellationToken,
        alive: watch::Sender<()>,
    ) {
        loop {
            self.run_loop(project_path, spares, &stop).await;
            let mut state = lock(spares);
            let is_done = !state.wanted || state.hooks.is_none() || stop.is_cancelled();
            if is_done || self.worktrees.is_shutting_down() {
                // Before the lock goes, so that a request finds a loop that will look, or none.
                drop(alive);
                return;
            }
            stop = CancellationToken::new();
            state.stop_loop = stop.clone();
        }
    }

    /// `runLoop(projectPath, state, signal)`
    async fn run_loop(&self, project_path: &str, spares: &SharedSpares, stop: &CancellationToken) {
        loop {
            {
                let mut state = lock(spares);
                if !state.wanted || stop.is_cancelled() || self.worktrees.is_shutting_down() {
                    return;
                }
                state.wanted = false;
            }
            if self.no_script_runs(stop).await.is_err() || self.worktrees.is_shutting_down() {
                return;
            }
            let Some(hooks) = lock(spares).hooks.clone() else {
                return;
            };
            let inputs = match self.inputs_to_build(project_path, hooks).await {
                Ok(Some(inputs)) => inputs,
                Ok(None) => return,
                Err(error) => {
                    // Without a spare every new task waits for the whole script, and nothing says so.
                    self.report(&error, "spare_check");
                    tracing::warn!(
                        "[SPARE] Could not check for a spare in {project_path}: {}",
                        first_line_of(&error)
                    );
                    return;
                }
            };
            let signal = CancellationToken::new();
            {
                let mut state = lock(spares);
                if stop.is_cancelled() || self.worktrees.is_shutting_down() || state.hooks.is_none()
                {
                    return;
                }
                state.build = Some(Build {
                    signal: signal.clone(),
                    stop_reason: None,
                });
            }
            let built = self.build(project_path, &inputs, &signal).await;
            let mut state = lock(spares);
            let stop_reason = state.build.take().and_then(|build| build.stop_reason);
            match built {
                Ok(true) => {}
                Ok(false) => return,
                Err(_) if stop_reason == Some(StopReason::Yield) => state.wanted = true,
                Err(error) => {
                    if !error.is_abort() {
                        tracing::warn!(
                            "[SPARE] build loop for {project_path} ended: {}",
                            first_line_of(&error)
                        );
                    }
                    return;
                }
            }
        }
    }

    /// What to make a spare from, when the project should have one and has none.
    async fn inputs_to_build(
        &self,
        project_path: &str,
        hooks: Arc<dyn SpareProjectHooks>,
    ) -> Result<Option<SpareInputs>, WorktreeError> {
        let asked = Arc::clone(&hooks);
        let Some(inputs) = blocking(move || asked.inputs())
            .await
            .map_err(WorktreeError::Outside)?
        else {
            return Ok(None);
        };
        let referenced: ReferencedFolders = Arc::new(move || hooks.referenced_folders());
        let ready = self.ready_spares(project_path, &referenced).await?;
        if ready
            .iter()
            .any(|spare| spare_inputs_match(&spare.record.inputs, &inputs))
        {
            return Ok(None);
        }
        match self.worktrees.read_no_saving_verdict(project_path).await {
            Some(verdict) if verdict.init_script == inputs.init_script => {
                tracing::info!(
                    "[SPARE] not building a spare in {project_path}: the last claim's catch-up took {}ms of the \
                     spare's {}ms install, so a spare saves nothing for this script",
                    verdict.catch_up_ms,
                    verdict.build_install_ms
                );
                Ok(None)
            }
            _ => Ok(Some(inputs)),
        }
    }

    /// `noteCatchUp(projectPath, initScript, catchUpMs, buildInstallMs)`: how long the script ran again for the
    /// task that took a spare. When that is most of an install, no more spares are made for this script.
    pub async fn note_catch_up(
        &self,
        project_path: &str,
        init_script: &str,
        catch_up_ms: f64,
        build_install_ms: Option<f64>,
    ) {
        let Some(build_install_ms) = build_install_ms.filter(|milliseconds| *milliseconds > 0.0)
        else {
            return;
        };
        let path = self
            .worktrees
            .spare_file(project_path, NO_SAVING_VERDICT_FILE);
        let is_saving = catch_up_ms < build_install_ms * NO_SAVING_RATIO;
        let noted = if is_saving {
            let removed = self
                .worktrees
                .on_disk(move |disk| remove_file_if_there(disk, &path));
            removed.await.map_err(WorktreeError::from)
        } else {
            let verdict = serde_json::to_value(NoSavingVerdict {
                init_script: init_script.to_owned(),
                build_install_ms,
                catch_up_ms,
                decided_at: self.worktrees.iso_now(),
            });
            self.worktrees
                .write_spare_json(project_path, path, verdict)
                .await
        };
        match noted {
            // The next claim decides again.
            Err(error) => tracing::warn!(
                "[SPARE] Could not record the claim's catch-up time: {}",
                first_line_of(&error)
            ),
            Ok(()) if is_saving => {}
            Ok(()) => tracing::info!(
                "[SPARE] the catch-up took {catch_up_ms}ms of the spare's {build_install_ms}ms install in \
                 {project_path}; no more spares for this init script"
            ),
        }
    }

    /// `yieldBuilds()`: a task's script is about to run, so every build stops, and starts again once no script
    /// runs.
    pub fn yield_builds(&self) {
        for spares in self.all() {
            if let Some(build) = &mut lock(&spares).build {
                build.stop(StopReason::Yield);
            }
        }
    }

    /// `stop(projectPath)`: for a project that goes or moves. Until its loop has ended and no claim holds a
    /// spare. Not to be called from inside the project's git queue.
    pub async fn stop(&self, project_path: &str) {
        if let Some(spares) = self.known(project_path) {
            {
                let mut state = lock(&spares);
                state.stop();
                state.hooks = None;
            }
            self.idle(project_path).await;
        }
        for folder in self.worktrees.list_spare_folders(project_path).await {
            let path = self.worktrees.spare_path(project_path, &folder);
            self.worktrees.wait_for_worktree_creation(&path).await;
        }
    }

    /// `idle(projectPath)`: until this project's loop has ended.
    pub async fn idle(&self, project_path: &str) {
        let Some(spares) = self.known(project_path) else {
            return;
        };
        loop {
            let running = {
                let state = lock(&spares);
                state.is_running().then(|| state.running.clone()).flatten()
            };
            let Some(mut running) = running else {
                return;
            };
            // It never changes. It ends.
            while running.changed().await.is_ok() {}
        }
    }

    /// `abortAllBuilds()`: for the end of the app. A script that runs is ended by its own task, so the runtime
    /// has to go on until then.
    pub fn abort_all_builds(&self) {
        for spares in self.all() {
            lock(&spares).stop();
        }
    }

    /// `sweep(projectPath, inputs, referencedFolders)`: discards every spare that no task names and that is half
    /// made or made from other settings. Without `inputs`, every spare that no task names.
    ///
    /// # Errors
    /// When the project's folder is gone, or the tasks cannot be read.
    pub async fn sweep(
        &self,
        project_path: &str,
        inputs: Option<&SpareInputs>,
        referenced_folders: &ReferencedFolders,
    ) -> Result<(), WorktreeError> {
        let manager = self.worktrees.manager(project_path).await?;
        let folders = self.worktrees.list_spare_folders(project_path).await;
        let referenced = if folders.is_empty() {
            HashSet::new()
        } else {
            read_folders(referenced_folders).await?
        };
        for folder in folders {
            let path = self.worktrees.spare_path(project_path, &folder);
            if referenced.contains(&folder) || self.worktrees.is_worktree_creation_in_flight(&path)
            {
                continue;
            }
            let record = self
                .worktrees
                .read_spare_record(project_path, &folder)
                .await;
            let reason = match (&record, inputs) {
                (Some(record), Some(inputs)) if spare_inputs_match(&record.inputs, inputs) => {
                    continue;
                }
                (Some(_), _) => "stale settings",
                (None, _) => "no ready record",
            };
            if let Err(error) = self.sweep_spare(&manager, &path, &folder, reason).await {
                self.report_discard(&error);
                tracing::warn!(
                    "[SPARE] startup pass could not discard {folder}: {}",
                    first_line_of(&error)
                );
            }
        }
        self.sweep_records(project_path, referenced_folders).await
    }

    async fn sweep_spare(
        &self,
        manager: &WorktreeManager,
        path: &str,
        folder: &str,
        reason: &'static str,
    ) -> Result<(), WorktreeError> {
        let (pool, in_queue) = (self.clone(), manager.clone());
        let (path, name) = (path.to_owned(), folder.to_owned());
        let options = GitLockOptions::background(format!("sweep-spare:{folder}"));
        manager
            .with_lock(options, move || async move {
                if let Some(_hold) = pool.worktrees.try_hold_worktree_creation(&path) {
                    tracing::info!("[SPARE] startup pass: discarding {name} ({reason})");
                    pool.discard_in_queue(&in_queue, &path, &name).await;
                }
                Ok(())
            })
            .await
    }

    /// Deletes the records whose spare is gone or is a task's now, and what a quit left half written.
    async fn sweep_records(
        &self,
        project_path: &str,
        referenced_folders: &ReferencedFolders,
    ) -> Result<(), WorktreeError> {
        let root = self.worktrees.spare_records_root_for(project_path);
        let platform = self.worktrees.platform();
        let files = self
            .worktrees
            .on_disk(move |disk| disk.readdir(&root, platform));
        // Without that folder no spare was ever made here.
        let files = files.await.unwrap_or_default();
        if files.is_empty() {
            return Ok(());
        }
        // Again, because a task may have taken one meanwhile.
        let referenced = read_folders(referenced_folders).await?;
        for file_name in files {
            // What a spare saves is known for longer than any spare lives.
            if !file_name.starts_with(SPARE_FOLDER_PREFIX) {
                continue;
            }
            let folder = file_name.split('.').next().unwrap_or_default();
            let folder_path = self.worktrees.spare_path(project_path, folder);
            let is_spare = is_spare_worktree_folder(folder);
            // The one who makes it still writes this file.
            if is_spare && self.worktrees.is_worktree_creation_in_flight(&folder_path) {
                continue;
            }
            let is_live = is_spare
                && file_name == format!("{folder}.json")
                && !referenced.contains(folder)
                && self.worktrees.exists(&folder_path).await;
            if !is_live {
                let path = self.worktrees.spare_file(project_path, &file_name);
                let removed = self
                    .worktrees
                    .on_disk(move |disk| remove_file_if_there(disk, &path));
                // Nobody reads it, and the next start tries again.
                let _ = removed.await;
            }
        }
        Ok(())
    }
}

/// Makes the checkout of a spare, inside the git queue.
async fn check_out_spare(
    manager: &WorktreeManager,
    folder: &str,
    default_base: &str,
    signal: &CancellationToken,
) -> Result<(), WorktreeError> {
    throw_if_aborted(Some(signal))?;
    let git = manager.worktrees.git();
    let resolution = git
        .resolve_worktree_base(&manager.project_path, None, default_base, Some(signal))
        .await?;
    let kind = match resolution {
        WorktreeBaseResolution::Resolved {
            base_branch,
            start_point,
        } => {
            let options = CreationOptions {
                signal: Some(signal),
                verified_start_point: Some(&start_point),
                ..CreationOptions::default()
            };
            manager
                .create_spare_checkout(folder, &base_branch, options)
                .await?;
            return Ok(());
        }
        WorktreeBaseResolution::NoCommits => "no-commits",
        WorktreeBaseResolution::Unresolvable(_) => "unresolvable",
    };
    Err(WorktreeError::plain(format!(
        "no base branch to cut it from ({kind})"
    )))
}

async fn read_folders(
    referenced_folders: &ReferencedFolders,
) -> Result<HashSet<String>, WorktreeError> {
    let read = Arc::clone(referenced_folders);
    blocking(move || read())
        .await
        .map_err(WorktreeError::Outside)
}

/// A number of milliseconds as JavaScript has it. No script runs long enough to lose any.
#[expect(clippy::cast_precision_loss, reason = "it is below ten minutes")]
const fn milliseconds(elapsed: i64) -> f64 {
    elapsed as f64
}

#[cfg(test)]
#[path = "spare_worktree_tests.rs"]
mod tests;
