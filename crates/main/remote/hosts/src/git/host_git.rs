//! `src/main/remote/host-git.ts`: a project's git, run on its host. An answer that did not come is always an
//! error, never an empty one.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{
    SshRoot, is_under_local_root, local_path_to_host,
};
use kangentic_git_core::error::{Cause, GitError};
use kangentic_git_core::history::git_object_reader::{GitObjectRead, GitObjectReadOptions};
use kangentic_git_core::process::remote_git::{
    RemoteAnswer, RemoteGitResolver, RemoteGitResult, RemoteGitRunner, RemoteGitUnavailableError,
    RemoteLineCount, RemoteWorkingFile,
};
use kangentic_remote_link::protocol::messages::HostCommandRequest;
use kangentic_shared_domain::js::length;
use kangentic_shared_types::ProjectRemote;
use regex::Regex;

use crate::error::{HostError, Result};
use crate::files::host_transfer::{CommandAccessOf, HostCommandAccess, command};
use crate::files::script_answer::{
    ScriptFailure, from_base64, line_value, read_answer, says, whole_number,
};

mod scripts;
use scripts::{
    COUNT_SCRIPT, FILE_SCRIPT, FINGERPRINT_SCRIPT, OBJECT_SCRIPT, PULL_SCRIPT, RUN_SCRIPT,
};

const FIRST_CHUNK_BYTES: u64 = 96 * 1024;
const PULL_CHUNK_BYTES: u64 = 144 * 1024;
const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;
const RUN_TIMEOUT_MS: f64 = 60_000.0;
const PULL_TIMEOUT_MS: f64 = 30_000.0;
const FINGERPRINT_TIMEOUT_MS: f64 = 30_000.0;
const COUNT_BATCH: usize = 100;

fn unavailable(message: impl Into<String>) -> HostError {
    HostError::named(RemoteGitUnavailableError::NAME, message)
}

/// The same error, as the code that reads git knows it.
fn as_git_error(error: HostError) -> GitError {
    let cause = error.error.cause.map(|cause| Arc::new(*cause) as Cause);
    RemoteGitUnavailableError::new(error.error.message, cause).into()
}

fn as_strs(texts: &[String]) -> Vec<&str> {
    texts.iter().map(String::as_str).collect()
}

/// The git of one folder on a host.
#[derive(Clone)]
pub struct HostGit {
    pub access: Arc<dyn HostCommandAccess>,
    pub host_directory: String,
}

/// The value of a line that has to be a number. `what` finishes the sentence "The host did not say".
fn number(text: Option<&str>, what: &str) -> Result<u64> {
    text.and_then(whole_number)
        .ok_or_else(|| unavailable(format!("The host did not say {what}.")))
}

fn is_run_id(id: &str) -> bool {
    static RUN_ID: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new("^git-[0-9]+-[0-9]+$").ok());
    RUN_ID.as_ref().is_some_and(|pattern| pattern.is_match(id))
}

fn is_object_id(id: &str) -> bool {
    let is_digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    matches!(id.len(), 40 | 64) && id.bytes().all(is_digit)
}

impl HostGit {
    /// Runs a script in the folder. `what` finishes the sentence "The host could not".
    async fn ask(
        &self,
        script: &str,
        args: &[&str],
        timeout_ms: f64,
        what: &str,
    ) -> Result<Vec<String>> {
        let args = [&["-c", script, "kangentic-git"], args].concat();
        let request = HostCommandRequest {
            cwd: Some(self.host_directory.clone()),
            ..command("sh", &args, timeout_ms)
        };
        let result = self.access.run_command(request).await.map_err(|error| {
            if error.name() == RemoteGitUnavailableError::NAME {
                return error;
            }
            unavailable(error.message()).with_cause(error)
        })?;
        let answer = read_answer(result);
        let message = match answer.failure {
            None => return Ok(answer.lines),
            Some(ScriptFailure::NotRun(error)) => error,
            Some(ScriptFailure::TimedOut) => format!("Git on the host took too long to {what}."),
            Some(ScriptFailure::Said(failure)) => format!("The host could not {what}: {failure}"),
            Some(ScriptFailure::Exited { stderr, .. }) if !stderr.is_empty() => stderr,
            Some(ScriptFailure::Exited { code, .. }) => {
                format!("The host's shell exited with {code} while it tried to {what}.")
            }
        };
        Err(unavailable(message))
    }

    /// `git <args>`
    async fn git(&self, args: &[String], timeout: Option<Duration>) -> Result<RemoteGitResult> {
        let first = FIRST_CHUNK_BYTES.to_string();
        let args = [&[first.as_str()], as_strs(args).as_slice()].concat();
        let timeout_ms = timeout.map_or(RUN_TIMEOUT_MS, |timeout| timeout.as_secs_f64() * 1000.0);
        let lines = self.ask(RUN_SCRIPT, &args, timeout_ms, "run git").await?;
        let code = number(line_value(&lines, "code"), "how git ended")?;
        let stderr = from_base64(line_value(&lines, "err").unwrap_or_default());
        Ok(RemoteGitResult {
            code: i64::try_from(code).unwrap_or(i64::MAX),
            stdout: self.collect(&lines).await?,
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }

    /// A git object by a name such as `HEAD:src/a.ts`.
    async fn object(
        &self,
        object_name: &str,
        options: &GitObjectReadOptions,
    ) -> Result<GitObjectRead> {
        if object_name.contains(['\r', '\n']) {
            return Ok(GitObjectRead::Missing);
        }
        let (first, max) = (FIRST_CHUNK_BYTES.to_string(), options.max_bytes.to_string());
        let known = options.known_object_id.as_deref().unwrap_or_default();
        let args = [&first, object_name, &max, known];
        let what = "read a file from git";
        let lines = self.ask(OBJECT_SCRIPT, &args, RUN_TIMEOUT_MS, what).await?;
        if says(&lines, "missing") {
            return Ok(GitObjectRead::Missing);
        }
        let object_id = line_value(&lines, "oid").filter(|id| is_object_id(id));
        let object_id = object_id
            .ok_or_else(|| unavailable("The host did not name the object it read."))?
            .to_owned();
        if says(&lines, "unchanged") {
            return Ok(GitObjectRead::Unchanged { object_id });
        }
        if let Some(size) = line_value(&lines, "toobig") {
            let size = number(Some(size), "how large the file is")?;
            return Ok(GitObjectRead::TooLarge { object_id, size });
        }
        let bytes = self.collect(&lines).await?;
        Ok(GitObjectRead::Blob { object_id, bytes })
    }

    /// A file in the working tree. One that leads out of the folder is missing.
    async fn working_file(&self, relative_path: &str, max_bytes: u64) -> Result<RemoteWorkingFile> {
        let (first, max) = (FIRST_CHUNK_BYTES.to_string(), max_bytes.to_string());
        let args = [&first, relative_path, &max];
        let lines = self
            .ask(FILE_SCRIPT, &args, RUN_TIMEOUT_MS, "read a file")
            .await?;
        if says(&lines, "missing") {
            return Ok(RemoteWorkingFile::Missing);
        }
        let changed = number(line_value(&lines, "mtime"), "when the file changed")?;
        let mtime_ms = changed as f64 * 1000.0;
        if let Some(size) = line_value(&lines, "toobig") {
            let size = number(Some(size), "how large the file is")?;
            return Ok(RemoteWorkingFile::TooLarge { size, mtime_ms });
        }
        let bytes = self.collect(&lines).await?;
        Ok(RemoteWorkingFile::Bytes { bytes, mtime_ms })
    }

    /// A text that changes when the checkout may have.
    async fn state(&self) -> Result<String> {
        let what = "check for changes";
        let lines = self
            .ask(FINGERPRINT_SCRIPT, &[], FINGERPRINT_TIMEOUT_MS, what)
            .await?;
        line_value(&lines, "fp")
            .filter(|fingerprint| !fingerprint.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| unavailable("The host did not say whether the checkout changed."))
    }

    /// The lines of each file, in the order asked.
    async fn count(&self, relative_paths: &[String]) -> Result<Vec<RemoteLineCount>> {
        let mut counts = Vec::new();
        for batch in relative_paths.chunks(COUNT_BATCH) {
            let lines = self
                .ask(COUNT_SCRIPT, &as_strs(batch), RUN_TIMEOUT_MS, "count lines")
                .await?;
            let answers: Vec<_> = lines
                .iter()
                .filter_map(|line| line.strip_prefix("count:"))
                .collect();
            if answers.len() != batch.len() {
                return Err(unavailable(
                    "The host counted a different number of files than it was asked about.",
                ));
            }
            for (index, answer) in answers.into_iter().enumerate() {
                let mut parts = answer.split(':');
                if parts.next() != Some(&(index + 1).to_string()) {
                    return Err(unavailable(
                        "The host answered about a different file than it was asked about.",
                    ));
                }
                counts.push(RemoteLineCount {
                    insertions: number(parts.next(), "how many lines a file has")?,
                    binary: parts.next() == Some("1"),
                });
            }
        }
        Ok(counts)
    }

    /// The whole output, of which the lines hold the first piece.
    async fn collect(&self, lines: &[String]) -> Result<Vec<u8>> {
        let size = number(line_value(lines, "size"), "how much it printed")?;
        let head = from_base64(line_value(lines, "out").unwrap_or_default());
        if size <= FIRST_CHUNK_BYTES {
            if head.len() as u64 != size {
                return Err(unavailable("The host sent less than it said it printed."));
            }
            return Ok(head);
        }
        let id = line_value(lines, "id")
            .filter(|id| is_run_id(id))
            .ok_or_else(|| unavailable("The host did not name where it kept the output."))?;
        if size > MAX_OUTPUT_BYTES {
            // Reading nothing up to the end deletes the file on the host. When that fails, a later run does it.
            let _ = self.pull(id, size, 0, size).await;
            return Err(unavailable(format!(
                "The host's output was {size} bytes, more than Kangentic reads."
            )));
        }
        self.pull_rest(id, size, head).await
    }

    async fn pull(&self, id: &str, offset: u64, length: u64, size: u64) -> Result<Vec<String>> {
        let (offset, length, size) = (offset.to_string(), length.to_string(), size.to_string());
        let args = [id, &offset, &length, &size];
        self.ask(PULL_SCRIPT, &args, PULL_TIMEOUT_MS, "read the output")
            .await
    }

    async fn pull_rest(&self, id: &str, size: u64, mut output: Vec<u8>) -> Result<Vec<u8>> {
        let mut offset = output.len() as u64;
        if offset != FIRST_CHUNK_BYTES {
            return Err(unavailable(
                "The host sent a short first piece of its output.",
            ));
        }
        while offset < size {
            let length = PULL_CHUNK_BYTES.min(size - offset);
            let lines = self.pull(id, offset, length, size).await?;
            let piece = from_base64(line_value(&lines, "out").unwrap_or_default());
            if piece.len() as u64 != length {
                return Err(unavailable("The host sent a short piece of its output."));
            }
            output.extend(piece);
            offset += length;
        }
        Ok(output)
    }
}

impl RemoteGitRunner for HostGit {
    fn run<'a>(
        &'a self,
        args: &'a [String],
        timeout: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        Box::pin(async move { self.git(args, timeout).await.map_err(as_git_error) })
    }

    fn read_object<'a>(
        &'a self,
        object_name: &'a str,
        options: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        Box::pin(async move {
            self.object(object_name, options)
                .await
                .map_err(as_git_error)
        })
    }

    fn read_working_file<'a>(
        &'a self,
        relative_path: &'a str,
        max_bytes: u64,
    ) -> RemoteAnswer<'a, RemoteWorkingFile> {
        Box::pin(async move {
            let file = self.working_file(relative_path, max_bytes).await;
            file.map_err(as_git_error)
        })
    }

    fn count_untracked<'a>(
        &'a self,
        relative_paths: &'a [String],
    ) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        Box::pin(async move { self.count(relative_paths).await.map_err(as_git_error) })
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        Box::pin(async move { self.state().await.map_err(as_git_error) })
    }
}

/// The git of a folder when the projects could not be read, so nobody knows which computer it is on. The original
/// throws from the lookup, and here each call fails. It fails as a host that could not be asked, because git's
/// readers take any other error for a file that is not there.
struct UnknownPlace(GitError);

impl UnknownPlace {
    fn fails<T: Send + 'static>(&self) -> RemoteAnswer<'_, T> {
        Box::pin(std::future::ready(Err(self.0.clone())))
    }
}

impl RemoteGitRunner for UnknownPlace {
    fn run<'a>(
        &'a self,
        _: &'a [String],
        _: Option<Duration>,
    ) -> RemoteAnswer<'a, RemoteGitResult> {
        self.fails()
    }

    fn read_object<'a>(
        &'a self,
        _: &'a str,
        _: &'a GitObjectReadOptions,
    ) -> RemoteAnswer<'a, GitObjectRead> {
        self.fails()
    }

    fn read_working_file<'a>(&'a self, _: &'a str, _: u64) -> RemoteAnswer<'a, RemoteWorkingFile> {
        self.fails()
    }

    fn count_untracked<'a>(&'a self, _: &'a [String]) -> RemoteAnswer<'a, Vec<RemoteLineCount>> {
        self.fails()
    }

    fn fingerprint(&self) -> RemoteAnswer<'_, String> {
        self.fails()
    }
}

/// A project on a host, by its folder on this computer.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteProjectFolder {
    pub path: String,
    pub remote: ProjectRemote,
}

pub type ListRemoteProjects = Arc<dyn Fn() -> Result<Vec<RemoteProjectFolder>> + Send + Sync>;

/// `createRemoteGitResolver`: finds the git of a folder of this computer that stands in for one on a host.
#[derive(Clone)]
pub struct HostGitLookup {
    /// Every project on a host, hidden ones too.
    pub remote_projects: ListRemoteProjects,
    pub access: CommandAccessOf,
    pub platform: Platform,
}

impl HostGitLookup {
    /// What `Git::set_remote_git_resolver` takes.
    #[must_use]
    pub fn resolver(self) -> RemoteGitResolver {
        Arc::new(move |directory| match self.runner_for(directory) {
            Ok(found) => found.map(|git| Arc::new(git) as Arc<dyn RemoteGitRunner>),
            Err(error) => Some(Arc::new(UnknownPlace(as_git_error(error)))),
        })
    }

    /// `None` for a folder of a project on this computer.
    pub fn runner_for(&self, directory: &str) -> Result<Option<HostGit>> {
        let mut owner: Option<(Vec<SshRoot>, String)> = None;
        for RemoteProjectFolder { path, remote } in (self.remote_projects)()? {
            let is_longer = owner
                .as_ref()
                .is_none_or(|(roots, _)| length(&path) > length(&roots[0].local));
            let roots = vec![SshRoot {
                local: path,
                host: remote.path,
            }];
            if is_longer && is_under_local_root(directory, &roots, self.platform) {
                owner = Some((roots, remote.host_id));
            }
        }
        Ok(owner.map(|(roots, host_id)| HostGit {
            access: (self.access)(&host_id),
            host_directory: local_path_to_host(directory, &roots, self.platform),
        }))
    }
}

#[cfg(test)]
mod tests;
