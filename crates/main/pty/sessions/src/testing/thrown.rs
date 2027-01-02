//! The errors of the recordings: `Thrown` of `recordings/launches.ts`.

use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_agent_common::agent::cli::npm_shim_target::{
    BatchShimArguments, BatchShimGiveUp, BatchShimGiveUpDetail, BatchShimLineCount,
    BatchShimPs1Refusal, BatchShimShape, BatchShimStarts, BatchShimTargetKind,
    BatchShimVariableName, BatchShimVariableShape, TargetPresence,
};
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_git_core::process::git_command_error::{GitCommandError, WorktreeLeft};
use kangentic_git_core::worktree::worktree_errors::{ScriptEnd, WorktreeSetupScriptError};
use kangentic_pty_host::request_errors::{ExecQueue, LateAnswer, LateOutcome, TimeoutFacts};
use kangentic_pty_lifecycle::spawn::agent_start_refused::{
    AgentStartRefusedError, BatchShimRefusedFor, StartRefusal,
};
use kangentic_pty_lifecycle::spawn::start_error::HostRequestCause;
use kangentic_remote_link::error::{RemoteError, YesNo};
use kangentic_remote_link::link::host_request_unanswered::{
    HostRequestLinkState, HostRequestWait, UnansweredReason,
};
use kangentic_shared_types::Number;
use serde::Deserialize;
use serde_json::Value;

use super::FakeMain;
use crate::reports::launch::{PreflightError, describe_timeout};

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Thrown {
    kind: Option<String>,
    name: Option<String>,
    message: Option<String>,
    code: Option<ErrorCode>,
    stack: Option<String>,
    cause: Option<Box<Thrown>>,
    agent_name: Option<String>,
    detail: Option<Detail>,
    refused_for: Option<String>,
    exit_code: Option<i64>,
    signal: Option<String>,
    timed_out: Option<bool>,
    args: Vec<String>,
    stderr: String,
    worktree_left: Option<String>,
    reason: Option<String>,
    wait: Option<Wait>,
    facts: Option<HostFacts>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    gave_up: BatchShimGiveUp,
    ps1: Option<BatchShimPs1Refusal>,
    shape: Option<BatchShimShape>,
    target: Option<TargetPresence>,
    target_kind: Option<BatchShimTargetKind>,
    variable: Option<BatchShimVariableShape>,
    variable_name: Option<BatchShimVariableName>,
    launcher_arguments: Option<BatchShimArguments>,
    launcher_starts: Option<BatchShimStarts>,
    launcher_lines: Option<BatchShimLineCount>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wait {
    method: String,
    waited_ms: f64,
    link_state: Option<String>,
    host_gap: Option<String>,
    host_took_request: Option<String>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct HostFacts {
    method: String,
    timer_late_ms: i64,
    exec_queue: Option<Queue>,
    held: Option<bool>,
    late: Option<(Late, u64)>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Queue {
    at_send: usize,
    at_timeout: usize,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Late {
    outcome: String,
    answered_after_ms: Option<i64>,
}

fn yes_no(word: &str) -> YesNo {
    YesNo::from(word == "yes")
}

impl Thrown {
    /// The error a recorded value stands for. A text was thrown as it is.
    pub fn error_of(value: Value, fake: &FakeMain) -> PreflightError {
        if let Value::String(message) = value {
            let error = CaughtError {
                message,
                ..CaughtError::default()
            };
            return caught(error, Facts::default(), None).into();
        }
        serde_json::from_value::<Self>(value).unwrap().made(fake)
    }

    fn made(&self, fake: &FakeMain) -> PreflightError {
        let message = self
            .message
            .clone()
            .unwrap_or_else(|| "it failed".to_owned());
        match self.kind.as_deref() {
            Some("abort") => Caught::named("AbortError", &message).into(),
            Some("cwd") => self.refused(StartRefusal::CwdMissing { cwd: message }),
            Some("too_long") => self.refused(StartRefusal::CommandTooLong),
            Some("shim") => self.refused(StartRefusal::BatchShimUnresolved {
                detail: self.detail.clone().unwrap().into(),
                refused_for: if self.refused_for.as_deref() == Some("cmd_operator") {
                    BatchShimRefusedFor::CmdOperator
                } else {
                    BatchShimRefusedFor::TooLong
                },
            }),
            Some("user") => {
                let facts = Facts {
                    is_user_configuration: true,
                    ..Facts::default()
                };
                caught(self.shape("UserConfigurationError", message), facts, None).into()
            }
            Some("script") => self.script(message),
            Some("git") => self.git(),
            Some("unanswered") => self.unanswered(message).into(),
            Some("timeout") => {
                let method = self.facts.as_ref().map_or("spawn", |facts| &facts.method);
                let message = format!("The pty host did not answer {method} in time");
                let facts = self.facts.as_ref();
                let described =
                    facts.map(|facts| describe_timeout(fake.main())(Arc::new(facts.made(fake))));
                PreflightError {
                    host_request: Some(HostRequestCause::Timeout(described)),
                    ..Caught::named("PtyHostTimeoutError", &message).into()
                }
            }
            Some("exited") => PreflightError {
                host_request: Some(HostRequestCause::Exited),
                ..Caught::named("PtyHostExitedError", "The pty host exited").into()
            },
            Some(kind) => panic!("{kind}"),
            None => self.plain(message, fake),
        }
    }

    fn shape(&self, name: &str, message: String) -> CaughtError {
        CaughtError {
            name: Some(self.name.clone().unwrap_or_else(|| name.to_owned())),
            message,
            code: self.code.clone(),
            stack: self.stack.clone(),
            ..CaughtError::default()
        }
    }

    /// An error with no class of its own, which can wrap one that has.
    fn plain(&self, message: String, fake: &FakeMain) -> PreflightError {
        let cause = self.cause.as_ref().map(|cause| cause.made(fake));
        let wrapped = cause.as_ref().map(|cause| cause.caught.clone());
        let error = PreflightError::from(caught(
            self.shape("Error", message.clone()),
            Facts::default(),
            wrapped,
        ));
        let Some(cause) = cause else { return error };
        PreflightError {
            remote: cause
                .remote
                .map(|cause| RemoteError::new(message).with_cause(cause)),
            host_request: cause.host_request,
            worktree_left: cause.worktree_left,
            ..error
        }
    }

    fn refused(&self, refusal: StartRefusal) -> PreflightError {
        AgentStartRefusedError {
            refusal,
            agent_name: self.agent_name.clone(),
        }
        .into()
    }

    fn script(&self, message: String) -> PreflightError {
        let end = ScriptEnd {
            code: self.code.clone(),
            exit_code: self.exit_code,
            signal: self.signal.clone(),
            timed_out: self.timed_out,
        };
        let error = WorktreeSetupScriptError::new(message.clone(), end, None);
        let facts = Facts {
            exit_code: error.end.exit_code.map(Number::from),
            signal: error.end.signal.clone(),
            timed_out: error.end.timed_out,
            plain_exit: error.plain_exit,
            ..Facts::default()
        };
        caught(
            self.shape(WorktreeSetupScriptError::NAME, message),
            facts,
            None,
        )
        .into()
    }

    fn git(&self) -> PreflightError {
        let error = GitCommandError::new(
            "",
            self.stderr.clone(),
            self.exit_code.unwrap_or(128),
            &self.args,
            None,
        );
        let facts = Facts {
            git_cause: Some(error.git_cause.as_str().to_owned()),
            os_reason: Some(error.os_reason.as_str().to_owned()),
            stderr_kind: Some(error.stderr_kind.as_str().to_owned()),
            git_subcommand: Some(error.git_subcommand.as_str().to_owned()),
            exit_code: Some(Number::from(error.exit_code)),
            ..Facts::default()
        };
        let left = self.worktree_left.as_deref().and_then(|word| {
            let all = [
                WorktreeLeft::None,
                WorktreeLeft::Partial,
                WorktreeLeft::Modified,
                WorktreeLeft::Unknown,
            ];
            all.into_iter().find(|left| left.as_str() == word)
        });
        PreflightError {
            worktree_left: left,
            ..caught(
                self.shape(GitCommandError::NAME, error.to_string()),
                facts,
                None,
            )
            .into()
        }
    }

    fn unanswered(&self, message: String) -> RemoteError {
        let reason = match self.reason.as_deref().unwrap() {
            "link_stopped" => UnansweredReason::LinkStopped,
            "link_down" => UnansweredReason::LinkDown,
            "no_answer" => UnansweredReason::NoAnswer,
            _ => UnansweredReason::ReplyLost,
        };
        RemoteError {
            wait: self.wait.as_ref().map(|wait| Box::new(wait.made())),
            ..RemoteError::named("HostRequestUnansweredError", message).with_code(reason.code())
        }
    }
}

impl Wait {
    fn made(&self) -> HostRequestWait {
        HostRequestWait {
            method: self.method.clone(),
            waited_ms: self.waited_ms,
            link_state: self
                .link_state
                .as_ref()
                .map(|_| HostRequestLinkState::Dropped),
            host_gap: self.host_gap.as_deref().map(yes_no),
            host_took_request: self.host_took_request.as_deref().map(yes_no),
        }
    }
}

impl HostFacts {
    /// What the terminal host's client noted. A late answer comes after its time.
    fn made(&self, fake: &FakeMain) -> TimeoutFacts {
        let held = self.held;
        TimeoutFacts {
            method: self.method.clone(),
            timer_late_ms: self.timer_late_ms,
            host_held: Arc::new(move || held),
            late_answer: self.late.clone().map(|(late, delay)| {
                let (send, sent) = tokio::sync::oneshot::channel();
                let outcomes = [
                    LateOutcome::Late,
                    LateOutcome::LateError,
                    LateOutcome::HostExited,
                    LateOutcome::None,
                ];
                let answer = LateAnswer {
                    outcome: outcomes
                        .into_iter()
                        .find(|outcome| outcome.as_str() == late.outcome)
                        .unwrap(),
                    answered_after_ms: late.answered_after_ms,
                };
                if delay == 0 {
                    send.send(answer).unwrap();
                } else {
                    fake.timers.after(Duration::from_millis(delay), move || {
                        send.send(answer).unwrap()
                    });
                }
                sent.map(Result::unwrap).boxed().shared()
            }),
            exec_queue: self.exec_queue.as_ref().map(|queue| ExecQueue {
                at_send: queue.at_send,
                at_timeout: queue.at_timeout,
            }),
        }
    }
}

impl From<Detail> for BatchShimGiveUpDetail {
    fn from(detail: Detail) -> Self {
        Self {
            gave_up: detail.gave_up,
            ps1: detail.ps1,
            shape: detail.shape,
            target: detail.target,
            target_kind: detail.target_kind,
            variable: detail.variable,
            variable_name: detail.variable_name,
            launcher_arguments: detail.launcher_arguments,
            launcher_starts: detail.launcher_starts,
            launcher_lines: detail.launcher_lines,
        }
    }
}

fn caught(error: CaughtError, facts: Facts, cause: Option<Caught>) -> Caught {
    Caught::new(Facts { error, ..facts }, cause)
}
