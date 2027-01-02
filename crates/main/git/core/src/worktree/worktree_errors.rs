//! `worktree-errors.ts`: why a worktree could not be made, and which of it is the user's to fix.

use std::error::Error;
use std::fmt;
use std::sync::{Arc, LazyLock};

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_error_reporting::handled_error_copy::ErrorCode;
use kangentic_error_reporting::user_configuration_error::is_user_configuration_error;

use crate::error::{Cause, GitDirectoryMissingError, as_a, chain, source_of};
use crate::process::git_client::GitNotOnPathError;
use crate::process::git_command_error::phrases;
use kangentic_shared_types::text_enum;

/// `PROJECT_FOLDER_MISSING_MESSAGE`
pub const PROJECT_FOLDER_MISSING_MESSAGE: &str =
    "The project folder is missing. It was moved, deleted, or is on a drive that is not connected.";

macro_rules! error_class {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $type:ty),* }, |$this:ident| $message:expr) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub struct $name {
            $($field: $type,)*
            cause: Option<Cause>,
        }

        impl $name {
            /// `error.name`
            pub const NAME: &'static str = stringify!($name);

            /// `new` of the original's class.
            #[must_use]
            pub fn new($($field: impl Into<$type>,)* cause: Option<Cause>) -> Self {
                Self { $($field: $field.into(),)* cause }
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                let $this = self;
                formatter.write_str($message)
            }
        }

        impl Error for $name {
            fn source(&self) -> Option<&(dyn Error + 'static)> {
                source_of(self.cause.as_ref())
            }
        }
    };
}

error_class! {
    /// The project's folder is gone. The user's to fix.
    ProjectFolderMissingError {}, |_this| PROJECT_FOLDER_MISSING_MESSAGE
}

error_class! {
    /// The repository is in a state git refuses to work in. The user's to fix.
    GitUserStateError { message: String }, |this| &this.message
}

error_class! {
    /// The files to copy into a worktree are too many or too big. The user's to fix.
    WorktreeCopyLimitError { message: String }, |this| &this.message
}

error_class! {
    /// A folder from before is in the way and could not be removed.
    StaleWorktreeDirectoryError { message: String }, |this| &this.message
}

/// `error instanceof UserConfigurationError`, this crate's classes included: the user can fix it, so nothing
/// reports it.
#[must_use]
pub fn is_users_to_fix(error: &(dyn Error + 'static)) -> bool {
    as_a::<ProjectFolderMissingError>(error).is_some()
        || as_a::<GitUserStateError>(error).is_some()
        || as_a::<WorktreeCopyLimitError>(error).is_some()
        || as_a::<GitNotOnPathError>(error).is_some()
        || is_user_configuration_error(crate::error::peel(error))
}

/// `isFolderGoneCode(code)`
#[must_use]
pub fn is_folder_gone_code(code: Option<&str>) -> bool {
    matches!(code, Some("ENOENT" | "ENOTDIR"))
}

/// `isFolderGoneError(error)`: git had no folder to run in, and not because the look at it was refused.
#[must_use]
pub fn is_folder_gone_error(error: &(dyn Error + 'static)) -> bool {
    as_a::<GitDirectoryMissingError>(error).is_some_and(|missing| {
        let code = missing
            .cause
            .as_ref()
            .and_then(|cause| cause.code.as_deref());
        code.is_none() || is_folder_gone_code(code)
    })
}

/// `projectFolderMissingOr(error)`
#[must_use]
pub fn project_folder_missing_or(error: Cause) -> Cause {
    if is_folder_gone_error(&*error) {
        Arc::new(ProjectFolderMissingError::new(Some(error)))
    } else {
        error
    }
}

/// How a script ended, as the error of its run tells it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScriptEnd {
    /// `error.code`
    pub code: Option<ErrorCode>,
    /// `error.exitCode`
    pub exit_code: Option<i64>,
    /// `error.signal`
    pub signal: Option<String>,
    /// `error.timedOut`
    pub timed_out: Option<bool>,
}

/// `WorktreeSetupScriptError`: the project's Post-Worktree Script failed.
#[derive(Debug, Clone)]
pub struct WorktreeSetupScriptError {
    message: String,
    /// How it ended.
    pub end: ScriptEnd,
    /// It ended by itself, with a code its author chose. That is the script's own failure, not the app's.
    pub plain_exit: bool,
    cause: Option<Cause>,
}

impl WorktreeSetupScriptError {
    /// `error.name`
    pub const NAME: &'static str = "WorktreeSetupScriptError";

    /// `new WorktreeSetupScriptError(message, { cause })`, with what the original reads off the cause.
    #[must_use]
    pub fn new(message: impl Into<String>, end: ScriptEnd, cause: Option<Cause>) -> Self {
        let plain_exit = end.exit_code.is_some_and(is_chosen_exit_code)
            && end.signal.is_none()
            && end.timed_out != Some(true)
            && !matches!(end.code, Some(ErrorCode::Text(_)));
        Self {
            message: message.into(),
            end,
            plain_exit,
            cause,
        }
    }
}

impl fmt::Display for WorktreeSetupScriptError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl Error for WorktreeSetupScriptError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        source_of(self.cause.as_ref())
    }
}

/// Windows ends a program that crashed with a code from `0xC0000000` on.
fn is_chosen_exit_code(exit_code: i64) -> bool {
    exit_code > 0 && !(0xC000_0000..=0xCFFF_FFFF).contains(&exit_code)
}

/// `isPlainSetupScriptExit(error)`: the error, or what caused it.
#[must_use]
pub fn is_plain_setup_script_exit(error: &(dyn Error + 'static)) -> bool {
    chain(error)
        .take(2)
        .filter_map(as_a::<WorktreeSetupScriptError>)
        .any(|error| error.plain_exit)
}

static BRANCH_IN_ANOTHER_WORKTREE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"is already (?:checked out|used by worktree) at\b", "i"));

/// `isRepositoryStateRefusal(message)`
#[must_use]
pub fn is_repository_state_refusal(message: &str) -> bool {
    BRANCH_IN_ANOTHER_WORKTREE.is_match(message)
}

text_enum! {
    /// `WorktreeFailureCause`
    pub enum WorktreeFailureCause {
        ProjectFolderMissing = "project_folder_missing",
        StaleDirectory = "stale_directory",
        SetupScript = "worktree_setup_script",
        SmudgeFilter = "worktree_smudge_filter",
        InvalidPath = "worktree_invalid_path",
        BranchCheckedOut = "worktree_branch_checked_out",
        BranchExists = "worktree_branch_exists",
        PathRegistered = "worktree_path_registered",
        /// The folder is gone and somebody locked its worktree, so no prune clears it.
        PathLocked = "worktree_path_locked",
        PathExists = "worktree_path_exists",
        InvalidReference = "worktree_invalid_reference",
        InvalidBranchName = "worktree_invalid_branch_name",
        RefLock = "worktree_ref_lock",
        NotARepository = "worktree_not_a_repository",
        XcodeLicense = "worktree_xcode_license",
        Permission = "worktree_permission",
        NoSpace = "worktree_no_space",
        Other = "worktree_other",
    }
}

/// `WORKTREE_REFUSALS`: the first that matches any message of the chain wins.
static WORKTREE_REFUSALS: LazyLock<Vec<(WorktreeFailureCause, JsRegex)>> = LazyLock::new(|| {
    use WorktreeFailureCause as Cause;
    let phrase = |cause, source| (cause, JsRegex::new(source, "m"));
    vec![
        phrase(Cause::SmudgeFilter, phrases::SMUDGE_FILTER),
        phrase(Cause::InvalidPath, phrases::INVALID_PATH),
        (Cause::BranchCheckedOut, BRANCH_IN_ANOTHER_WORKTREE.clone()),
        phrase(Cause::RefLock, phrases::REF_LOCK),
        phrase(
            Cause::PathRegistered,
            "is a missing but already registered worktree",
        ),
        phrase(Cause::PathLocked, "is a missing but locked worktree"),
        phrase(
            Cause::BranchExists,
            "^fatal: a branch named '.*' already exists",
        ),
        phrase(Cause::PathExists, "^fatal: '.*' already exists"),
        phrase(Cause::InvalidReference, "^fatal: invalid reference: "),
        phrase(
            Cause::InvalidBranchName,
            "^fatal: '.*' is not a valid branch name",
        ),
        phrase(Cause::NotARepository, phrases::NOT_A_REPOSITORY),
        phrase(Cause::XcodeLicense, phrases::XCODE_LICENSE),
        phrase(Cause::Permission, phrases::PERMISSION_DENIED),
        phrase(Cause::NoSpace, phrases::NO_SPACE),
    ]
});

const MAX_CAUSE_DEPTH: usize = 5;

/// `isProjectFolderMissing(error)`
#[must_use]
pub fn is_project_folder_missing(error: &(dyn Error + 'static)) -> bool {
    chain(error)
        .take(MAX_CAUSE_DEPTH)
        .any(|link| link.is::<ProjectFolderMissingError>())
}

/// `worktreeFailureCause(error)`
#[must_use]
pub fn worktree_failure_cause(error: &(dyn Error + 'static)) -> WorktreeFailureCause {
    if is_project_folder_missing(error) {
        return WorktreeFailureCause::ProjectFolderMissing;
    }
    if as_a::<StaleWorktreeDirectoryError>(error).is_some() {
        return WorktreeFailureCause::StaleDirectory;
    }
    if as_a::<WorktreeSetupScriptError>(error).is_some() {
        return WorktreeFailureCause::SetupScript;
    }
    let messages: Vec<String> = chain(error)
        .take(MAX_CAUSE_DEPTH)
        .map(ToString::to_string)
        .collect();
    WORKTREE_REFUSALS
        .iter()
        .find(|(_, phrase)| messages.iter().any(|message| phrase.is_match(message)))
        .map_or(WorktreeFailureCause::Other, |(cause, _)| *cause)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GitError;
    use crate::process::git_command_error::{
        GitCommandError, git_failure_text, is_not_a_repository_error, is_xcode_license_refusal,
    };
    use crate::worktree::windows_path_budget::is_path_length_error;
    use kangentic_agent_common::process::NodeError;
    use kangentic_port_fixtures::{Case, load};
    use kangentic_shared_types::Number;
    use serde_json::{Value, json};

    fn cases(fixture: &str) -> Vec<Case> {
        load(env!("CARGO_MANIFEST_DIR"), fixture)
    }

    error_class! {
        Plain { message: String }, |this| &this.message
    }

    /// The chain `buildChain` of the recording makes. Wrapped, an error of git's comes as a [`GitError`].
    fn build(links: &[Value], wrapped: bool) -> (&'static str, Cause) {
        let link = &links[0];
        let next = links.get(1);
        let cause = next.map(|_| build(&links[1..], wrapped).1);
        let text = |key: &str| link[key].as_str().unwrap_or_default().to_owned();
        let of = |link: &Value| ScriptEnd {
            code: match &link["code"] {
                Value::String(text) => Some(ErrorCode::Text(text.clone())),
                Value::Number(number) => number
                    .as_f64()
                    .map(|number| ErrorCode::Number(Number::new(number))),
                _ => None,
            },
            exit_code: link["exitCode"].as_i64(),
            signal: link["signal"].as_str().map(str::to_owned),
            timed_out: link["timedOut"].as_bool(),
        };
        let message = text("message");
        match link["kind"].as_str().unwrap() {
            "command" => {
                let error = GitCommandError::new::<&str>(text("stdout"), message, 128, &[], cause);
                let error: Cause = if wrapped {
                    Arc::new(GitError::from(error))
                } else {
                    Arc::new(error)
                };
                (GitCommandError::NAME, error)
            }
            "directory" => {
                let cause = next.map(|next| NodeError {
                    message: next["message"].as_str().unwrap().to_owned(),
                    code: next["code"].as_str().map(str::to_owned),
                });
                let error = GitDirectoryMissingError { cause };
                let error: Cause = if wrapped {
                    Arc::new(GitError::from(error))
                } else {
                    Arc::new(error)
                };
                (GitDirectoryMissingError::NAME, error)
            }
            "project" => (
                ProjectFolderMissingError::NAME,
                Arc::new(ProjectFolderMissingError::new(cause)),
            ),
            "stale" => (
                StaleWorktreeDirectoryError::NAME,
                Arc::new(StaleWorktreeDirectoryError::new(message, cause)),
            ),
            "setup" => {
                let end = next.map(of).unwrap_or_default();
                (
                    WorktreeSetupScriptError::NAME,
                    Arc::new(WorktreeSetupScriptError::new(message, end, cause)),
                )
            }
            "state" => (
                GitUserStateError::NAME,
                Arc::new(GitUserStateError::new(message, cause)),
            ),
            "limit" => (
                WorktreeCopyLimitError::NAME,
                Arc::new(WorktreeCopyLimitError::new(message, cause)),
            ),
            _ => (Plain::NAME, Arc::new(Plain::new(message, cause))),
        }
    }

    /// A plain `Error` of JavaScript's has that as its name.
    fn plain_name(name: &'static str) -> &'static str {
        if name == Plain::NAME { "Error" } else { name }
    }

    #[test]
    fn reads_a_chain_of_errors_the_same() {
        for case in cases("error-chains") {
            for wrapped in [false, true] {
                let (name, error) = build(&case.argument::<Vec<Value>>(0), wrapped);
                let link: &(dyn Error + 'static) = &*error;
                let gone = is_folder_gone_error(link);
                let converted = project_folder_missing_or(error.clone());
                let setup = link
                    .downcast_ref::<WorktreeSetupScriptError>()
                    .map(|setup| {
                        json!({
                            "code": setup.end.code.as_ref().map(|code| match code {
                                ErrorCode::Text(text) => json!(text),
                                ErrorCode::Number(number) => json!(number),
                            }),
                            "exitCode": setup.end.exit_code,
                            "signal": setup.end.signal,
                            "timedOut": setup.end.timed_out,
                            "plainExit": setup.plain_exit,
                        })
                    });
                case.assert_returns(&json!({
                    "name": plain_name(name),
                    "message": error.to_string(),
                    "notARepository": is_not_a_repository_error(link),
                    "folderGone": gone,
                    "convertedName": if gone { ProjectFolderMissingError::NAME } else { plain_name(name) },
                    "convertedMessage": converted.to_string(),
                    "projectFolderMissing": is_project_folder_missing(link),
                    "failureCause": worktree_failure_cause(link),
                    "plainSetupScriptExit": is_plain_setup_script_exit(link),
                    "pathLength": is_path_length_error(link),
                    "setup": setup,
                }));
            }
        }
    }

    #[test]
    fn gives_the_words_of_git_and_knows_the_license_of_xcode() {
        for case in cases("newer/shown-failures") {
            for wrapped in [false, true] {
                let (_, error) = build(&case.argument::<Vec<Value>>(0), wrapped);
                case.assert_returns(&json!({
                    "text": git_failure_text(&*error),
                    "isLicense": is_xcode_license_refusal(&*error),
                }));
            }
        }
    }

    #[test]
    fn names_what_the_user_can_fix() {
        let fixable = |error: &(dyn Error + 'static)| is_users_to_fix(error);
        assert!(fixable(&ProjectFolderMissingError::new(None)));
        assert!(fixable(&GitUserStateError::new("a", None)));
        assert!(fixable(&WorktreeCopyLimitError::new("a", None)));
        assert!(!fixable(&StaleWorktreeDirectoryError::new("a", None)));
        assert!(!fixable(&GitDirectoryMissingError::default()));
    }

    #[test]
    fn reads_what_git_refused() {
        for case in cases("repository-state-refusal") {
            case.assert_returns(&is_repository_state_refusal(&case.argument::<String>(0)));
        }
        for case in cases("worktree-refusal-causes") {
            let error = std::io::Error::other(case.argument::<String>(0));
            case.assert_returns(&worktree_failure_cause(&error));
        }
        for case in cases("folder-gone-code") {
            case.assert_returns(&is_folder_gone_code(
                case.argument::<Option<String>>(0).as_deref(),
            ));
        }
    }
}
