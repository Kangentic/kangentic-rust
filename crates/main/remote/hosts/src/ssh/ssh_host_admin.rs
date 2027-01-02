//! `src/main/remote/ssh-host-admin.ts`: what the SSH settings and the Add project dialog do. A host is
//! added, changed, removed and cleared here, and a project on one is prepared.
//!
//! Dropping the future of a method stops it where it is, which an original never does. A caller that may go
//! away early runs it in a task of its own.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use futures_util::future::try_join_all;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::files::{is_not_a_directory, is_not_found};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileWrite, HostInfo, HostProgramInfo,
    HostWriteResult, PathPresence, ReadFileResult, is_host_not_a_directory_error,
};
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::{
    Number, Project, ProjectCreateInput, ProjectFolderLeft, ProjectRemote, SshClearHostDataResult,
    SshClientStatus, SshConfigHost, SshDirectoryListing, SshHost, SshHostAddInput,
    SshHostConnectionState, SshHostKeyProbe, SshHostProgram, SshHostStatus, SshHostUpdateInput,
    SshRemoteFolderProbe, SshSignIn,
};

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::hosting::host_status::HostStatusBook;
use crate::hosting::program_update::Release;
use crate::hosting::remote_host_service::ssh_args_for;
use crate::report::{ReportSource, Reporter};
use crate::ssh::ssh_client::assert_safe_destination;
use crate::ssh::ssh_config_hosts::read_ssh_config_hosts;
use crate::ssh::ssh_setup::keys::{KEYS_ASIDE_SUFFIX, host_key_directory, remove_key_command};
use crate::ssh::ssh_setup::{HostKeyProbe, SshSetup, words_or};
use crate::{Log, blocking, lock, share, short_id};

mod folders;
mod sign_in;
#[cfg(test)]
mod tests;

pub use folders::{parse_directory_listing, resolve_host_folder};

const MAX_HOST_NAME_LENGTH: usize = 60;

/// The table of hosts. A removed host keeps its row, so that its projects can come back.
pub trait HostRows: Send + Sync {
    /// The hosts in use.
    fn list(&self) -> Result<Vec<SshHost>>;
    fn list_removed(&self) -> Result<Vec<SshHost>>;
    /// A host in use or a removed one.
    fn get_by_id(&self, host_id: &str) -> Result<Option<SshHost>>;
    fn create(&self, name: &str, destination: &str) -> Result<SshHost>;
    fn mark_removed(&self, host_id: &str) -> Result<()>;
    /// `None` when the row is gone.
    fn restore(&self, host_id: &str, name: &str) -> Result<Option<SshHost>>;
    fn set_key(&self, host_id: &str, key_path: Option<&str>, key_created: bool) -> Result<()>;
    fn rename(&self, host_id: &str, name: &str) -> Result<()>;
    fn set_destination(&self, host_id: &str, destination: &str) -> Result<()>;
    fn delete(&self, host_id: &str) -> Result<()>;
}

/// The parts of `RemoteHosting` that a change of a host needs.
pub trait AdminHosting: Send + Sync {
    fn host_info(&self, host_id: &str) -> Later<Result<HostInfo>>;
    fn program_info(&self, host_id: &str) -> Later<Result<HostProgramInfo>>;
    fn path_presence(&self, host_id: &str, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>>;
    fn read_file(&self, host_id: &str, path: &str) -> Later<Result<ReadFileResult>>;
    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
    ) -> Later<Result<HostWriteResult>>;
    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>>;
    fn disconnect(&self, host_id: &str) -> Later<Result<()>>;
    /// Ends once the host is connected, or its status says why it is not.
    fn connect_host(&self, host_id: &str) -> Later<()>;
    fn expect_first_connect(&self, host_id: &str);
    /// Refuses every start on the host until the answer is called.
    fn hold_starts(&self, host_id: &str) -> Release;
}

/// `RemoveProjectFolder`: the last step of a project's delete. The folder it had to leave, if any.
pub type RemoveProjectFolder = Box<dyn FnOnce() -> Later<Result<Option<ProjectFolderLeft>>> + Send>;

/// The projects of this app.
pub trait AdminProjects: Send + Sync {
    fn list_on_host(&self, host_id: &str) -> Result<Vec<Project>>;
    /// Deletes a project and gives the step that removes its folder.
    fn remove_project(&self, project: &Project) -> Later<Result<RemoveProjectFolder>>;
    fn suspend_project_sessions(&self, project: &Project) -> Later<Result<()>>;
    /// Takes a project out of the app and keeps its data.
    fn hide_project(&self, project: &Project) -> Result<()>;
    fn has_live_sessions(&self, host_id: &str) -> Result<bool>;
    /// Shows the projects of a host that came back, and starts what ran in them.
    fn reveal_projects(&self, host_id: &str) -> Later<Result<()>>;
    /// The list of projects changed.
    fn projects_changed(&self);
    /// Where the folder of a new project on a host goes, on this computer.
    fn new_shell_folder(&self) -> String;
    /// Deletes this computer's copy of a host's files.
    fn remove_home_mirror(&self, host_id: &str) -> Later<Result<()>>;
}

/// `renameWithRetry(from, to)`
pub type RenameFolder = Arc<dyn Fn(&str, &str) -> Later<Result<()>> + Send + Sync>;
/// `removeFolderWithinBudget(folder)`
pub type RemoveFolder = Arc<dyn Fn(&str) -> Later<Result<()>> + Send + Sync>;
/// The same for the folder of a project, which also says what kept it.
pub type RemoveShellFolder =
    Arc<dyn Fn(&str) -> Later<std::result::Result<(), ShellFolderStays>> + Send + Sync>;

/// Why the folder of a project is still there.
#[derive(Debug)]
pub struct ShellFolderStays {
    pub error: HostError,
    /// The entry inside it that would not go, when that is known.
    pub blocked_path: Option<String>,
}

#[derive(Clone)]
pub struct SshHostAdminDeps {
    pub rows: Arc<dyn HostRows>,
    pub hosting: Arc<dyn AdminHosting>,
    pub status: HostStatusBook,
    pub projects: Arc<dyn AdminProjects>,
    pub setup: SshSetup,
    pub rename_folder: RenameFolder,
    pub remove_folder: RemoveShellFolder,
    /// The folder that holds the folder of each project on a host. Nothing outside it is ever deleted.
    pub remote_projects_root: String,
    pub app_version: Option<String>,
    pub reporter: Arc<dyn Reporter>,
    pub log: Log,
}

/// Does its work when it goes away, whichever way that is.
struct Finally<Work: FnOnce()>(Option<Work>);

impl<Work: FnOnce()> Finally<Work> {
    const fn new(work: Work) -> Self {
        Self(Some(work))
    }
}

impl<Work: FnOnce()> Drop for Finally<Work> {
    fn drop(&mut self) {
        if let Some(work) = self.0.take() {
            work();
        }
    }
}

/// Two addresses with the same key are one host. The user's name keeps its case, and the host's does not
/// count.
fn address_key_of(destination: &str) -> String {
    let trimmed = trim(destination);
    let host_start = trimmed.rfind('@').map_or(0, |at| at + 1);
    let (user, host) = trimmed.split_at(host_start);
    format!("{user}{}", host.to_lowercase())
}

fn assert_host_name(name: &str) -> Result<()> {
    if (1..=MAX_HOST_NAME_LENGTH).contains(&length(name)) {
        return Ok(());
    }
    Err(HostError::refusal(format!(
        "Give the host a name of 1 to {MAX_HOST_NAME_LENGTH} characters."
    )))
}

fn shown_key(probe: HostKeyProbe, previous_fingerprint: Option<Option<String>>) -> SshHostKeyProbe {
    SshHostKeyProbe {
        hostname: probe.hostname,
        port: Number::from(probe.port),
        key_type: probe.key_type,
        fingerprint: probe.fingerprint,
        previous_fingerprint,
    }
}

impl SshHostAdminDeps {
    fn report(&self, error: &HostError, stage: &str) -> bool {
        self.reporter.report(ReportSource::Host, error, stage, None)
    }

    /// Deletes the folder on this computer that stands for a project on a host. A path outside the folder of
    /// such projects is left alone.
    async fn remove_shell_folder(&self, shell_folder: &str) -> Option<ProjectFolderLeft> {
        let platform = self.setup.platform;
        let root = platform.resolve(&[&self.remote_projects_root]);
        let target = platform.resolve(&[shell_folder]);
        let is_inside = target
            .strip_prefix(&root)
            .is_some_and(|rest| rest.starts_with(platform.separator()));
        if !is_inside {
            return None;
        }
        let stays = (self.remove_folder)(&target).await.err()?;
        let reported = self.report(&stays.error, "shell_folder_remove");
        Some(ProjectFolderLeft {
            path: target,
            reported,
            blocked_path: stays.blocked_path,
        })
    }
}

pub struct SshHostAdmin {
    deps: SshHostAdminDeps,
    /// The addresses that are being added or changed.
    adding: Mutex<HashSet<String>>,
    client_check: Mutex<Option<SharedAnswer<SshClientStatus>>>,
}

impl SshHostAdmin {
    #[must_use]
    pub fn new(deps: SshHostAdminDeps) -> Self {
        Self {
            deps,
            adding: Mutex::default(),
            client_check: Mutex::default(),
        }
    }

    /// Whether there is an `ssh`, looked for once, and again only to `refresh`.
    pub fn detect_client(&self, refresh: bool) -> SharedAnswer<SshClientStatus> {
        let mut last = lock(&self.client_check);
        if let Some(check) = last.as_ref() {
            let is_running = check.peek().is_none();
            if is_running || !refresh {
                return check.clone();
            }
        }
        let setup = self.deps.setup.clone();
        let check = share(async move { setup.detect_ssh_client().await });
        *last = Some(check.clone());
        check
    }

    /// # Errors
    /// When the hosts or their projects cannot be read.
    pub fn list_hosts(&self) -> Result<Vec<SshHostStatus>> {
        let hosts = self.deps.rows.list()?;
        hosts.into_iter().map(|host| self.status_of(host)).collect()
    }

    /// # Errors
    /// When this app cannot sign in with the key in the file, with the reason.
    pub async fn check_key_file(&self, key_file_path: &str) -> Result<()> {
        self.deps.setup.check_key_file(key_file_path).await
    }

    /// The hosts the user's own SSH config names.
    pub async fn list_config_hosts(&self) -> Vec<SshConfigHost> {
        let SshSetup {
            disk,
            platform,
            home_directory,
            ..
        } = self.deps.setup.clone();
        blocking(move || read_ssh_config_hosts(&*disk, platform, &home_directory)).await
    }

    /// # Errors
    /// When the host cannot be reached.
    pub async fn probe_host_key(&self, destination: &str) -> Result<SshHostKeyProbe> {
        let probe = self.deps.setup.probe_host_key(destination).await?;
        Ok(shown_key(probe, None))
    }

    /// Adds a host and connects it. The address of a removed host brings that one back, with its projects.
    ///
    /// # Errors
    /// When the input is no use, the host shows another key than the user saw, or the sign-in fails. Then
    /// nothing of the host is left.
    pub async fn add_host(&self, input: &SshHostAddInput) -> Result<SshHostStatus> {
        let name = trim(&input.name);
        assert_host_name(name)?;
        assert_safe_destination(&input.destination)?;
        let address = address_key_of(&input.destination);
        if let Some(existing) = find_at(self.deps.rows.list()?, &address) {
            return Err(already_added(&input.destination, &existing));
        }
        if !lock(&self.adding).insert(address.clone()) {
            return Err(being_added(&input.destination));
        }
        let _added = self.free_later(address.clone());
        let removed = find_at(self.deps.rows.list_removed()?, &address);
        self.add_new_host(input, name, removed).await
    }

    fn free_later(&self, address: String) -> Finally<impl FnOnce()> {
        Finally::new(move || {
            lock(&self.adding).remove(&address);
        })
    }

    async fn add_new_host(
        &self,
        input: &SshHostAddInput,
        name: &str,
        removed: Option<SshHost>,
    ) -> Result<SshHostStatus> {
        let SshHostAdminDeps {
            rows,
            hosting,
            setup,
            projects,
            log,
            ..
        } = &self.deps;
        setup
            .trust_host_key(&input.destination, &input.expected_fingerprint)
            .await?;
        let restored = match &removed {
            Some(removed) => rows.restore(&removed.id, name)?,
            None => None,
        };
        let is_restored = restored.is_some();
        let host = match restored {
            Some(host) => host,
            None => rows.create(name, &input.destination)?,
        };
        let mut created_key = None;
        let signed_in = self
            .apply_sign_in(
                &host.id,
                &input.destination,
                &input.sign_in,
                &mut created_key,
            )
            .await;
        if let Err(error) = signed_in {
            if let Some(key_path) = created_key {
                self.take_key_off_host(&input.destination, &key_path, name)
                    .await;
            }
            // Kept bug: when the row cannot be taken back, that error is shown and the first one is lost.
            if is_restored {
                rows.mark_removed(&host.id)?;
            } else {
                rows.delete(&host.id)?;
            }
            // The first error is the one that is told. Keys that stay lie in the app's own folder.
            let _ = setup.delete_host_keys(&host.id).await;
            return Err(error);
        }
        if is_restored {
            hosting.expect_first_connect(&host.id);
        }
        hosting.connect_host(&host.id).await;
        if is_restored && let Err(error) = projects.reveal_projects(&host.id).await {
            self.deps.report(&error, "reveal_projects");
            log(&format!(
                "[remote] could not start {}'s projects again: {error}",
                host.name
            ));
        }
        self.status_now(host)
    }

    /// Renames a host, or moves it to another address or sign-in once that is proven to work.
    ///
    /// # Errors
    /// When the input is no use, terminals still run there, or the host cannot be signed in to. Then the host
    /// is as it was.
    pub async fn update_host(
        &self,
        host_id: &str,
        input: &SshHostUpdateInput,
    ) -> Result<SshHostStatus> {
        let SshHostAdminDeps {
            rows,
            hosting,
            setup,
            projects,
            ..
        } = &self.deps;
        let host = self.require_host(host_id)?;
        let name = trim(&input.name);
        assert_host_name(name)?;
        let destination = trim(&input.destination);
        let address = address_key_of(destination);
        let address_changed = address != address_key_of(&host.destination);
        if !address_changed && input.sign_in.is_none() {
            rows.rename(host_id, name)?;
            return self.status_now(host);
        }
        assert_safe_destination(destination)?;
        let fingerprint = input.expected_fingerprint.as_deref().unwrap_or_default();
        if address_changed {
            let mut others = rows.list()?;
            others.retain(|candidate| candidate.id != host_id);
            if let Some(other) = find_at(others, &address) {
                return Err(already_added(destination, &other));
            }
            if find_at(rows.list_removed()?, &address).is_some() {
                return Err(HostError::refusal(format!(
                    "{destination} belongs to a host you removed, with its projects. Add it again from Add host to bring them back."
                )));
            }
            if lock(&self.adding).contains(&address) {
                return Err(being_added(destination));
            }
            if fingerprint.is_empty() {
                return Err(HostError::refusal(
                    "Show the new address's key and trust it before saving the address.",
                ));
            }
            if host.key_created && input.sign_in.is_none() {
                return Err(HostError::refusal(
                    "Sign in again for the new address: the key Kangentic made was added to the old one.",
                ));
            }
        }
        if projects.has_live_sessions(host_id)? {
            return Err(HostError::refusal(
                "Stop the terminals running on this host first. Changing its address or sign-in restarts the connection.",
            ));
        }
        {
            let was_free = lock(&self.adding).insert(address.clone());
            if address_changed && !was_free {
                return Err(being_added(destination));
            }
            let _changed = self.free_later(address);
            if address_changed {
                setup.trust_host_key(destination, fingerprint).await?;
            }
            let change = match &input.sign_in {
                Some(sign_in) => Some(
                    self.begin_sign_in_change(&host, destination, sign_in)
                        .await?,
                ),
                None => None,
            };
            if let Err(error) = self.prove_sign_in(host_id, destination).await {
                return Err(match &change {
                    Some(change) => self.with_rollback(error, change, None).await,
                    None => error,
                });
            }
            rows.set_destination(host_id, destination)?;
            rows.rename(host_id, name)?;
            if let Some(change) = change {
                self.commit_sign_in_change(&change).await;
            }
        }
        self.disconnect(host_id).await;
        hosting.connect_host(host_id).await;
        self.status_now(host)
    }

    /// # Errors
    /// When the host is not set up.
    pub async fn reconnect_host(&self, host_id: &str) -> Result<SshHostStatus> {
        let host = self.require_host(host_id)?;
        self.deps.hosting.expect_first_connect(host_id);
        self.deps.hosting.connect_host(host_id).await;
        self.status_of(host)
    }

    /// The program that runs on the host.
    ///
    /// # Errors
    /// When the host is not set up, or cannot be asked.
    pub async fn host_program(&self, host_id: &str) -> Result<SshHostProgram> {
        self.require_host(host_id)?;
        let info = self.deps.hosting.program_info(host_id).await?;
        Ok(SshHostProgram {
            version: info.version,
            app_version: self.deps.app_version.clone(),
            started_at: info.started_at,
            live_sessions: Number::from(info.live_sessions),
            installed_versions: info.installed_versions,
        })
    }

    /// The key a host shows now, beside the one that was trusted.
    ///
    /// # Errors
    /// When the host is not set up, or cannot be reached.
    pub async fn probe_changed_host_key(&self, host_id: &str) -> Result<SshHostKeyProbe> {
        let host = self.require_host(host_id)?;
        let probe = self.deps.setup.probe_host_key(&host.destination).await?;
        let previous = self
            .deps
            .setup
            .read_recorded_fingerprint(&host.destination)
            .await;
        Ok(shown_key(probe, Some(previous)))
    }

    /// Trusts a host's new key in place of its old one, and connects.
    ///
    /// # Errors
    /// When the host is not set up, or shows another key than the user saw.
    pub async fn trust_new_host_key(
        &self,
        host_id: &str,
        shown_fingerprint: &str,
    ) -> Result<SshHostStatus> {
        let host = self.require_host(host_id)?;
        self.deps
            .setup
            .replace_host_key(&host.destination, shown_fingerprint)
            .await?;
        self.deps.hosting.connect_host(host_id).await;
        self.status_of(host)
    }

    /// Takes a host out of the app and hides its projects. Its row and their data stay.
    ///
    /// # Errors
    /// When the host is not set up, or an agent on it cannot be paused. Then nothing is hidden.
    pub async fn remove_host(&self, host_id: &str) -> Result<()> {
        let SshHostAdminDeps {
            rows,
            hosting,
            setup,
            projects,
            status,
            ..
        } = &self.deps;
        let host = self.require_host(host_id)?;
        let on_host = projects.list_on_host(host_id)?;
        {
            let _held = Finally::new(hosting.hold_starts(host_id));
            for project in &on_host {
                projects.suspend_project_sessions(project).await?;
            }
            if let Some(key_path) = key_path_of(&host).filter(|_| host.key_created) {
                self.take_key_off_host(&host.destination, key_path, &host.name)
                    .await;
            }
            self.disconnect(host_id).await;
            status.remove(host_id);
            // The host goes all the same. Keys that stay lie in the app's own folder.
            let _ = setup.delete_host_keys(host_id).await;
            rows.mark_removed(host_id)?;
        }
        for project in &on_host {
            projects.hide_project(project)?;
        }
        projects.projects_changed();
        Ok(())
    }

    /// Deletes the projects of a host from this computer. The host stays, and nothing is asked of it.
    ///
    /// # Errors
    /// When a project could not be deleted, once the others are. Names each one, and each folder that stayed.
    pub async fn clear_host_data(&self, host_id: &str) -> Result<SshClearHostDataResult> {
        let SshHostAdminDeps { projects, log, .. } = &self.deps;
        let host = self.require_host(host_id)?;
        let mut removals = Vec::new();
        let mut failed = Vec::new();
        let mut first_failure = None;
        for project in projects.list_on_host(host_id)? {
            match projects.remove_project(&project).await {
                Ok(remove_folder) => removals.push((remove_folder, project.path)),
                Err(error) => {
                    log(&format!(
                        "[remote] could not clear {}: {error}",
                        project.name
                    ));
                    failed.push(format!("{}: {error}", project.name));
                    first_failure.get_or_insert(error);
                }
            }
        }
        // A project that is left still reads the transcripts in the copy.
        if failed.is_empty()
            && let Err(error) = projects.remove_home_mirror(host_id).await
        {
            self.deps.report(&error, "home_mirror_remove");
            log(&format!(
                "[remote] could not remove the copy of {}'s files: {error}",
                host.name
            ));
        }
        projects.projects_changed();
        // Together, as each may wait long for a folder another program holds. One that fails stops no other.
        let removals = removals.into_iter().map(|(remove_folder, shell_folder)| {
            let deps = self.deps.clone();
            share(async move {
                Ok::<_, HostError>(match remove_folder().await? {
                    Some(left) => Some(left),
                    None => deps.remove_shell_folder(&shell_folder).await,
                })
            })
        });
        let left = try_join_all(removals.collect::<Vec<_>>()).await?;
        let folders_left: Vec<_> = left.into_iter().flatten().collect();
        let Some(first_failure) = first_failure else {
            return Ok(SshClearHostDataResult { folders_left });
        };
        let still_there = folders_left
            .iter()
            .map(|left| format!("{} is still on disk", left.path));
        failed.extend(still_there);
        Err(
            HostError::new(format!("Could not clear {}", failed.join("; ")))
                .with_cause(first_failure),
        )
    }

    /// Deletes the folder on this computer that stands for a project on a host, and gives it when it stayed.
    pub async fn remove_shell_folder(&self, shell_folder: &str) -> Option<ProjectFolderLeft> {
        self.deps.remove_shell_folder(shell_folder).await
    }

    async fn disconnect(&self, host_id: &str) {
        if let Err(error) = self.deps.hosting.disconnect(host_id).await {
            (self.deps.log)(&format!(
                "[remote] could not stop the link for {}: {error}",
                short_id(host_id)
            ));
        }
    }

    fn require_host(&self, host_id: &str) -> Result<SshHost> {
        let host = self.deps.rows.get_by_id(host_id)?;
        let in_use = |host: &SshHost| host.removed_at.as_deref().is_none_or(str::is_empty);
        host.filter(in_use)
            .ok_or_else(|| HostError::refusal("That host is not set up in Kangentic."))
    }

    /// The status with the host's row as it is now, or as it was when it is gone.
    fn status_now(&self, before: SshHost) -> Result<SshHostStatus> {
        let now = self.deps.rows.get_by_id(&before.id)?;
        self.status_of(now.unwrap_or(before))
    }

    fn status_of(&self, host: SshHost) -> Result<SshHostStatus> {
        let status = self.deps.status.get(&host.id);
        let project_count = Number::from(self.deps.projects.list_on_host(&host.id)?.len());
        let (state, detail, since) = match status {
            Some(status) => (status.state, status.detail, Some(status.since)),
            None => (SshHostConnectionState::Connecting, None, None),
        };
        Ok(SshHostStatus {
            host,
            state,
            detail,
            since,
            project_count,
        })
    }
}

fn find_at(hosts: Vec<SshHost>, address: &str) -> Option<SshHost> {
    hosts
        .into_iter()
        .find(|host| address_key_of(&host.destination) == address)
}

fn already_added(destination: &str, host: &SshHost) -> HostError {
    HostError::refusal(format!(
        "{destination} is already added as \"{}\".",
        host.name
    ))
}

fn being_added(destination: &str) -> HostError {
    HostError::refusal(format!("{destination} is already being added."))
}

fn key_path_of(host: &SshHost) -> Option<&str> {
    host.key_path.as_deref().filter(|path| !path.is_empty())
}
