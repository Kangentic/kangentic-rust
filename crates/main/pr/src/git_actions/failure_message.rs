//! The text of `failure-delivery.ts`: what an agent reads about a commit, push or pull request that failed.

use kangentic_shared_domain::js;
use kangentic_shared_types::{GitActionStep, GitCreatePullRequestInput};

use super::prompt_text::{Keep, block, cut_text};

/// `MESSAGE_SLACK_CHARS`: what the sender may still put around the message.
pub(crate) const MESSAGE_SLACK_UNITS: usize = 200;
const ASKED_TEXT_MAX_UNITS: usize = 12_000;
const ASKED_TITLE_MAX_UNITS: usize = 1_000;

/// `AskedGitAction`: what the user asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum AskedGitAction {
    /// A commit.
    Commit {
        /// Its message.
        message: String,
        /// Whether only the staged files go in.
        staged_only: bool,
        /// Whether a push follows.
        push_after: bool,
        /// Where that goes.
        push_to: Option<String>,
    },
    /// A push.
    Push {
        /// Where it goes.
        push_to: Option<String>,
    },
    /// A pull of the pull request's newer commits.
    Pull {
        /// Where they come from.
        pull_from: Option<String>,
        /// The newest of them.
        head_sha: String,
    },
    /// A new pull request.
    CreatePullRequest {
        /// What it says.
        pull_request: GitCreatePullRequestInput,
        /// The branch it is for.
        head: String,
    },
}

/// `askedText(text, maxChars)`
fn asked_text(text: &str, max_units: usize) -> String {
    if js::length(text) > max_units {
        format!("{}\n[cut]", cut_text(text, max_units, Keep::Head))
    } else {
        text.to_owned()
    }
}

fn pull_request_parts(pull_request: &GitCreatePullRequestInput) -> Vec<String> {
    vec![
        block(
            "title",
            &asked_text(&pull_request.title, ASKED_TITLE_MAX_UNITS),
        ),
        block(
            "body",
            &asked_text(&pull_request.body, ASKED_TEXT_MAX_UNITS),
        ),
    ]
}

/// ` <word> <place>`, or nothing without a place.
fn to_place(word: &str, place: Option<&str>) -> String {
    let place = place.filter(|place| !place.is_empty());
    place
        .map(|place| format!(" {word} {place}"))
        .unwrap_or_default()
}

const fn as_draft(pull_request: &GitCreatePullRequestInput) -> &'static str {
    if pull_request.draft {
        " as a draft"
    } else {
        ""
    }
}

fn push_failed(push_to: Option<&str>, then: &str) -> String {
    let to = to_place("to", push_to);
    format!(
        "The user's push{to} from this checkout failed. Fix the cause, then push again.{then} Never force push."
    )
}

/// `leadAndParts(asked, failedStep)`
fn lead_and_parts(asked: &AskedGitAction, failed_step: GitActionStep) -> (String, Vec<String>) {
    match asked {
        AskedGitAction::Commit {
            message,
            staged_only,
            push_after,
            push_to,
        } if failed_step == GitActionStep::Commit => {
            let files = if *staged_only {
                "the files that are staged"
            } else {
                "every change"
            };
            let then = if *push_after {
                format!(" Then push{}.", to_place("to", push_to.as_deref()))
            } else {
                String::new()
            };
            let lead = format!(
                "The user's commit of {files} in this checkout failed. Fix the cause, then commit with exactly this message.{then} Never skip hooks and never force push."
            );
            (
                lead,
                vec![block(
                    "commit_message",
                    &asked_text(message, ASKED_TEXT_MAX_UNITS),
                )],
            )
        }
        AskedGitAction::CreatePullRequest { pull_request, head } => {
            let (base, draft) = (&pull_request.base_branch, as_draft(pull_request));
            let lead = if failed_step == GitActionStep::CreatePullRequest {
                format!(
                    "The user's pull request from {head} into {base} could not be created. Fix the cause, then create it{draft} with exactly this title and body."
                )
            } else {
                let then = format!(
                    " Then create the pull request into {base}{draft} with exactly this title and body."
                );
                push_failed(Some(head), &then)
            };
            (lead, pull_request_parts(pull_request))
        }
        AskedGitAction::Pull {
            pull_from,
            head_sha,
        } => {
            let from = to_place("from", pull_from.as_deref());
            let lead = format!(
                "The user pulled the pull request's newer commits{from} into this checkout, and git could not fast-forward to {head_sha}: this branch has commits the pull request does not. Bring the pull request's head in (rebase this branch onto it, or merge it), then push. Never force push."
            );
            (lead, Vec::new())
        }
        AskedGitAction::Commit { push_to, .. } | AskedGitAction::Push { push_to } => {
            (push_failed(push_to.as_deref(), ""), Vec::new())
        }
    }
}

/// `buildGitFailureMessage(asked, failure)`. `longest_message` is `MOVE_MESSAGE_MAX_CHARS`. The end of git's
/// output fills what room there is.
#[must_use]
pub fn build_git_failure_message(
    asked: &AskedGitAction,
    failed_step: GitActionStep,
    output: &str,
    longest_message: usize,
) -> String {
    let (lead, mut parts) = lead_and_parts(asked, failed_step);
    parts.insert(0, lead);
    let with_output = |output: &str| {
        let mut parts = parts.clone();
        parts.push(block("git_output", output));
        parts.join("\n\n")
    };
    let taken = MESSAGE_SLACK_UNITS + js::length(&with_output(""));
    let room = longest_message.saturating_sub(taken);
    with_output(cut_text(output, room, Keep::Tail))
}

#[cfg(test)]
mod tests {
    use kangentic_port_fixtures::load;
    use serde::Deserialize;
    use serde_json::Value;

    use super::*;

    #[derive(Deserialize)]
    struct Failure {
        step: GitActionStep,
        output: String,
    }

    fn asked_of(asked: &Value) -> AskedGitAction {
        let text = |name: &str| asked[name].as_str().map(str::to_owned);
        match asked["step"].as_str().unwrap() {
            "commit" => AskedGitAction::Commit {
                message: text("message").unwrap(),
                staged_only: asked["stagedOnly"] == true,
                push_after: asked["pushAfter"] == true,
                push_to: text("pushTo"),
            },
            "push" => AskedGitAction::Push {
                push_to: text("pushTo"),
            },
            "pull" => AskedGitAction::Pull {
                pull_from: text("pullFrom"),
                head_sha: text("headSha").unwrap(),
            },
            "create-pull-request" => AskedGitAction::CreatePullRequest {
                pull_request: serde_json::from_value(asked["pullRequest"].clone()).unwrap(),
                head: text("head").unwrap(),
            },
            other => panic!("{other}"),
        }
    }

    #[test]
    fn tells_an_agent_what_failed() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "git-failure-message") {
            let asked = asked_of(&case.argument(0));
            let failure: Failure = case.argument(1);
            let message = build_git_failure_message(&asked, failure.step, &failure.output, 20_000);
            case.assert_returns(&message);
        }
    }
}
