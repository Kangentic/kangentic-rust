//! `windows-path-budget.ts`: telling a path that got too long for Windows from any other failure.

use std::error::Error;

use kangentic_agent_common::Platform;
use kangentic_shared_domain::js;

use crate::error::chain;

/// `WINDOWS_MAX_PATH`
pub const WINDOWS_MAX_PATH: usize = 260;

/// What the tools say, in small letters.
const PATH_LENGTH_ERROR_SIGNATURES: [&str; 5] = [
    "enametoolong",
    "filename or extension is too long",
    "filename too long",
    "filename longer than",
    "manifest 'build.ninja' still dirty after",
];

/// `isPathLengthError(error)`
#[must_use]
pub fn is_path_length_error(error: &(dyn Error + 'static)) -> bool {
    let messages: Vec<String> = chain(error).take(8).map(ToString::to_string).collect();
    let haystack = messages.join("\n").to_lowercase();
    PATH_LENGTH_ERROR_SIGNATURES
        .iter()
        .any(|signature| haystack.contains(signature))
}

/// `describeWorktreePathLengthCause(worktreePath, error)`
#[must_use]
pub fn describe_worktree_path_length_cause(
    worktree_path: &str,
    error: &(dyn Error + 'static),
    platform: Platform,
) -> Option<String> {
    if !platform.is_windows() || !is_path_length_error(error) {
        return None;
    }
    Some(format!(
        "A tool ran out of path inside {worktree_path} ({} characters of Windows' \
         {WINDOWS_MAX_PATH}-character limit are used before it starts). Moving the project to a shorter \
         location gives every tool inside it more room.",
        js::length(worktree_path)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn says_how_much_of_the_path_is_used() {
        for (fixture, platform) in [
            ("path-length-cause-win32", Platform::Windows),
            ("path-length-cause-linux", Platform::Linux),
        ] {
            for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
                let error = std::io::Error::other(case.argument::<String>(1));
                case.assert_returns(&describe_worktree_path_length_cause(
                    &case.argument::<String>(0),
                    &error,
                    platform,
                ));
            }
        }
    }
}
