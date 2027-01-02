//! `git-client.ts`: one git command to its end, and the answers of `status` and `diff` taken apart.

use std::borrow::Cow;
use std::error::Error;
use std::fmt;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::child_env::{Environment, child_process_env_over};
use kangentic_agent_common::utility_process::off_main_exec::{ExecError, ExecFailure, ExecOptions};
use kangentic_shared_domain::js;

use crate::error::{GitDirectoryMissingError, GitError, PlainError};
use crate::git::{Git, node_error};
use crate::history::git_quoted_path::unquote_git_stat_path;
use crate::process::git_command_error::{GitCommandError, lines};
use crate::process::git_detector::GitBinaryKind;
use crate::process::remote_git::RemoteGitRunner;
use crate::worktree::kangentic_worktree_path::is_kangentic_worktree;
use crate::worktree::worktree_errors::is_folder_gone_code;

/// `GIT_OUTPUT_MAX_BUFFER`, in bytes.
pub const GIT_OUTPUT_MAX_BUFFER: usize = 512 * 1024 * 1024;

/// `GitFileStatus`: one entry of `git status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitFileStatus {
    /// The file, by its new name.
    pub path: String,
    /// The letter for the index.
    pub index: char,
    /// The letter for the working tree.
    pub working_dir: char,
    /// The old name of one that was renamed.
    pub from: Option<String>,
}

/// `GitStatusSummary`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatusSummary {
    /// Every entry.
    pub files: Vec<GitFileStatus>,
    /// The files git does not track.
    pub not_added: Vec<String>,
}

/// `GitDiffTextFile` and `GitDiffBinaryFile`: one line of `git diff --stat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitDiffFile {
    /// A file with lines.
    Text {
        /// The file.
        file: String,
        /// How many lines changed.
        changes: u64,
        /// The plus signs of the graph, which git shortens for a big change.
        insertions: u64,
        /// The minus signs of it.
        deletions: u64,
    },
    /// A file without.
    Binary {
        /// The file.
        file: String,
        /// Its size before.
        before: u64,
        /// Its size after.
        after: u64,
    },
}

/// `GitDiffSummary`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitDiffSummary {
    /// How many files changed.
    pub changed: u64,
    /// The lines added in all of them.
    pub insertions: u64,
    /// The lines removed.
    pub deletions: u64,
    /// Each file.
    pub files: Vec<GitDiffFile>,
}

/// `GitNotOnPathError`: there is no git to start. The user's to fix.
#[derive(Debug, Clone)]
pub struct GitNotOnPathError {
    cause: Box<ExecFailure>,
}

impl GitNotOnPathError {
    /// `error.name`
    pub const NAME: &'static str = "GitNotOnPathError";
    /// `error.code`
    pub const CODE: &'static str = "ENOENT";
}

impl fmt::Display for GitNotOnPathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.cause, formatter)
    }
}

impl Error for GitNotOnPathError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&*self.cause)
    }
}

/// A git that did not run to its end, or could not start.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{error}")]
pub struct GitRunError {
    /// What the run failed with.
    pub error: ExecError,
    /// `error.gitBinary`: what the search path has, for one that could not start.
    pub git_binary: Option<GitBinaryKind>,
}

impl GitRunError {
    /// `error.code`, such as `ENOENT`.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        match &self.error {
            ExecError::Failed(failure) => failure.code.as_deref(),
            _ => None,
        }
    }

    /// `couldNotStart(failure)`, or `gitBinary` is set: the system did not start git. In a folder that is gone it was not
    /// asked to, and one with too much output ran.
    pub(crate) fn never_ran(&self) -> bool {
        let ExecError::Failed(failure) = &self.error else {
            return false;
        };
        let was_refused = match failure.code.as_deref() {
            None | Some("ENOENT" | "ERR_CHILD_PROCESS_STDIO_MAXBUFFER") => false,
            Some(_) => !failure.killed && failure.signal.is_none(),
        };
        was_refused || self.git_binary.is_some()
    }
}

impl Git {
    /// `worktreeGitEnvironment(directory)`: keeps git from looking above a worktree, where it would find the
    /// main checkout.
    fn worktree_environment(&self, directory: &str) -> Option<Environment> {
        let platform = self.platform();
        let resolved = platform.resolve(&[directory]);
        is_kangentic_worktree(&resolved).then(|| {
            let ceiling = platform.dirname(&resolved);
            child_process_env_over(
                &(self.parts().environment)(),
                [("GIT_CEILING_DIRECTORIES", Some(ceiling.as_str()))],
            )
        })
    }

    /// `runGitCommand(directory, args)`. A git that fails and says nothing counts as one that worked, as in
    /// the library the original had before.
    pub async fn run_git_command<Argument: AsRef<str>>(
        &self,
        directory: &str,
        args: &[Argument],
    ) -> Result<String, GitError> {
        let args: Vec<String> = args
            .iter()
            .map(|argument| argument.as_ref().to_owned())
            .collect();
        if let Some(remote) = self.remote_git_runner_for(directory) {
            return run_remote_git_command(&*remote, &args).await;
        }
        let options = ExecOptions {
            cwd: Some(directory.to_owned()),
            env: self.worktree_environment(directory),
            timeout: None,
            max_buffer: Some(GIT_OUTPUT_MAX_BUFFER),
            windows_hide: true,
        };
        let failure = match self
            .parts()
            .off_main
            .exec_file_async("git", &args, options)
            .await
        {
            Ok(output) => return Ok(output.stdout),
            Err(ExecError::Failed(failure)) => failure,
            Err(error) => {
                return Err(GitRunError {
                    error,
                    git_binary: None,
                }
                .into());
            }
        };
        if let Some(exit_code) = failure.exit_code {
            if failure.stderr.is_empty() {
                return Ok(failure.stdout);
            }
            let (stdout, stderr) = (failure.stdout.clone(), failure.stderr.clone());
            let cause = Some(std::sync::Arc::new(ExecError::Failed(failure)) as _);
            return Err(GitCommandError::new(stdout, stderr, exit_code, &args, cause).into());
        }
        if failure.code.is_none() && failure.signal.is_some() {
            return Ok(failure.stdout);
        }
        if failure.code.as_deref() == Some("ENOENT") {
            return Err(self.git_spawn_failure(failure, directory).await);
        }
        Err(GitRunError {
            error: ExecError::Failed(failure),
            git_binary: None,
        }
        .into())
    }

    /// `gitSpawnFailure(failure, directory)`: `ENOENT` is said of a missing folder and of a missing git alike.
    async fn git_spawn_failure(&self, failure: Box<ExecFailure>, directory: &str) -> GitError {
        let path = directory.to_owned();
        let looked = self
            .on_disk(move |files| {
                files
                    .stat(&path)
                    .map_err(|error| node_error(&error, "stat", &path))
            })
            .await;
        let folder_is_gone = looked.is_err_and(|error| is_folder_gone_code(error.code.as_deref()));
        let git_binary = if folder_is_gone {
            None
        } else {
            match self.git_binary_on_path().await {
                GitBinaryKind::Missing => return GitNotOnPathError { cause: failure }.into(),
                kind => Some(kind),
            }
        };
        GitRunError {
            error: ExecError::Failed(failure),
            git_binary,
        }
        .into()
    }

    /// `gitAt(directory)`. Fails at once when the folder is not there. The original looks at this computer's
    /// disk for a folder of another computer too, and so does this.
    pub async fn git_at(&self, directory: &str) -> Result<GitClient, GitDirectoryMissingError> {
        let path = directory.to_owned();
        let looked = self
            .on_disk(move |files| {
                files
                    .stat(&path)
                    .map_err(|error| node_error(&error, "stat", &path))
            })
            .await;
        match looked {
            Ok(stat) if stat.kind == kangentic_agent_common::files::EntryKind::Directory => {
                Ok(GitClient {
                    git: self.clone(),
                    directory: directory.to_owned(),
                })
            }
            Ok(_) => Err(GitDirectoryMissingError::default()),
            Err(cause) => Err(GitDirectoryMissingError { cause: Some(cause) }),
        }
    }
}

/// `bytes.toString('utf8')`, with no second copy of a text that is whole.
pub(crate) fn into_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// `runRemoteGitCommand(remote, args)`
pub async fn run_remote_git_command(
    remote: &dyn RemoteGitRunner,
    args: &[String],
) -> Result<String, GitError> {
    let result = remote.run(args, None).await?;
    let stdout = into_text(result.stdout);
    if result.code == 0 || result.stderr.is_empty() {
        return Ok(stdout);
    }
    Err(GitCommandError::new(stdout, result.stderr, result.code, args, None).into())
}

const DIFF_QUOTEPATH_ARGS: [&str; 2] = ["-c", "core.quotepath=false"];

static DIFF_FORMAT_FLAG: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new("^--(stat|numstat|name-only|name-status)(=|$)", ""));
static STAT_TEXT_LINE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(.+)\s+\|\s+(\d+)(\s+[+-]+)?$", ""));
static STAT_BINARY_LINE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(.+) \|\s+Bin ([0-9.]+) -> ([0-9.]+) ([a-z]+)", ""));
static STAT_TOTALS_LINE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"(\d+) files? changed\s*((?:, \d+ [^,]+){0,2})", ""));
static STAT_INSERTIONS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"(\d+) i", ""));
static STAT_DELETIONS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"(\d+) d", ""));
static RENAMED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(.+)\0(.+)$", ""));

/// `Number.parseInt(text, 10)` for a count, which has no sign and no space before it. `None` for `NaN`.
pub(crate) fn leading_number<Count: std::str::FromStr>(text: &str) -> Option<Count> {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().ok()
}

/// `Number.parseInt(source, 10)`, with 0 for what is no number.
fn as_number(source: Option<&str>) -> u64 {
    source.and_then(leading_number).unwrap_or(0)
}

/// The three groups of [`STAT_TEXT_LINE`], the first with spaces around it.
fn stat_text_line(line: &str) -> Option<(&str, &str, &str)> {
    // Read by hand, because the pattern tries every place in the line. Its last part has no bar in it.
    let read = || {
        let (file, after_bar) = line.rsplit_once('|')?;
        let (name, numbers) = (js::trim_end(file), js::trim_start(after_bar));
        let digits = numbers.bytes().take_while(u8::is_ascii_digit).count();
        let (changes, rest) = numbers.split_at(digits);
        let graph = js::trim_start(rest);
        let is_graph = graph.is_empty() && rest.is_empty()
            || graph.len() < rest.len()
                && !graph.is_empty()
                && graph.bytes().all(|sign| matches!(sign, b'+' | b'-'));
        let is_whole =
            !name.is_empty() && name.len() < file.len() && numbers.len() < after_bar.len();
        (is_whole && digits > 0 && is_graph).then_some((file, changes, graph))
    };
    let has_other_line_end = || line.contains(['\r', '\u{2028}', '\u{2029}']);
    if let Some(found) = read().filter(|_| !has_other_line_end()) {
        return Some(found);
    }
    let found = STAT_TEXT_LINE.captures(line)?;
    let group = |index| found.get(index).map_or("", |group| group.as_str());
    Some((group(1), group(2), group(3)))
}

/// `parseDiffStatSummary(output)`
#[must_use]
pub fn parse_diff_stat_summary(output: &str) -> GitDiffSummary {
    let mut summary = GitDiffSummary::default();
    for line in lines(output) {
        if let Some((file, changes, graph)) = stat_text_line(line) {
            let count = |sign| graph.bytes().filter(|byte| *byte == sign).count() as u64;
            summary.files.push(GitDiffFile::Text {
                file: unquote_git_stat_path(js::trim(file)),
                changes: as_number(Some(changes)),
                insertions: count(b'+'),
                deletions: count(b'-'),
            });
        } else if let Some(found) = STAT_BINARY_LINE.captures(line) {
            let group = |index| found.get(index).map(|group| group.as_str());
            summary.files.push(GitDiffFile::Binary {
                file: unquote_git_stat_path(js::trim(group(1).unwrap_or_default())),
                before: as_number(group(2)),
                after: as_number(group(3)),
            });
        } else if let Some(found) = STAT_TOTALS_LINE.captures(line) {
            let group = |index| found.get(index).map(|group| group.as_str());
            let totals = group(2).unwrap_or_default();
            summary.changed = as_number(group(1));
            summary.insertions = as_number(STAT_INSERTIONS.group(totals, 1));
            summary.deletions = as_number(STAT_DELETIONS.group(totals, 1));
        }
    }
    summary
}

/// `parseStatusSummary(output)`, of `git status --porcelain -b -u --null`. The original trims each entry, so
/// a file whose name ends in a space loses it.
#[must_use]
pub fn parse_status_summary(output: &str) -> GitStatusSummary {
    let mut summary = GitStatusSummary::default();
    let mut entries = output.split('\0');
    while let Some(entry) = entries.next() {
        let mut line = Cow::Borrowed(js::trim(entry));
        if line.is_empty() {
            continue;
        }
        if line.starts_with('R') {
            line = [&line, entries.next().unwrap_or_default()]
                .join("\0")
                .into();
        }
        let trimmed = js::trim(&line);
        let mut characters = trimmed.chars();
        let start = [characters.next(), characters.next(), characters.next()];
        // The original counts UTF-16 units, so a letter outside the first plane is two of them.
        let is_letter = |character: char| character.len_utf16() == 1;
        let (index, working_dir, path) = match start {
            [Some(pair), Some(' '), _] if !is_letter(pair) => {
                // Its two halves, which are no characters.
                let half = char::REPLACEMENT_CHARACTER;
                (half, half, &trimmed[pair.len_utf8() + 1..])
            }
            [Some(index), Some(working_dir), Some(' ')]
                if is_letter(index) && is_letter(working_dir) =>
            {
                (index, working_dir, characters.as_str())
            }
            [Some(working_dir), Some(' '), third] => {
                // The two letters started with a space, which the trim took.
                let after =
                    trimmed.len() - characters.as_str().len() - third.map_or(0, char::len_utf8);
                (' ', working_dir, &trimmed[after..])
            }
            _ => continue,
        };
        match (index, working_dir) {
            ('?', '?') => summary.not_added.push(path.to_owned()),
            ('#', '#') | ('!', '!') => continue,
            _ => {}
        }
        summary.files.push(file_status(path, index, working_dir));
    }
    summary
}

/// `toFileStatus(filePath, index, workingDirectory)`
fn file_status(path: &str, index: char, working_dir: char) -> GitFileStatus {
    let (path, from) = if index == 'R' || working_dir == 'R' {
        let names = RENAMED.captures(path);
        let name = |group| {
            names
                .as_ref()
                .and_then(|names| names.get(group))
                .map_or(path, |name| name.as_str())
        };
        (name(1), Some(name(2).to_owned()))
    } else {
        (path, None)
    };
    GitFileStatus {
        path: path.to_owned(),
        index,
        working_dir,
        from,
    }
}

/// `GitClient`: git in one folder.
#[derive(Clone)]
pub struct GitClient {
    git: Git,
    directory: String,
}

impl GitClient {
    /// `raw(commands)`
    pub async fn raw<Argument: AsRef<str>>(
        &self,
        commands: &[Argument],
    ) -> Result<String, GitError> {
        self.git.run_git_command(&self.directory, commands).await
    }

    async fn run<Argument: AsRef<str>>(
        &self,
        before: &[&str],
        options: &[Argument],
    ) -> Result<String, GitError> {
        let options = options.iter().map(AsRef::as_ref);
        let args: Vec<&str> = before.iter().copied().chain(options).collect();
        self.raw(&args).await
    }

    /// `revparse(options)`
    pub async fn revparse<Argument: AsRef<str>>(
        &self,
        options: &[Argument],
    ) -> Result<String, GitError> {
        let output = self.run(&["rev-parse"], options).await?;
        Ok(js::trim(&output).to_owned())
    }

    /// `status()`
    pub async fn status(&self) -> Result<GitStatusSummary, GitError> {
        let output = self
            .raw(&["status", "--porcelain", "-b", "-u", "--null"])
            .await?;
        Ok(parse_status_summary(&output))
    }

    /// `diff(options)`
    pub async fn diff<Argument: AsRef<str>>(
        &self,
        options: &[Argument],
    ) -> Result<String, GitError> {
        let [flag, setting] = DIFF_QUOTEPATH_ARGS;
        self.run(&[flag, setting, "diff"], options).await
    }

    /// `diffSummary(options)`
    pub async fn diff_summary<Argument: AsRef<str>>(
        &self,
        options: &[Argument],
    ) -> Result<GitDiffSummary, GitError> {
        if options
            .iter()
            .any(|option| DIFF_FORMAT_FLAG.is_match(option.as_ref()))
        {
            return Err(
                PlainError::new("diffSummary parses the default --stat format only").into(),
            );
        }
        let [flag, setting] = DIFF_QUOTEPATH_ARGS;
        let output = self
            .run(&[flag, setting, "diff", "--stat=4096"], options)
            .await?;
        Ok(parse_diff_stat_summary(&output))
    }

    /// `show(options)`
    pub async fn show<Argument: AsRef<str>>(
        &self,
        options: &[Argument],
    ) -> Result<String, GitError> {
        self.run(&["show"], options).await
    }

    /// `checkout(ref)`
    pub async fn checkout(&self, reference: &str) -> Result<String, GitError> {
        self.raw(&["checkout", reference]).await
    }

    /// `merge(options)`
    pub async fn merge<Argument: AsRef<str>>(
        &self,
        options: &[Argument],
    ) -> Result<String, GitError> {
        self.run(&["merge"], options).await
    }
}

/// The cases of `tests/unit/git-client.test.ts`, `git-client-worktree-env.test.ts` and
/// `git-spawn-failure.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::as_a;
    use crate::process::git_command_error::{GitFailureCause, git_failure_text};
    use crate::process::remote_git::RemoteGitResult;
    use crate::test_support::{
        FakeRemote, Repository, fake_git, fake_git_on, load_all, printed, real_git,
    };
    use crate::worktree::git_worktree_report::facts_of;
    use crate::worktree::worktree_errors::is_users_to_fix;
    use kangentic_agent_common::Platform;
    use kangentic_agent_common::utility_process::off_main_exec::ExecOutput;
    use kangentic_error_reporting::handled_error_copy::ErrorCode;
    use serde_json::{Value, json};

    fn stat_as_json(summary: &GitDiffSummary) -> Value {
        let files: Vec<Value> = summary
            .files
            .iter()
            .map(|file| match file {
                GitDiffFile::Text {
                    file,
                    changes,
                    insertions,
                    deletions,
                } => json!({
                    "file": file, "changes": changes, "insertions": insertions, "deletions": deletions,
                    "binary": false,
                }),
                GitDiffFile::Binary { file, before, after } => {
                    json!({ "file": file, "before": before, "after": after, "binary": true })
                }
            })
            .collect();
        json!({
            "changed": summary.changed, "insertions": summary.insertions, "deletions": summary.deletions,
            "files": files,
        })
    }

    #[test]
    fn takes_apart_what_diff_prints() {
        for case in load_all(&["diff-stat-summary", "random-stat"]) {
            case.assert_returns(&stat_as_json(&parse_diff_stat_summary(
                &case.argument::<String>(0),
            )));
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(10_000))]

        /// Read by hand, a line has the parts the pattern finds.
        #[test]
        fn reads_a_stat_line_as_the_pattern_does(
            parts in proptest::collection::vec(proptest::sample::select(&["a.rs", "é", "|", " | ", " ", "\t", "\r", "\u{2028}", "\u{a0}", "12", "0", "+", "-", "++--", "Bin"][..]), 0..9),
        ) {
            let line = parts.concat();
            let trimmed = |parts: Option<(&str, &str, &str)>| {
                parts.map(|(file, changes, graph)| [js::trim(file), changes, js::trim(graph)].map(str::to_owned))
            };
            let found = STAT_TEXT_LINE.captures(&line);
            let group = |index| found.as_ref()?.get(index).map(|group| group.as_str());
            let expected = found.as_ref().map(|_| (group(1).unwrap(), group(2).unwrap(), group(3).unwrap_or("")));
            proptest::prop_assert_eq!(trimmed(stat_text_line(&line)), trimmed(expected));
        }

        /// Git writes names as the bytes they are, and a pipe can break anywhere. No reader fails on that.
        #[test]
        fn any_bytes_are_read_as_something(bytes in proptest::collection::vec(
            proptest::prop_oneof![proptest::num::u8::ANY, proptest::sample::select(&b"\"\\\0\n\r\t |=>{}RMD?+-0123abcdef\x1f"[..])], 0..120,
        )) {
            let text = String::from_utf8_lossy(&bytes);
            let blamed = format!("{} 1 1\n{text}", "a".repeat(40));
            let _ = crate::history::blame::parse_blame_porcelain(&blamed);
            let _ = crate::history::git_quoted_path::unquote_git_path(&format!("\"{text}\""));
            let _ = crate::history::git_quoted_path::unquote_git_stat_path(&text);
            let _ = crate::history::git_object_reader::parse_object_header(&text);
            let _ = crate::process::git_version::parse_git_version(&text);
            let lines = 1 + bytes.iter().filter(|byte| **byte == b'\n').count();
            proptest::prop_assert!(crate::history::file_history::parse_file_history_log(&text).len() <= lines);
            proptest::prop_assert!(crate::history::commit_graph::parse_commit_graph_log(&text).len() <= lines);
            proptest::prop_assert!(parse_diff_stat_summary(&text).files.len() <= lines);
            let entries = 1 + bytes.iter().filter(|byte| **byte == 0).count();
            proptest::prop_assert!(parse_status_summary(&text).files.len() <= entries);
        }
    }

    #[test]
    fn takes_apart_what_status_prints() {
        for case in load_all(&["status-summary", "random-status"]) {
            let summary = parse_status_summary(&case.argument::<String>(0));
            let files: Vec<Value> = summary
                .files
                .iter()
                .map(|file| {
                    let mut entry = json!({
                        "path": file.path, "index": file.index, "working_dir": file.working_dir,
                    });
                    if let Some(from) = &file.from {
                        entry["from"] = json!(from);
                    }
                    entry
                })
                .collect();
            case.assert_returns(&json!({ "files": files, "not_added": summary.not_added }));
        }
    }

    fn failed(change: impl FnOnce(&mut ExecFailure)) -> Result<ExecOutput, ExecError> {
        let mut failure = ExecFailure {
            message: "Command failed: git".to_owned(),
            code: None,
            exit_code: None,
            killed: false,
            signal: None,
            stdout: String::new(),
            stderr: String::new(),
            cmd: None,
        };
        change(&mut failure);
        Err(ExecError::Failed(Box::new(failure)))
    }

    fn not_started(code: &str) -> Result<ExecOutput, ExecError> {
        failed(|failure| {
            failure.message = format!("spawn git {code}");
            failure.code = Some(code.to_owned());
        })
    }

    #[tokio::test]
    async fn runs_each_command_as_git_in_the_folder() {
        let fake = fake_git();
        for _ in 0..8 {
            fake.answer(printed("  abc123\n"));
        }
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path().to_str().unwrap();
        let client = fake.git.git_at(folder).await.unwrap();
        client
            .raw(&["worktree", "add", "-b", "feature", "wt"])
            .await
            .unwrap();
        assert_eq!(
            client.revparse(&["--abbrev-ref", "HEAD"]).await.unwrap(),
            "abc123"
        );
        client.status().await.unwrap();
        client.diff_summary(&["abc123"]).await.unwrap();
        client.diff(&["--name-status", "abc123"]).await.unwrap();
        client.show(&["HEAD:README.md"]).await.unwrap();
        client.checkout("feature").await.unwrap();
        client.merge(&["origin/main", "--ff-only"]).await.unwrap();
        assert_eq!(
            fake.lines(),
            [
                "git worktree add -b feature wt",
                "git rev-parse --abbrev-ref HEAD",
                "git status --porcelain -b -u --null",
                "git -c core.quotepath=false diff --stat=4096 abc123",
                "git -c core.quotepath=false diff --name-status abc123",
                "git show HEAD:README.md",
                "git checkout feature",
                "git merge origin/main --ff-only",
            ]
        );
        for request in fake.requests() {
            assert_eq!(request.options.cwd.as_deref(), Some(folder));
            assert_eq!(request.options.max_buffer, Some(GIT_OUTPUT_MAX_BUFFER));
            assert!(request.options.windows_hide && request.options.timeout.is_none());
        }
        for flag in ["--numstat", "--stat=100"] {
            let refused = client.diff_summary(&[flag, "HEAD"]).await.unwrap_err();
            assert_eq!(
                refused.to_string(),
                "diffSummary parses the default --stat format only"
            );
        }
        assert_eq!(fake.lines().len(), 8);
    }

    #[tokio::test]
    async fn tells_a_refusal_from_a_quiet_failure() {
        let fake = fake_git();
        fake.answer(failed(|failure| {
            failure.exit_code = Some(1);
            failure.stdout = "some".to_owned();
        }));
        fake.answer(failed(|failure| {
            failure.signal = Some("SIGTERM".to_owned());
            failure.stdout = "cut".to_owned();
        }));
        fake.answer(failed(|failure| {
            failure.exit_code = Some(128);
            failure.stdout = "Preparing\n".to_owned();
            failure.stderr = "fatal: not a git repository\n".to_owned();
        }));
        fake.answer(failed(|failure| {
            failure.message = "stdout maxBuffer length exceeded".to_owned();
            failure.code = Some("ERR_CHILD_PROCESS_STDIO_MAXBUFFER".to_owned());
            failure.signal = Some("SIGTERM".to_owned());
            failure.stdout = "cut".to_owned();
        }));
        fake.answer(Err(ExecError::HostExited("The host stopped".to_owned())));
        let args = ["rev-parse", "HEAD"];
        assert_eq!(fake.git.run_git_command("/p", &args).await.unwrap(), "some");
        assert_eq!(fake.git.run_git_command("/p", &args).await.unwrap(), "cut");
        let refused = fake.git.run_git_command("/p", &args).await.unwrap_err();
        assert_eq!(
            refused.to_string(),
            "Preparing\nfatal: not a git repository\n"
        );
        let refused = as_a::<GitCommandError>(&refused).unwrap();
        assert_eq!(
            (
                refused.exit_code,
                refused.git_cause,
                refused.git_subcommand.as_str()
            ),
            (128, GitFailureCause::NotARepository, "rev-parse")
        );
        assert_eq!(refused.source().unwrap().to_string(), "Command failed: git");
        let too_much = fake.git.run_git_command("/p", &args).await.unwrap_err();
        assert_eq!(too_much.to_string(), "stdout maxBuffer length exceeded");
        let lost = fake.git.run_git_command("/p", &args).await.unwrap_err();
        assert_eq!(lost.to_string(), "The host stopped");
        // Git may well have run, so nobody is told that it did not.
        assert_eq!(git_failure_text(&lost), None);
        assert_eq!(as_a::<GitRunError>(&lost).unwrap().code(), None);
    }

    #[tokio::test]
    async fn says_why_git_could_not_start() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("file"), "x").unwrap();
        let path = |name: &str| folder.path().join(name).to_str().unwrap().to_owned();
        let fake = fake_git_on(Platform::current());
        fake.put_on_path(&["/tools/git.cmd"]);

        // The folder is gone, so nobody asks for git.
        for gone in [path("gone"), path("file/inside")] {
            fake.answer(not_started("ENOENT"));
            let error = fake
                .git
                .run_git_command(&gone, &["status"])
                .await
                .unwrap_err();
            let error = as_a::<GitRunError>(&error).unwrap();
            assert_eq!((error.code(), error.git_binary), (Some("ENOENT"), None));
            assert_eq!(git_failure_text(error), None, "the folder is what is wrong");
        }
        fake.answer(not_started("EACCES"));
        let error = fake
            .git
            .run_git_command(&path(""), &["status"])
            .await
            .unwrap_err();
        assert_eq!(as_a::<GitRunError>(&error).unwrap().git_binary, None);
        assert_eq!(
            git_failure_text(&error).as_deref(),
            Some("spawn git EACCES")
        );
        assert_eq!(fake.look_ups(), 0);

        fake.answer(not_started("ENOENT"));
        let error = fake
            .git
            .run_git_command(&path(""), &["status"])
            .await
            .unwrap_err();
        assert_eq!(
            as_a::<GitRunError>(&error).unwrap().git_binary,
            Some(GitBinaryKind::ScriptShim)
        );
        assert!(!is_users_to_fix(&error));
        assert_eq!(
            git_failure_text(&error).as_deref(),
            Some("spawn git ENOENT")
        );

        fake.put_on_path(&[]);
        fake.answer(not_started("ENOENT"));
        let error = fake
            .git
            .run_git_command(&path(""), &["status"])
            .await
            .unwrap_err();
        assert!(as_a::<GitNotOnPathError>(&error).is_some() && is_users_to_fix(&error));
        assert_eq!(error.to_string(), "spawn git ENOENT");
        assert_eq!(
            git_failure_text(&error).as_deref(),
            Some("spawn git ENOENT")
        );
        let cause = as_a::<GitNotOnPathError>(&error).unwrap().source();
        let cause = cause.unwrap().downcast_ref::<ExecFailure>().unwrap();
        assert_eq!(cause.code.as_deref(), Some("ENOENT"));
        // What a report would say of it, if it were not the user's to fix.
        let facts = facts_of(&error);
        assert_eq!(facts.error.code, Some(ErrorCode::Text("ENOENT".to_owned())));
        assert_eq!(facts.error.name.as_deref(), Some("GitNotOnPathError"));
        assert_eq!(facts_of(cause).killed, Some(false));
    }

    #[tokio::test]
    async fn needs_a_folder_that_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("file");
        std::fs::write(&file, "x").unwrap();
        let fake = fake_git();
        let missing = fake
            .git
            .git_at(folder.path().join("missing").to_str().unwrap())
            .await;
        let missing = missing.err().unwrap();
        assert_eq!(
            missing.to_string(),
            "Cannot use simple-git on a directory that does not exist"
        );
        assert_eq!(missing.cause.unwrap().code.as_deref(), Some("ENOENT"));
        let not_a_folder = fake.git.git_at(file.to_str().unwrap()).await;
        assert!(not_a_folder.err().unwrap().cause.is_none());
    }

    #[tokio::test]
    async fn runs_on_the_other_computer_for_a_folder_there() {
        let fake = fake_git();
        let remote = FakeRemote::answering_for(&fake.git, "ssh:");
        for (code, stderr) in [(0, "note"), (1, ""), (128, "fatal: bad object x\n")] {
            remote.answer(RemoteGitResult {
                code,
                stdout: b"out".to_vec(),
                stderr: stderr.to_owned(),
            });
        }
        for _ in 0..2 {
            assert_eq!(
                fake.git.run_git_command("ssh:/p", &["log"]).await.unwrap(),
                "out"
            );
        }
        let refused = fake
            .git
            .run_git_command("ssh:/p", &["log", "x"])
            .await
            .unwrap_err();
        let refused = as_a::<GitCommandError>(&refused).unwrap();
        assert_eq!(refused.git_cause, GitFailureCause::MissingObject);
        assert_eq!(remote.asked(), ["log", "log", "log x"]);
        assert!(fake.lines().is_empty());
    }

    #[tokio::test]
    async fn looks_no_higher_than_a_worktree() {
        let fake = fake_git_on(Platform::Linux);
        fake.set_environment(&[
            ("A", "1"),
            ("CHROME_CRASHPAD_PIPE_NAME", "pipe"),
            ("GIT_CEILING_DIRECTORIES", "/old"),
        ]);
        for folder in [
            "/p/.kangentic/worktrees/24",
            "/p/.kangentic/worktrees/24/src",
            "/p",
        ] {
            fake.answer(printed(""));
            fake.git.run_git_command(folder, &["status"]).await.unwrap();
        }
        let ceilings: Vec<Option<String>> = fake
            .requests()
            .iter()
            .map(|request| {
                let env = request.options.env.as_ref().unwrap();
                env.get("GIT_CEILING_DIRECTORIES").cloned()
            })
            .collect();
        assert_eq!(ceilings[0].as_deref(), Some("/p/.kangentic/worktrees"));
        // These two get this process's own environment.
        let own = std::env::var("GIT_CEILING_DIRECTORIES").ok();
        assert_eq!(ceilings[1..], [own.clone(), own]);
        let first = &fake.requests()[0];
        assert_eq!(first.options.env.as_ref().unwrap().len(), 2);
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn reads_a_real_repository() {
        let repository = Repository::new();
        repository.write("kept.txt", b"one\ntwo\nthree\n");
        repository.write("renamed-from.txt", b"rename me\nplease\nnow\n");
        repository.write("deleted.txt", b"gone soon\n");
        repository.write("image.bin", &[0, 1, 2, 3, 0, 255]);
        repository.commit("base");
        repository.write("kept.txt", b"one\n2\nthree\nfour\nfive\n");
        repository.write("image.bin", &[0, 9, 9, 9, 0, 255, 7]);
        repository.git(&["mv", "renamed-from.txt", "renamed-to.txt"]);
        repository.git(&["rm", "-q", "deleted.txt"]);
        repository.commit("work");
        repository.write("kept.txt", b"one\n2\nthree\nfour\nfive\nsix\n");
        repository.write("folder with space/inner.txt", b"i\n");
        repository.write("caf\u{e9}.txt", b"u\n");
        repository.git(&["mv", "renamed-to.txt", "renamed-again.txt"]);

        let client = real_git().git_at(&repository.path()).await.unwrap();
        let status = client.status().await.unwrap();
        let entry = |path: &str, index, working_dir, from: Option<&str>| GitFileStatus {
            path: path.to_owned(),
            index,
            working_dir,
            from: from.map(str::to_owned),
        };
        assert_eq!(
            status.files,
            [
                entry("kept.txt", ' ', 'M', None),
                entry("renamed-again.txt", 'R', ' ', Some("renamed-to.txt")),
                entry("caf\u{e9}.txt", '?', '?', None),
                entry("folder with space/inner.txt", '?', '?', None),
            ]
        );
        assert_eq!(
            status.not_added,
            ["caf\u{e9}.txt", "folder with space/inner.txt"]
        );

        let diff = client.diff_summary(&["HEAD~1", "HEAD"]).await.unwrap();
        assert_eq!((diff.changed, diff.insertions, diff.deletions), (4, 3, 2));
        assert!(diff.files.contains(&GitDiffFile::Binary {
            file: "image.bin".to_owned(),
            before: 6,
            after: 7
        }));
        assert_eq!(
            client.revparse(&["--abbrev-ref", "HEAD"]).await.unwrap(),
            "main"
        );
        assert_eq!(
            client.show(&["HEAD~1:kept.txt"]).await.unwrap(),
            "one\ntwo\nthree\n"
        );
        assert_eq!(
            client
                .raw(&["config", "--get", "no.such.key"])
                .await
                .unwrap(),
            ""
        );
        let refused = client
            .raw(&["rev-parse", "--verify", "no-such-branch"])
            .await;
        assert!(refused.unwrap_err().to_string().starts_with("fatal"));
    }

    // runs-here: it starts only git, in a repository of its own.
    #[tokio::test]
    async fn never_reads_the_main_checkout_for_a_broken_worktree() {
        let repository = Repository::new();
        repository.write(".gitignore", b".kangentic/\n");
        repository.commit("base");
        repository.git(&[
            "worktree",
            "add",
            "-q",
            "-b",
            "task-branch",
            ".kangentic/worktrees/task-1",
        ]);
        let worktree = repository.at(".kangentic/worktrees/task-1");
        let client = real_git().git_at(&worktree).await.unwrap();
        let branch = ["--abbrev-ref", "HEAD"];
        assert_eq!(client.revparse(&branch).await.unwrap(), "task-branch");
        std::fs::remove_file(repository.at(".kangentic/worktrees/task-1/.git")).unwrap();
        let refused = client.revparse(&branch).await.unwrap_err();
        assert_eq!(
            as_a::<GitCommandError>(&refused).unwrap().git_cause,
            GitFailureCause::NotARepository
        );
    }
}
