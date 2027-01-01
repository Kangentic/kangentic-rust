//! The folder an account's CLI uses as its home.
//!
//! It shares with the agent's own home what the adapter names: conversations through links, settings as copies. So
//! the login is the only thing an account has to itself. A refresh runs before each start on the account.

mod disk;
mod files;
mod links;

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::{EntryKind, FileStat, Files, is_not_found};
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_common::shared::path_containment::{comparable, relative_stays_inside};
use kangentic_agent_launch::accounts::{AnyError, SharedEntry, SharedHow};
use kangentic_config::outside::{Later, OpenReads};
use tokio::runtime::Handle;

use crate::homes::home_record::HomeRecord;
use crate::service::background::SerialQueue;
use crate::words::words;

pub use disk::{FolderDisk, WritePrivateJson};

words! {
    pub enum AccountFolderProblemCode {
        LinkFailed = "link-failed",
        /// Something the user put there stays as it is.
        UserOwned = "user-owned",
        KeptAside = "kept-aside",
        HistoryPrivate = "history-private",
        ChangeReplaced = "change-replaced",
    }
}

words! {
    /// What stands where an entry goes.
    pub enum UserOwnedShape {
        LinkElsewhere = "link-elsewhere",
        File = "file",
        Link = "link",
        NotAFile = "not-a-file",
    }
}

words! {
    /// Where a link that is not the entry's own leads.
    pub enum LinkTargetClass {
        BuiltinHome = "builtin-home",
        KangenticAccount = "kangentic-account",
        /// The home of an earlier refresh.
        RecordedHome = "recorded-home",
        Other = "other",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountFolderProblem {
    /// The entry's name, or `.` for the folder itself.
    pub entry: String,
    pub code: AccountFolderProblemCode,
    /// For a log on this computer: it names paths.
    pub detail: String,
    pub shape: Option<UserOwnedShape>,
    pub link_target: Option<LinkTargetClass>,
}

/// What a refresh found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountFolderReport {
    pub problems: Vec<AccountFolderProblem>,
    /// A session on the account could write where the app does not read, so none may start.
    pub conversation_link_failed: bool,
    /// The prompt history is not the home's.
    pub history_private: bool,
}

/// Homes a link may lead to that this app made itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownHomes {
    /// The home without any variable set.
    pub builtin_home: Option<String>,
    pub accounts_root: Option<String>,
}

#[derive(Clone)]
pub struct ProvisionInput {
    pub account_folder: String,
    pub default_home: String,
    pub entries: Vec<SharedEntry>,
    /// The entries are in this folder of the account's, not in the account's itself.
    pub account_data_subfolder: Option<String>,
    pub known_homes: KnownHomes,
}

/// Why a folder was not refreshed at all.
#[derive(Debug, thiserror::Error)]
pub enum FolderError {
    #[error("Refusing to provision against a real home folder under test: {0}")]
    RealHomeUnderTest(String),
    #[error("An account folder cannot overlap the default home: {0}")]
    Overlap(String),
    #[error(transparent)]
    Disk(#[from] io::Error),
    /// The lock of an entry failed, or the work ended early.
    #[error("{0}")]
    Entry(#[source] AnyError),
}

/// The folder all account folders are in.
#[must_use]
pub fn accounts_root_of(platform: Platform, config_dir: &str) -> String {
    platform.join(&[config_dir, "accounts"])
}

/// `None` when nothing is there. Another failure is an error.
fn link_stat_if_present(files: &(impl Files + ?Sized), path: &str) -> io::Result<Option<FileStat>> {
    match files.link_stat(path) {
        Ok(stat) => Ok(Some(stat)),
        Err(error) if is_not_found(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

fn kind_if_present(files: &(impl Files + ?Sized), path: &str) -> io::Result<Option<EntryKind>> {
    link_stat_if_present(files, path).map(|stat| stat.map(|stat| stat.kind))
}

fn real_or_resolved(files: &(impl Files + ?Sized), platform: Platform, path: &str) -> String {
    files
        .real_path(path)
        .unwrap_or_else(|_| platform.resolve(&[path]))
}

/// Whether both lead to the same place, or `child` leads into `parent`. Links are followed.
pub fn is_inside_or_same(
    files: &(impl Files + ?Sized),
    platform: Platform,
    child: &str,
    parent: &str,
) -> bool {
    let child = comparable(&real_or_resolved(files, platform, child), platform);
    let parent = comparable(&real_or_resolved(files, platform, parent), platform);
    child == parent || {
        let relative = platform.relative(&parent, &child);
        !relative.is_empty() && relative_stays_inside(&relative, platform)
    }
}

/// `C:\work` for `\\?\C:\work`, as a junction may name its target.
#[must_use]
pub fn without_long_path_prefix(target: &str) -> String {
    const PREFIX: &str = r"\\?\";
    const SHARE: &str = r"UNC\";
    let Some(rest) = target.strip_prefix(PREFIX) else {
        return target.to_owned();
    };
    match rest.split_at_checked(SHARE.len()) {
        Some((start, share)) if start.eq_ignore_ascii_case(SHARE) => format!(r"\\{share}"),
        _ => rest.to_owned(),
    }
}

words! {
    /// Why a folder of the user's cannot become an account.
    pub enum ExistingFolderRefusal {
        Missing = "missing",
        IsDefaultHome = "is-default-home",
        InsideDefaultHome = "inside-default-home",
        ContainsDefaultHome = "contains-default-home",
        LinksIntoDefaultHome = "links-into-default-home",
    }
}

/// `None` when the folder can become an account.
///
/// # Errors
/// When the folder cannot be looked at.
pub fn check_existing_folder(
    files: &(impl Files + ?Sized),
    platform: Platform,
    folder: &str,
    default_home: &str,
) -> io::Result<Option<ExistingFolderRefusal>> {
    if kind_if_present(files, folder)? != Some(EntryKind::Directory) {
        return Ok(Some(ExistingFolderRefusal::Missing));
    }
    let real = |path: &str| comparable(&real_or_resolved(files, platform, path), platform);
    if real(folder) == real(default_home) {
        return Ok(Some(ExistingFolderRefusal::IsDefaultHome));
    }
    if is_inside_or_same(files, platform, folder, default_home) {
        return Ok(Some(ExistingFolderRefusal::InsideDefaultHome));
    }
    if is_inside_or_same(files, platform, default_home, folder) {
        return Ok(Some(ExistingFolderRefusal::ContainsDefaultHome));
    }
    for name in files.names_in(folder)? {
        let entry = platform.join(&[folder, &name]);
        if kind_if_present(files, &entry)? == Some(EntryKind::Link)
            && is_inside_or_same(files, platform, &entry, default_home)
        {
            return Ok(Some(ExistingFolderRefusal::LinksIntoDefaultHome));
        }
    }
    Ok(None)
}

/// The path of an entry, whose name has `/` between its parts on every system.
fn entry_path(platform: Platform, root: &str, name: &str) -> String {
    let parts: Vec<&str> = std::iter::once(root).chain(name.split('/')).collect();
    platform.join(&parts)
}

/// What a refresh works with.
pub struct FolderHost {
    pub disk: Arc<dyn FolderDisk>,
    pub writer: Arc<dyn WritePrivateJson>,
    pub open_reads: Arc<dyn OpenReads>,
    pub clock: Arc<dyn Clock>,
    pub platform: Platform,
    /// The variables this process was started with.
    pub environment: Environment,
    /// `os.tmpdir()`
    pub temp_folder: String,
    /// `os.homedir()`
    pub home_folder: String,
}

impl FolderHost {
    fn is_inside_or_same(&self, child: &str, parent: &str) -> bool {
        is_inside_or_same(&*self.disk, self.platform, child, parent)
    }

    /// Fails when this is a test run of the original and the home is this user's own.
    ///
    /// # Errors
    /// [`FolderError::RealHomeUnderTest`]
    pub fn refuse_real_home_under_test(&self, default_home: &str) -> Result<(), FolderError> {
        let is_set = |name: &str| {
            self.environment
                .get(name)
                .is_some_and(|value| !value.is_empty())
        };
        let under_test = self
            .environment
            .get("NODE_ENV")
            .is_some_and(|value| value == "test")
            || is_set("VITEST");
        if under_test
            && !self.is_inside_or_same(default_home, &self.temp_folder)
            && self.is_inside_or_same(default_home, &self.home_folder)
        {
            return Err(FolderError::RealHomeUnderTest(default_home.to_owned()));
        }
        Ok(())
    }

    fn check(&self, input: &ProvisionInput) -> Result<(), FolderError> {
        self.refuse_real_home_under_test(&input.default_home)?;
        if self.is_inside_or_same(&input.account_folder, &input.default_home)
            || self.is_inside_or_same(&input.default_home, &input.account_folder)
        {
            return Err(FolderError::Overlap(input.account_folder.clone()));
        }
        Ok(())
    }

    fn ensure_parent(&self, target: &str) -> io::Result<()> {
        self.disk
            .create_private_directories(&self.platform.dirname(target))
    }

    /// Moves what is there out of the way, and answers where it is now.
    fn set_aside(&self, target: &str) -> io::Result<String> {
        let aside = format!("{target}.kangentic-kept-{}", self.clock.now_ms());
        self.disk.rename(target, &aside)?;
        Ok(aside)
    }
}

/// One refresh of one folder.
struct Refresh<'run> {
    host: &'run FolderHost,
    input: &'run ProvisionInput,
    /// Where the entries of the account are.
    account_root: String,
    report: AccountFolderReport,
    record: HomeRecord,
}

impl Refresh<'_> {
    fn home_entry(&self, name: &str) -> String {
        entry_path(self.host.platform, &self.input.default_home, name)
    }

    fn account_entry(&self, name: &str) -> String {
        entry_path(self.host.platform, &self.account_root, name)
    }

    fn problem(&mut self, entry: &str, code: AccountFolderProblemCode, detail: String) {
        self.report.problems.push(AccountFolderProblem {
            entry: entry.to_owned(),
            code,
            detail,
            shape: None,
            link_target: None,
        });
    }

    fn user_owned(
        &mut self,
        entry: &str,
        detail: String,
        shape: UserOwnedShape,
        link_target: Option<LinkTargetClass>,
    ) {
        self.report.problems.push(AccountFolderProblem {
            entry: entry.to_owned(),
            code: AccountFolderProblemCode::UserOwned,
            detail,
            shape: Some(shape),
            link_target,
        });
    }

    async fn all_entries(&mut self) -> Result<(), FolderError> {
        for entry in &self.input.entries {
            match &entry.how {
                SharedHow::LinkDir {
                    conversation_bearing,
                    only_on,
                } => {
                    let platform = self.host.platform;
                    if only_on.as_ref().is_none_or(|only| only.contains(&platform)) {
                        self.link_directory(&entry.name, *conversation_bearing)?;
                    }
                }
                SharedHow::OwnDir => self.own_directory(&entry.name)?,
                SharedHow::HardlinkFile { holds } => self.link_file(&entry.name, *holds),
                SharedHow::CopyFile(copy) => self.copy_file(&entry.name, copy)?,
                SharedHow::Text(text) => self.write_text(&entry.name, text),
                SharedHow::DeriveJson(derived) => self.derive_json(&entry.name, derived).await?,
            }
        }
        let has_folders = self
            .input
            .entries
            .iter()
            .any(|entry| matches!(entry.how, SharedHow::LinkDir { .. } | SharedHow::OwnDir));
        if has_folders && !self.report.conversation_link_failed {
            let home = self.host.platform.resolve(&[&self.input.default_home]);
            self.record.set_linked_home(home);
        }
        Ok(())
    }
}

async fn refresh(
    host: &FolderHost,
    input: &ProvisionInput,
) -> Result<AccountFolderReport, FolderError> {
    let account_root = match input.account_data_subfolder.as_deref() {
        Some(subfolder) if !subfolder.is_empty() => {
            host.platform.join(&[&input.account_folder, subfolder])
        }
        _ => input.account_folder.clone(),
    };
    let folders_made = host
        .disk
        .create_directories(&input.default_home)
        .and_then(|()| host.disk.create_private_directories(&account_root));
    let mut refresh = Refresh {
        host,
        input,
        account_root,
        report: AccountFolderReport::default(),
        record: HomeRecord::load(&*host.disk, host.platform, &input.account_folder),
    };
    if let Err(error) = folders_made {
        refresh.report.conversation_link_failed = true;
        refresh.problem(".", AccountFolderProblemCode::LinkFailed, error.to_string());
        return Ok(refresh.report);
    }
    let outcome = refresh.all_entries().await;
    // What was written before a failure is recorded too.
    refresh.record.save(&*host.writer);
    outcome.map(|()| refresh.report)
}

/// Refreshes the folders, each by one refresh at a time. The app makes one.
pub struct AccountFolders {
    host: Arc<FolderHost>,
    runtime: Handle,
    queues: Mutex<HashMap<String, Arc<SerialQueue>>>,
}

impl AccountFolders {
    #[must_use]
    pub fn new(host: FolderHost, runtime: Handle) -> Self {
        Self {
            host: Arc::new(host),
            runtime,
            queues: Mutex::default(),
        }
    }

    #[must_use]
    pub fn host(&self) -> &FolderHost {
        &self.host
    }

    fn queue_of(&self, account_folder: &str) -> Arc<SerialQueue> {
        let mut queues = self.queues.lock().unwrap_or_else(PoisonError::into_inner);
        let queue = queues
            .entry(comparable(account_folder, self.host.platform))
            .or_insert_with(|| Arc::new(SerialQueue::new(self.runtime.clone())));
        Arc::clone(queue)
    }

    /// Brings the folder in step with the home, after every refresh of it asked for before. It runs whether or not
    /// anybody waits for it.
    ///
    /// The answer is an error when the two overlap, or when the disk or the lock of an entry fails in a way the
    /// report has no word for.
    pub fn provision(
        &self,
        input: ProvisionInput,
    ) -> Later<Result<AccountFolderReport, FolderError>> {
        if let Err(error) = self.host.check(&input) {
            return Box::pin(std::future::ready(Err(error)));
        }
        let (host, runtime) = (Arc::clone(&self.host), self.runtime.clone());
        self.queue_of(&input.account_folder).run(async move {
            let waiting = runtime.clone();
            // The disk holds its thread up, so the whole refresh has one for that.
            let refreshed =
                runtime.spawn_blocking(move || waiting.block_on(refresh(&host, &input)));
            refreshed
                .await
                .unwrap_or_else(|failure| Err(FolderError::Entry(failure.into())))
        })
    }
}

/// What a rename onto the path has to wait for.
async fn reads_closed(open_reads: &dyn OpenReads, path: &str) {
    if let Some(closed) = open_reads.blocking_rename(Path::new(path)) {
        closed.await;
    }
}
