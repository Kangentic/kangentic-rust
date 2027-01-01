//! `session-file-delivery.ts`: puts a file where the agent of a session can open it, on this computer or on its
//! host.

use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use futures_util::future::{LocalBoxFuture, join_all};
use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::EntryKind;
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::files::host_attachments::copy_attachments_to_host;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_shared_domain::js;
use kangentic_shared_types::HostFile;
use kangentic_workflows::app::Projects;
use regex::Regex;

use crate::app::{Failure, Sessions};
use crate::blocking;
use crate::files::session_captures::{PayloadRules, path_for_agent, session_capture_dir};

const MAX_HOST_FILE_BYTES: u64 = 50 * 1024 * 1024;
const HOST_COPY_WAIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFileTarget {
    pub project_path: String,
    pub session_id: String,
    pub agent_folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionFileContent {
    Bytes(Vec<u8>),
    /// The path of a file on this computer.
    CopyOf(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFile {
    pub name: String,
    pub content: SessionFileContent,
}

/// Takes a delivered file away again. What cannot be removed stays.
pub struct RemoveSessionFile(Box<dyn FnOnce() -> LocalBoxFuture<'static, ()>>);

impl RemoveSessionFile {
    pub async fn remove(self) {
        self.0().await;
    }
}

impl fmt::Debug for RemoveSessionFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoveSessionFile")
            .finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub enum SessionFileOutcome {
    Delivered {
        /// How the agent names it.
        agent_path: String,
        remove: RemoveSessionFile,
    },
    NotOnHost {
        reason: String,
    },
}

pub struct SessionFiles {
    pub hosts: ProjectHosts,
    pub disk: Arc<dyn Disk>,
    pub rules: Rc<dyn PayloadRules>,
    pub sessions: Rc<dyn Sessions>,
    pub projects: Rc<dyn Projects>,
    pub timers: Rc<Timers>,
}

async fn remove_local(disk: Arc<dyn Disk>, path: String) {
    // A copy that stays is swept with its session's folder.
    let _ = blocking(move || disk.remove_file(&path)).await;
}

impl SessionFiles {
    const fn platform(&self) -> Platform {
        self.hosts.platform
    }

    /// `deliverSessionFiles`: one answer for each file, in their order.
    ///
    /// # Errors
    /// When one cannot be written on this computer. None of them is left there then.
    pub async fn deliver(
        &self,
        target: &SessionFileTarget,
        files: Vec<SessionFile>,
    ) -> Result<Vec<SessionFileOutcome>, Failure> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let folder = session_capture_dir(
            &*self.rules,
            self.platform(),
            &target.project_path,
            &target.session_id,
        )?;
        let paths = files
            .iter()
            .map(|file| self.platform().join(&[&folder, &file.name]))
            .collect::<Vec<_>>();
        let disk = self.disk.clone();
        blocking(move || disk.create_directories(&folder)).await?;
        let delivered = self.deliver_to(target, files, &paths).await;
        if delivered.is_err() {
            let removals = paths
                .into_iter()
                .map(|path| remove_local(self.disk.clone(), path));
            join_all(removals).await;
        }
        delivered
    }

    async fn deliver_to(
        &self,
        target: &SessionFileTarget,
        files: Vec<SessionFile>,
        local_paths: &[String],
    ) -> Result<Vec<SessionFileOutcome>, Failure> {
        for (file, path) in files.into_iter().zip(local_paths) {
            let (disk, path) = (self.disk.clone(), path.clone());
            blocking(move || match file.content {
                SessionFileContent::Bytes(bytes) => disk.write(&path, &bytes),
                SessionFileContent::CopyOf(source) => disk.copy(&source, &path),
            })
            .await?;
        }
        let paths = self.hosts.paths_of(&target.project_path)?;
        let Some(host_id) = paths.host_id.clone().filter(|id| !id.is_empty()) else {
            let here = local_paths
                .iter()
                .map(|path| self.delivered_here(target, path));
            return Ok(here.collect());
        };
        let project = Some(target.project_path.as_str());
        let failures = copy_attachments_to_host(
            &self.hosts,
            &self.disk,
            project,
            local_paths,
            None,
            HOST_COPY_WAIT,
        )
        .await?;
        let reasons: HashMap<String, String> = failures
            .into_iter()
            .map(|failure| (failure.host_path, failure.reason))
            .collect();
        let outcomes = local_paths.iter().map(async |local_path| {
            let host_path = paths.to_agent(local_path);
            if let Some(reason) = reasons.get(&host_path) {
                remove_local(self.disk.clone(), local_path.clone()).await;
                return SessionFileOutcome::NotOnHost {
                    reason: reason.clone(),
                };
            }
            self.delivered_there(&host_id, local_path, host_path)
        });
        Ok(join_all(outcomes).await)
    }

    fn delivered_here(&self, target: &SessionFileTarget, local_path: &str) -> SessionFileOutcome {
        let path = path_for_agent(
            &*self.rules,
            self.platform(),
            &target.agent_folder,
            local_path,
        );
        let agent_path = if self.platform().is_windows() {
            path.replace('\\', "/")
        } else {
            path
        };
        let (disk, local_path) = (self.disk.clone(), local_path.to_owned());
        SessionFileOutcome::Delivered {
            agent_path,
            remove: RemoveSessionFile(Box::new(|| Box::pin(remove_local(disk, local_path)))),
        }
    }

    fn delivered_there(
        &self,
        host_id: &str,
        local_path: &str,
        host_path: String,
    ) -> SessionFileOutcome {
        let (disk, access) = (self.disk.clone(), self.hosts.access.clone());
        let (host_id, local_path, on_host) =
            (host_id.to_owned(), local_path.to_owned(), host_path.clone());
        let remove = async move {
            remove_local(disk, local_path).await;
            if let Some(host) = access(&host_id) {
                // One that stays on the host is swept there with its session's folder.
                let _ = host.remove_files(vec![on_host]).await;
            }
        };
        SessionFileOutcome::Delivered {
            agent_path: host_path,
            remove: RemoveSessionFile(Box::new(|| Box::pin(remove))),
        }
    }

    /// `copyFileToSessionHost`: the copy on the session's host. `None` for a session on this computer, and for a
    /// path that is no whole one.
    ///
    /// # Errors
    /// A refusal that says why it could not be copied, or why the projects cannot be read.
    pub async fn copy_to_host(
        &self,
        session_id: &str,
        local_path: &str,
    ) -> Result<Option<HostFile>, Failure> {
        if !self.platform().is_absolute(local_path) {
            return Ok(None);
        }
        let Some(session) = self.sessions.path_context(session_id) else {
            return Ok(None);
        };
        let project = self.projects.get(&session.project_id)?;
        let Some(project_path) = project
            .map(|project| project.path)
            .filter(|path| !path.is_empty())
        else {
            return Ok(None);
        };
        let host_id = self.hosts.paths_of(&project_path)?.host_id;
        if host_id.is_none_or(|id| id.is_empty()) {
            return Ok(None);
        }
        let (disk, path) = (self.disk.clone(), local_path.to_owned());
        let stat = blocking(move || disk.stat(&path))
            .await
            .map_err(|error| RefusalError::with_cause("The file could not be read.", error))?;
        if stat.kind != EntryKind::File {
            return Err(RefusalError::new("Only files can be copied to the host.").into());
        }
        if stat.size > MAX_HOST_FILE_BYTES {
            return Err(RefusalError::new("The file is over 50 MB.").into());
        }
        let target = SessionFileTarget {
            project_path,
            session_id: session_id.to_owned(),
            agent_folder: session.command_folder,
        };
        let file = SessionFile {
            name: capture_name(self.platform(), local_path, self.timers.now_ms()),
            content: SessionFileContent::CopyOf(local_path.to_owned()),
        };
        match self.deliver(&target, vec![file]).await?.pop() {
            Some(SessionFileOutcome::Delivered { agent_path, .. }) => Ok(Some(HostFile {
                path: agent_path,
                shell_name: session.shell,
            })),
            Some(SessionFileOutcome::NotOnHost { reason }) => Err(RefusalError::new(reason).into()),
            None => Ok(None),
        }
    }
}

#[expect(clippy::expect_used, reason = "a fixed pattern, which the tests run")]
static NOT_IN_A_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}._ -]").expect("a valid pattern"));

const CAPTURE_NAME_UNITS: usize = 120;

/// `captureName`: a name of its own that starts with the time.
pub(crate) fn capture_name(platform: Platform, local_path: &str, now_ms: f64) -> String {
    let name = platform.basename(local_path);
    let safe = replace_unsafe(name);
    let whole = safe.trim_start_matches('.');
    let named = js::last_units(whole, CAPTURE_NAME_UNITS);
    // The original keeps the second half of a letter that the cut goes through, and a file name cannot hold it.
    if named.len() < whole.len() && js::length(named) < CAPTURE_NAME_UNITS {
        return format!("{now_ms}-\u{FFFD}{}", js::trim_end(named));
    }
    let named = js::trim(named);
    format!("{now_ms}-{}", if named.is_empty() { "file" } else { named })
}

fn replace_unsafe(name: &str) -> String {
    NOT_IN_A_NAME.replace_all(name, "_").into_owned()
}

impl fmt::Debug for SessionFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SessionFiles")
            .finish_non_exhaustive()
    }
}
