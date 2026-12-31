//! `git-command-error.ts`: why git refused, read from what it printed.

use std::error::Error;
use std::fmt;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

use crate::error::{Cause, as_a, chain, source_of};
use kangentic_shared_types::text_enum;

/// Patterns more than one list uses.
pub(crate) mod phrases {
    pub const NOT_A_REPOSITORY: &str = r"^(?:fatal: not a git repository\b|warning: Not a git repository\. Use --no-index\b|usage: git diff --no-index\b)";
    pub const REF_LOCK: &str = r"^fatal: cannot lock ref\b";
    pub const PERMISSION_DENIED: &str = r"^(?:fatal|error): .*: Permission denied$";
    pub const NO_SPACE: &str = "No space left on device";
    pub const SMUDGE_FILTER: &str = r"^fatal: .*: smudge filter .* failed$";
    pub const INVALID_PATH: &str = r"^(?:error|fatal): invalid path '";
}

text_enum! {
    /// `GitFailureCause`
    pub enum GitFailureCause {
        SmudgeFilter = "smudge_filter",
        InvalidPath = "invalid_path",
        UnknownRevision = "unknown_revision",
        MissingObject = "missing_object",
        BrokenRef = "broken_ref",
        NotARepository = "not_a_repository",
        BrokenGitfile = "broken_gitfile",
        NewerRepositoryFormat = "newer_repository_format",
        DubiousOwnership = "dubious_ownership",
        RefLock = "ref_lock",
        IndexLock = "index_lock",
        CorruptIndex = "corrupt_index",
        Permission = "permission",
        NoSpace = "no_space",
        LauncherFailed = "launcher_failed",
        Other = "other",
    }
}

/// `GIT_REFUSALS`: the first that matches wins.
static REFUSALS: LazyLock<Vec<(GitFailureCause, JsRegex)>> = LazyLock::new(|| {
    use GitFailureCause as Cause;
    [
        (Cause::SmudgeFilter, phrases::SMUDGE_FILTER),
        (Cause::InvalidPath, phrases::INVALID_PATH),
        (
            Cause::UnknownRevision,
            r"^fatal: (?:ambiguous argument '.*': unknown revision or path not in the working tree|invalid object name '|Not a valid (?:object|commit) name |Needed a single revision)",
        ),
        (Cause::MissingObject, r"^fatal: bad object "),
        (
            Cause::BrokenRef,
            r"^fatal: (?:malformed object at '|missing object [0-9a-f]+ for )",
        ),
        (Cause::NotARepository, phrases::NOT_A_REPOSITORY),
        (
            Cause::BrokenGitfile,
            r"^fatal: (?:invalid gitfile format|no path in gitfile|gitfile does not point to a valid repository): ",
        ),
        (
            Cause::NewerRepositoryFormat,
            r"^fatal: (?:unknown repository extensions? found:|Expected git repo version <= \d+, found \d+)",
        ),
        (
            Cause::DubiousOwnership,
            r"^fatal: detected dubious ownership in repository\b",
        ),
        (Cause::RefLock, phrases::REF_LOCK),
        (
            Cause::IndexLock,
            r"^fatal: Unable to create '.*index\.lock': File exists",
        ),
        (
            Cause::CorruptIndex,
            r"^fatal: .*index file (?:smaller than expected|corrupt)",
        ),
        (Cause::Permission, phrases::PERMISSION_DENIED),
        (Cause::NoSpace, phrases::NO_SPACE),
        (Cause::LauncherFailed, r"^error launching git:"),
    ]
    .map(|(cause, phrase)| (cause, JsRegex::new(phrase, "m")))
    .into()
});

/// `gitFailureCause(stderr)`
#[must_use]
pub fn git_failure_cause(stderr: &str) -> GitFailureCause {
    REFUSALS
        .iter()
        .find(|(_, phrase)| phrase.is_match(stderr))
        .map_or(GitFailureCause::Other, |(cause, _)| *cause)
}

text_enum! {
    /// `GitOsReason`: what the operating system told git.
    pub enum GitOsReason {
        FilenameTooLong = "filename_too_long",
        NoSuchFile = "no_such_file",
        NotADirectory = "not_a_directory",
        IsADirectory = "is_a_directory",
        FileExists = "file_exists",
        DirectoryNotEmpty = "directory_not_empty",
        InvalidArgument = "invalid_argument",
        ReadOnly = "read_only",
        Busy = "busy",
        TooManyOpenFiles = "too_many_open_files",
        IoError = "io_error",
        Other = "other",
    }
}

/// `OS_REASONS`, compared without case.
const OS_REASONS: &[(GitOsReason, &[&str])] = &[
    (
        GitOsReason::FilenameTooLong,
        &["Filename too long", "File name too long"],
    ),
    (GitOsReason::NoSuchFile, &["No such file or directory"]),
    (GitOsReason::NotADirectory, &["Not a directory"]),
    (GitOsReason::IsADirectory, &["Is a directory"]),
    (GitOsReason::FileExists, &["File exists"]),
    (GitOsReason::DirectoryNotEmpty, &["Directory not empty"]),
    (GitOsReason::InvalidArgument, &["Invalid argument"]),
    (GitOsReason::ReadOnly, &["Read-only file system"]),
    (
        GitOsReason::Busy,
        &[
            "Device or resource busy",
            "Resource busy",
            "Resource temporarily unavailable",
        ],
    ),
    (
        GitOsReason::TooManyOpenFiles,
        &["Too many open files", "Too many open files in system"],
    ),
    (GitOsReason::IoError, &["Input/output error", "I/O error"]),
];

/// `gitOsReason(stderr)`: an `error:` line says it before a `fatal:` one does.
#[must_use]
pub fn git_os_reason(stderr: &str) -> GitOsReason {
    ["error: ", "fatal: "]
        .iter()
        .flat_map(|prefix| lines(stderr).filter_map(move |line| line.strip_prefix(prefix)))
        .find_map(|line| {
            let tail = js::trim(line.rsplit_once(": ")?.1);
            OS_REASONS.iter().find(|(_, phrases)| {
                phrases
                    .iter()
                    .any(|phrase| phrase.eq_ignore_ascii_case(tail))
            })
        })
        .map_or(GitOsReason::Other, |(reason, _)| *reason)
}

/// `text.split(/\r?\n/)`
pub(crate) fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut parts = text.split('\n').peekable();
    std::iter::from_fn(move || {
        let part = parts.next()?;
        // Only a line that had an end can have had a `\r` before it.
        Some(if parts.peek().is_some() {
            part.strip_suffix('\r').unwrap_or(part)
        } else {
            part
        })
    })
}

text_enum! {
    /// `WorktreeLeft`: what a failed checkout left in the folder.
    pub enum WorktreeLeft {
        None = "none",
        Partial = "partial",
        Modified = "modified",
        Unknown = "unknown",
    }
}

/// `GIT_GLOBAL_VALUE_OPTIONS`: options before the subcommand that take the next argument.
pub const GIT_GLOBAL_VALUE_OPTIONS: [&str; 6] = [
    "-C",
    "-c",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--exec-path",
];

text_enum! {
    /// `GitSubcommand`
    pub enum GitSubcommand {
        Add = "add",
        Blame = "blame",
        Branch = "branch",
        CatFile = "cat-file",
        CheckIgnore = "check-ignore",
        Checkout = "checkout",
        Cherry = "cherry",
        Commit = "commit",
        Config = "config",
        Diff = "diff",
        Fetch = "fetch",
        ForEachRef = "for-each-ref",
        Log = "log",
        LsFiles = "ls-files",
        LsRemote = "ls-remote",
        Merge = "merge",
        MergeBase = "merge-base",
        Pull = "pull",
        Push = "push",
        Rebase = "rebase",
        Reflog = "reflog",
        Remote = "remote",
        Reset = "reset",
        Restore = "restore",
        RevList = "rev-list",
        RevParse = "rev-parse",
        Show = "show",
        ShowRef = "show-ref",
        Stash = "stash",
        Status = "status",
        Switch = "switch",
        SymbolicRef = "symbolic-ref",
        UpdateRef = "update-ref",
        Worktree = "worktree",
        Other = "other",
        Unknown = "unknown",
    }
}

/// `gitSubcommandOfArgs(args)`
#[must_use]
pub fn git_subcommand_of_args<Argument: AsRef<str>>(args: &[Argument]) -> GitSubcommand {
    let mut index = 0;
    while let Some(argument) = args.get(index).map(AsRef::as_ref) {
        if !argument.starts_with('-') {
            return GitSubcommand::ALL
                .iter()
                .find(|known| known.as_str() == argument && **known != GitSubcommand::Unknown)
                .copied()
                .unwrap_or(GitSubcommand::Other);
        }
        index += if GIT_GLOBAL_VALUE_OPTIONS.contains(&argument) {
            2
        } else {
            1
        };
    }
    GitSubcommand::Unknown
}

/// `GitCommandError`: git ran, printed an error and failed. Its message is all it printed.
#[derive(Debug, Clone)]
pub struct GitCommandError {
    /// Why, as a fixed word.
    pub git_cause: GitFailureCause,
    /// What the operating system told git, as a fixed word.
    pub os_reason: GitOsReason,
    /// The exit code.
    pub exit_code: i64,
    /// What git was asked for.
    pub git_subcommand: GitSubcommand,
    /// What it printed.
    pub stdout: String,
    /// What it printed as errors.
    pub stderr: String,
    /// What a failed checkout left, for the caller that looked.
    pub worktree_left: Option<WorktreeLeft>,
    cause: Option<Cause>,
}

impl GitCommandError {
    /// `error.name`
    pub const NAME: &'static str = "GitCommandError";

    /// `new GitCommandError({ stdout, stderr, exitCode, args }, { cause })`
    #[must_use]
    pub fn new<Argument: AsRef<str>>(
        stdout: impl Into<String>,
        stderr: impl Into<String>,
        exit_code: i64,
        args: &[Argument],
        cause: Option<Cause>,
    ) -> Self {
        let stderr = stderr.into();
        Self {
            git_cause: git_failure_cause(&stderr),
            os_reason: git_os_reason(&stderr),
            exit_code,
            git_subcommand: git_subcommand_of_args(args),
            stdout: stdout.into(),
            stderr,
            worktree_left: None,
            cause,
        }
    }
}

impl fmt::Display for GitCommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", self.stdout, self.stderr)
    }
}

impl Error for GitCommandError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        source_of(self.cause.as_ref())
    }
}

/// `dubiousOwnershipRefusalText(error)`: git's own words when it refuses a folder another user owns, from the
/// error or from what caused it.
#[must_use]
pub fn dubious_ownership_refusal_text<'error>(
    error: &'error (dyn Error + 'static),
) -> Option<&'error str> {
    chain(error)
        .take(2)
        .filter_map(as_a::<GitCommandError>)
        .find(|error| error.git_cause == GitFailureCause::DubiousOwnership)
        .map(|error| js::trim(&error.stderr))
}

/// `isNotARepositoryError(error)`
#[must_use]
pub fn is_not_a_repository_error(error: &(dyn Error + 'static)) -> bool {
    as_a::<GitCommandError>(error)
        .is_some_and(|error| error.git_cause == GitFailureCause::NotARepository)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    fn cases(fixture: &str) -> Vec<kangentic_port_fixtures::Case> {
        load(env!("CARGO_MANIFEST_DIR"), fixture)
    }

    #[test]
    fn names_why_git_refused() {
        for case in cases("git-failure-cause") {
            case.assert_returns(&git_failure_cause(&case.argument::<String>(0)));
        }
        for case in cases("git-os-reason") {
            case.assert_returns(&git_os_reason(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn names_what_git_was_asked_for() {
        for case in cases("git-subcommand") {
            let args = case.argument::<Option<Vec<String>>>(0).unwrap_or_default();
            case.assert_returns(&git_subcommand_of_args(&args));
        }
    }

    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Described {
        name: &'static str,
        message: String,
        git_cause: GitFailureCause,
        os_reason: GitOsReason,
        exit_code: i64,
        git_subcommand: GitSubcommand,
        stderr: String,
    }

    #[test]
    fn carries_the_same_facts() {
        for case in cases("git-command-error") {
            let args = case.argument::<Option<Vec<String>>>(3).unwrap_or_default();
            let error = GitCommandError::new(
                case.argument::<String>(0),
                case.argument::<String>(1),
                case.argument(2),
                &args,
                None,
            );
            case.assert_returns(&Described {
                name: GitCommandError::NAME,
                message: error.to_string(),
                git_cause: error.git_cause,
                os_reason: error.os_reason,
                exit_code: error.exit_code,
                git_subcommand: error.git_subcommand,
                stderr: error.stderr,
            });
        }
    }
}
