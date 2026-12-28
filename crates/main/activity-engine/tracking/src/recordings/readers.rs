//! The small readers of session events.

use std::collections::HashMap;

use crate::{
    CommandReader, ConversationSwitchGate, PlanModeTrail, PrCommandDetector, PushCommandDetector,
    StatusIdVerdict,
};
use kangentic_shared_types::SessionEvent;
use serde_json::{Value, json};

use super::{assert_scripts, json as answer, load};

/// Answers for the pull request adapters and the git code: the commands of the original's own tests, and
/// the recorded branches.
struct KnownCommands {
    branches: HashMap<String, Option<String>>,
}

impl KnownCommands {
    fn new() -> Self {
        let recorded = load("pushed-branch");
        let branches = recorded.iter().map(|case| {
            let command: String = case.argument(0);
            let branch = match command.as_str() {
                "git push origin feature/login" => Some("feature/login"),
                "git push -u origin other-branch" => Some("other-branch"),
                "git push origin HEAD:été-🙂" => Some("été-🙂"),
                long if long.starts_with("git push origin whole") => Some("whole"),
                long if long.ends_with(" origin edge") && long.encode_utf16().count() < 2000 => {
                    Some("edge")
                }
                _ => None,
            }
            .map(str::to_owned);
            case.assert_returns(&branch);
            (command, branch)
        });
        Self {
            branches: branches.collect(),
        }
    }
}

impl CommandReader for KnownCommands {
    fn opens_pull_request(&self, command: &str) -> bool {
        ["gh pr create", "az repos pr create", "glab mr create"]
            .iter()
            .any(|start| command.starts_with(start))
    }

    fn pushed_branch(&self, command: &str, possibly_truncated: bool) -> Option<String> {
        assert_eq!(
            possibly_truncated,
            command.encode_utf16().count() >= 2000,
            "{command}"
        );
        self.branches[command].clone()
    }

    fn hook_detail_cap(&self) -> usize {
        2000
    }
}

#[test]
fn conversation_switch_gate() {
    assert_scripts(
        "conversation-switch-gate",
        |gate: &mut ConversationSwitchGate, step| {
            let session = step.text(0);
            match step.method.as_str() {
                "confirm" => answer(gate.confirm(
                    &session,
                    &step.text(1),
                    step.argument::<Option<String>>(2).as_deref(),
                )),
                "admit" => match gate.admit(&session, &step.text(1), &step.argument(2)) {
                    StatusIdVerdict::Switch => json!("switch"),
                    StatusIdVerdict::Hold => json!("hold"),
                },
                "adopt" => {
                    gate.adopt(&session, &step.text(1));
                    Value::Null
                }
                "removeSession" => {
                    gate.remove_session(&session);
                    Value::Null
                }
                other => panic!("{other}"),
            }
        },
    );
}

#[test]
fn plan_mode_trail() {
    assert_scripts("plan-mode-trail", |trail: &mut PlanModeTrail, step| {
        let session = step.text(0);
        match step.method.as_str() {
            "note" => {
                trail.note(
                    &session,
                    &step.argument::<SessionEvent>(1),
                    step.argument(2),
                );
                Value::Null
            }
            "reportedPlanMode" => answer(trail.reported_plan_mode(&session)),
            "hadLeftPlanModeBy" => answer(trail.had_left_plan_mode_by(&session, step.argument(1))),
            "removeSession" => {
                trail.remove_session(&session);
                Value::Null
            }
            other => panic!("{other}"),
        }
    });
}

#[test]
fn push_command_detector() {
    let commands = KnownCommands::new();
    assert_scripts(
        "push-command-detector",
        |detector: &mut PushCommandDetector, step| {
            let session = step.text(0);
            match step.method.as_str() {
                "detect" => {
                    json!({ "pushedBranch": detector.detect(&session, &step.argument(1), &commands) })
                }
                "hasPending" => answer(detector.has_pending(&session)),
                "takePending" => answer(detector.take_pending(&session)),
                "removeSession" => {
                    detector.remove_session(&session);
                    Value::Null
                }
                other => panic!("{other}"),
            }
        },
    );
}

fn event(kind: &str, tool: &str, detail: Value) -> SessionEvent {
    let mut event = json!({ "ts": 0, "type": kind, "tool": tool });
    if !detail.is_null() {
        event["detail"] = detail;
    }
    serde_json::from_value(event).unwrap()
}

/// The cases of `tests/unit/pr-command-detector.test.ts`.
#[test]
fn pr_command_detector() {
    let commands = KnownCommands::new();
    let started = |tool: &str, command: &str| event("tool_start", tool, json!(command));
    let ended = || event("tool_end", "Bash", Value::Null);

    for command in [
        "gh pr create --fill",
        "az repos pr create --title \"fix\"",
        "glab mr create --fill --yes",
    ] {
        let mut detector = PrCommandDetector::default();
        assert!(!detector.has_pending("one"));
        assert!(!detector.detect("one", &started("Bash", command), &commands));
        assert!(detector.has_pending("one") && !detector.has_pending("two"));
        assert!(!detector.detect("two", &ended(), &commands));
        assert!(!detector.detect("one", &event("tool_end", "Read", Value::Null), &commands));
        assert!(detector.detect("one", &ended(), &commands));
        assert!(!detector.has_pending("one"));
        assert!(!detector.detect("one", &ended(), &commands));
    }

    let mut detector = PrCommandDetector::default();
    detector.detect("one", &started("Bash", "npm run typecheck"), &commands);
    detector.detect("one", &started("Bash", ""), &commands);
    detector.detect("one", &started("Read", "gh pr create"), &commands);
    assert!(!detector.has_pending("one"));
    detector.detect("one", &started("Bash", "gh pr create"), &commands);
    detector.clear_pending("one");
    assert!(!detector.has_pending("one"));
    detector.detect("one", &started("Bash", "gh pr create"), &commands);
    detector.remove_session("one");
    detector.remove_session("one");
    assert!(!detector.has_pending("one"));
}
