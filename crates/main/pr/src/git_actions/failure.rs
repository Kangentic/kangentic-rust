//! `failure.ts`: whether an agent can fix what git refused, or only the user can.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::GitActionStep;

use super::run_git_captured::{CapturedGitRun, Unfinished};
use crate::js_text;

/// How much of git's output a failure keeps, in UTF-16 units.
pub const FAILURE_OUTPUT_MAX_CHARS: usize = 12_000;

/// `GitActionFailure`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitActionFailure {
    /// An agent gets git's output, and fixes what it is about.
    Agent {
        /// What failed.
        step: GitActionStep,
        /// What git and its hooks printed.
        output: String,
    },
    /// The user reads why.
    User {
        /// What failed.
        step: GitActionStep,
        /// The reason.
        message: String,
    },
}

/// The sign-in, the network and the remote itself.
static PUSH_USER_PATTERNS: LazyLock<[JsRegex; 3]> = LazyLock::new(|| {
    [
        r"authentication failed|could not read Username|could not read Password|Permission denied \(|publickey|Invalid username or (password|token)|terminal prompts disabled|returned error: 40[13]|HTTP 40[13]|Permission to .+ denied",
        r"Could not resolve host|Failed to connect|Connection (refused|timed out|reset)|Network is unreachable|Could not read from remote repository|unable to access '",
        r"does not appear to be a git repository|No such remote|No configured push destination|repository not found",
    ]
    .map(|source| JsRegex::new(source, "i"))
});
static SETUP: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"Please tell me who you are|unable to auto-detect email address|empty ident name|index\.lock': File exists|Another git process seems to be running",
        "i",
    )
});
static HOOK: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"hook declined|pre-commit|pre-push|commit-msg|husky|lefthook",
        "i",
    )
});
static NOTHING_TO_COMMIT: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"nothing to commit|nothing added to commit|no changes added to commit",
        "i",
    )
});
static ADDRESS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\w+:\/\/\S+|\S+@\S+:\S+", ""));
static REASON: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^(fatal|error):\s*", "i"));

/// `failureLine(run)`: the line that says why, without the `fatal:` in front.
#[must_use]
pub fn failure_line(run: &CapturedGitRun) -> String {
    let printed = strip_ansi_control_codes(&format!("{}\n{}", run.stderr, run.stdout));
    let lines: Vec<&str> = printed
        .split('\n')
        .map(js::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let reason = lines
        .iter()
        .find(|line| REASON.is_match(line))
        .or(lines.last())
        .copied()
        .unwrap_or_default();
    js_text::head(&REASON.replace(reason, ""), 300)
}

/// `classifyGitRun(step, run, output)`
#[must_use]
pub fn classify_git_run(
    step: GitActionStep,
    run: &CapturedGitRun,
    output: String,
) -> GitActionFailure {
    let user = |message: String| GitActionFailure::User { step, message };
    match run.unfinished {
        Some(Unfinished::Timeout) => return user("Git did not finish".to_owned()),
        Some(Unfinished::Unavailable) => return user(run.stderr_or("The host did not answer")),
        None => {}
    }
    if step == GitActionStep::Commit && NOTHING_TO_COMMIT.is_match(&run.stdout) {
        return user("There is nothing to commit".to_owned());
    }
    if SETUP.is_match(&run.stderr) {
        return user(failure_line(run));
    }
    // A repository can be named after a hook, so its address says nothing.
    let without_addresses = ADDRESS.replace_all(&run.stderr, "");
    let is_from_hook = step == GitActionStep::Commit || HOOK.is_match(&without_addresses);
    if !is_from_hook
        && PUSH_USER_PATTERNS
            .iter()
            .any(|pattern| pattern.is_match(&run.stderr))
    {
        return user(failure_line(run));
    }
    GitActionFailure::Agent { step, output }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn classifies_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "classify-git-run") {
            let run = CapturedGitRun::recorded(&case.argument(1));
            let failure = match classify_git_run(case.argument(0), &run, "output".to_owned()) {
                GitActionFailure::Agent { step, output } => {
                    json!({ "for": "agent", "step": step, "output": output })
                }
                GitActionFailure::User { step, message } => {
                    json!({ "for": "user", "step": step, "message": message })
                }
            };
            case.assert_returns(&json!({ "failure": failure, "line": failure_line(&run) }));
        }
    }
}
