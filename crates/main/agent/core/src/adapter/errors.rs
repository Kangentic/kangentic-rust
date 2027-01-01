//! An agent's own errors, as the app reports and shows them.
//!
//! A report names an error's class and code, never its text. Each agent's crate has error types of its own, and
//! this says which class and code the original's error object has for each.

use std::convert::Infallible;
use std::fmt::Display;
use std::io;
use std::sync::Arc;

use kangentic_agent_antigravity::antigravity;
use kangentic_agent_antigravity::antigravity::print::PrintError;
use kangentic_agent_claude::claude::launch::claude_json_lock::ClaudeJsonLockError;
use kangentic_agent_claude_sessions::claude::adapter::EnsureTrustError;
use kangentic_agent_claude_sessions::claude::answers::{ClaudeRunError, OpenSessionError};
use kangentic_agent_claude_sessions::claude::command_builder::ClaudeCommandError;
use kangentic_agent_claude_sessions::claude::remote_trust::RemoteTrustError;
use kangentic_agent_claude_sessions::claude::trust_manager::ClaudeTrustError;
use kangentic_agent_codex::launch;
use kangentic_agent_common::agent::cli::cli_print::CliPrintError;
use kangentic_agent_common::agent::cli::cli_target::{CliRunError, HostCommandError};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::WslHookCopyError;
use kangentic_agent_common::agent::prompt::answer_run_directory::AnswerDirectoryError;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_copilot::copilot::CopilotCommandError;
use kangentic_agent_droid::adapter::HeadlessRunError;
use kangentic_agent_gemini::gemini::{GeminiCommandError, GeminiHooksError};
use kangentic_agent_grok::GrokCommandError;
use kangentic_agent_kilo::KiloCommandError;
use kangentic_agent_kimi::KimiMcpError;
use kangentic_agent_ollama::OllamaRunError;
use kangentic_agent_opencode::opencode::OpenCodeCommandError;
use kangentic_agent_qwen_code as qwen_code;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_error_reporting::refusal::RefusalError;
use kangentic_error_reporting::user_configuration_error::UserConfigurationError;
use kangentic_git_core::worktree::git_worktree_report;
use kangentic_remote_link::node_error::code_of;

/// An error of an agent's crate.
pub(super) trait Failure {
    #[track_caller]
    fn caught(&self) -> Caught;
}

/// An error of this class with only a message.
#[track_caller]
fn of_class(class: &str, error: &impl Display) -> Caught {
    Caught::named(class, &error.to_string())
}

#[track_caller]
fn with_code(error: &impl Display, code: Option<ErrorCode>) -> Caught {
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: error.to_string(),
        code,
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            ..Facts::default()
        },
        None,
    )
}

/// The code of the disk's error an error was made from.
fn disk_code(error: &dyn std::error::Error) -> Option<ErrorCode> {
    let source = error.source()?;
    let shared = || source.downcast_ref::<Arc<io::Error>>().map(AsRef::as_ref);
    let disk = source.downcast_ref::<io::Error>().or_else(shared)?;
    Some(ErrorCode::Text(code_of(disk)))
}

/// A refusal the user can do something about. It is shown, and never reported.
#[track_caller]
fn refusal(class: &str, error: &impl Display) -> Caught {
    let mut facts = of_class(class, error).facts().clone();
    facts.is_user_configuration = true;
    Caught::new(facts, None)
}

impl Failure for Infallible {
    fn caught(&self) -> Caught {
        match *self {}
    }
}

impl Failure for io::Error {
    fn caught(&self) -> Caught {
        with_code(self, Some(ErrorCode::Text(code_of(self))))
    }
}

impl Failure for NodeError {
    fn caught(&self) -> Caught {
        git_worktree_report::caught(self)
    }
}

impl Failure for HostCommandError {
    fn caught(&self) -> Caught {
        let exit_code = self.exit_code.map(|code| ErrorCode::Number(code.into()));
        let mut facts = with_code(self, self.code.clone().map(ErrorCode::Text).or(exit_code))
            .facts()
            .clone();
        facts.error.name = Some("HostCommandError".to_owned());
        facts.killed = Some(self.killed);
        Caught::new(facts, None)
    }
}

impl Failure for CliRunError {
    fn caught(&self) -> Caught {
        match self {
            Self::Exec(error) => git_worktree_report::caught(error),
            Self::Host(error) => error.caught(),
            Self::Unreached(error) => error.caught(),
            Self::NoConnection | Self::NotOnHost => of_class("Error", self),
        }
    }
}

impl Failure for AnswerDirectoryError {
    fn caught(&self) -> Caught {
        // It holds the disk's error, and shows it as its own.
        with_code(self, disk_code(self))
    }
}

impl Failure for ClaudeJsonLockError {
    fn caught(&self) -> Caught {
        of_class("ClaudeJsonLockError", self)
    }
}

impl Failure for ClaudeTrustError {
    fn caught(&self) -> Caught {
        match self {
            Self::Lock(error) => error.caught(),
            Self::Disk(error) => error.caught(),
            Self::Refused { source, .. } | Self::CutShort { source, .. } => Caught::new(
                of_class("Error", self).facts().clone(),
                Some(source.caught()),
            ),
        }
    }
}

impl Failure for ClaudeCommandError {
    fn caught(&self) -> Caught {
        match self {
            Self::SessionFolder { source, .. } => Caught::new(
                of_class("Error", self).facts().clone(),
                Some(source.caught()),
            ),
            Self::Disk(error) => error.caught(),
            Self::NotAList(_) => of_class("TypeError", self),
            Self::Hook(_) => of_class("Error", self),
        }
    }
}

impl Failure for KiloCommandError {
    fn caught(&self) -> Caught {
        refusal(UserConfigurationError::NAME, self)
    }
}

impl Failure for OpenCodeCommandError {
    fn caught(&self) -> Caught {
        match self {
            Self::VersionUnreadable { .. } => refusal(RefusalError::NAME, self),
            Self::NeedsServerFlag | Self::SessionNotCreated => of_class("Error", self),
        }
    }
}

impl Failure for GrokCommandError {
    fn caught(&self) -> Caught {
        with_code(self, disk_code(self))
    }
}

/// An enum that only passes on the errors of others: the variants that hold one of [`Failure`]'s, and the
/// variants that are a `TypeError` in the original. Every other one is a plain `Error`.
macro_rules! passes_on {
    ($($error:ty { $($passed:ident)* $(; TypeError: $($type_error:ident)*)? })+) => {
        $(impl Failure for $error {
            fn caught(&self) -> Caught {
                match self {
                    $(Self::$passed(error) => error.caught(),)*
                    $($(Self::$type_error { .. } => of_class("TypeError", self),)*)?
                    #[allow(unreachable_patterns)]
                    _ => of_class("Error", self),
                }
            }
        })+
    };
}

passes_on! {
    CliPrintError { PromptFile Target Failed }
    WslHookCopyError { Disk }
    HeadlessRunError { Run }
    RemoteTrustError { Host Disk }
    EnsureTrustError { Here OnHost }
    ClaudeRunError { Disk Run }
    OpenSessionError { Disk Start }
    OllamaRunError { Run }
    launch::AnswerError { Run }
    kangentic_agent_copilot::AnswerError { Directory Disk Run }
    CopilotCommandError { Disk }
    KimiMcpError { Disk HookCopy }
    GeminiCommandError { Disk Script Hooks }
    kangentic_agent_opencode::spawn::AgentRunError { Run Directory Tools }
    kangentic_agent_antigravity::spawn::AgentRunError { Run Print }
    PrintError { Scratch Target }
    antigravity::OpenAnswerError { Run }
    antigravity::CommandError { Transport Hooks }
    antigravity::hooks::HooksError { ; TypeError: Malformed }
    qwen_code::CommandError { Disk Script Hooks }
    qwen_code::hooks::HooksError { ; TypeError: Malformed }
    GeminiHooksError { ; TypeError: Malformed }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn denied() -> io::Error {
        io::ErrorKind::PermissionDenied.into()
    }

    /// An error that holds another one is reported as that one.
    #[test]
    fn an_error_that_passes_on_another_keeps_its_class_and_code() {
        let missing = NodeError {
            message: "spawn agent ENOENT".to_owned(),
            code: Some("ENOENT".to_owned()),
        };
        let held = || ClaudeJsonLockError::Held {
            lock_path: "/s/lock".to_owned(),
        };
        let code = |caught: &Caught| caught.error().code.clone();
        let no_program = Some(ErrorCode::Text("ENOENT".to_owned()));
        assert_eq!(code(&missing.caught()), no_program);
        assert_eq!(
            code(&CliPrintError::PromptFile(missing).caught()),
            no_program
        );
        assert_eq!(code(&CliPrintError::ChatEnded.caught()), None);
        assert_eq!(code(&CliRunError::NoConnection.caught()), None);

        let lock = ClaudeTrustError::Lock(held()).caught();
        assert_eq!(lock.error().name.as_deref(), Some("ClaudeJsonLockError"));
        let refused = ClaudeTrustError::Refused {
            path: "/s/trust".to_owned(),
            source: denied(),
        };
        let refused = refused.caught();
        assert_eq!(refused.error().name.as_deref(), Some("Error"));
        let cause = refused.cause().map(|cause| cause.error().code.clone());
        assert_eq!(cause, Some(Some(ErrorCode::Text("EACCES".to_owned()))));
    }

    /// The class and the code a report gets, and whether it is one at all.
    #[test]
    fn an_error_has_the_class_and_the_code_of_the_original() {
        let host = HostCommandError {
            message: "It failed.".to_owned(),
            stdout: String::new(),
            stderr: String::new(),
            code: None,
            exit_code: Some(7),
            killed: true,
        };
        let not_started = HostCommandError {
            code: Some("ENOENT".to_owned()),
            exit_code: None,
            ..host.clone()
        };
        let text = |code: &str| Some(ErrorCode::Text(code.to_owned()));
        let folder = ClaudeCommandError::SessionFolder {
            folder: "/s".to_owned(),
            source: denied(),
        };
        let unreadable = OpenCodeCommandError::VersionUnreadable {
            seen: String::new(),
        };
        let not_a_list = ClaudeCommandError::NotAList("allow".to_owned());
        let cases: [(Caught, &str, Option<ErrorCode>, bool); 8] = [
            (denied().caught(), "Error", text("EACCES"), false),
            (
                ClaudeCommandError::Disk(denied()).caught(),
                "Error",
                text("EACCES"),
                false,
            ),
            (folder.caught(), "Error", None, false),
            (not_a_list.caught(), "TypeError", None, false),
            (unreadable.caught(), "RefusalError", None, true),
            (
                OpenCodeCommandError::NeedsServerFlag.caught(),
                "Error",
                None,
                false,
            ),
            (
                host.caught(),
                "HostCommandError",
                Some(ErrorCode::Number(7.into())),
                false,
            ),
            (
                not_started.caught(),
                "HostCommandError",
                text("ENOENT"),
                false,
            ),
        ];
        for (caught, name, code, is_refusal) in cases {
            let error = caught.error();
            let message = &error.message;
            assert_eq!(error.name.as_deref(), Some(name), "{message}");
            assert_eq!(error.code, code, "{message}");
            assert_eq!(
                caught.facts().is_user_configuration,
                is_refusal,
                "{message}"
            );
        }
        assert_eq!(host.caught().facts().killed, Some(true));
        let cause = folder
            .caught()
            .cause()
            .map(|cause| cause.error().code.clone());
        assert_eq!(cause, Some(text("EACCES")));
    }

    /// Each way a run on another computer or from the disk fails has a class of its own in a report.
    #[test]
    fn an_error_of_a_run_is_reported_under_its_class() {
        use kangentic_agent_common::agent::hooks::hook_utils::HookCommandError;
        use kangentic_agent_common::utility_process::off_main_exec::ExecError;

        let late = ExecError::HostTimeout {
            method: "exec".to_owned(),
        };
        let unreached = NodeError {
            message: "read ECONNRESET".to_owned(),
            code: Some("ECONNRESET".to_owned()),
        };
        let host = HostCommandError {
            message: "It failed.".to_owned(),
            stdout: String::new(),
            stderr: String::new(),
            code: None,
            exit_code: Some(1),
            killed: false,
        };
        let quote = ClaudeCommandError::Hook(HookCommandError::NotBare("a b".to_owned()));
        let malformed = antigravity::hooks::HooksError::Malformed("mine".to_owned());
        let kilo = KiloCommandError("No server.".to_owned());
        let cases: [(Caught, &str, bool); 9] = [
            (
                CliRunError::Exec(late).caught(),
                "PtyHostTimeoutError",
                false,
            ),
            (
                CliRunError::Host(Box::new(host)).caught(),
                "HostCommandError",
                false,
            ),
            (CliRunError::Unreached(unreached).caught(), "Error", false),
            (
                AnswerDirectoryError::from(denied()).caught(),
                "Error",
                false,
            ),
            (GrokCommandError::from(denied()).caught(), "Error", false),
            (ClaudeTrustError::Disk(denied()).caught(), "Error", false),
            (quote.caught(), "Error", false),
            (malformed.caught(), "TypeError", false),
            (kilo.caught(), "UserConfigurationError", true),
        ];
        for (caught, name, is_refusal) in cases {
            let error = caught.error();
            let message = &error.message;
            assert!(!message.is_empty(), "{name}");
            assert_eq!(error.name.as_deref(), Some(name), "{message}");
            assert_eq!(
                caught.facts().is_user_configuration,
                is_refusal,
                "{message}"
            );
        }
        for disk in [
            ClaudeTrustError::Disk(denied()).caught(),
            AnswerDirectoryError::from(denied()).caught(),
            GrokCommandError::from(denied()).caught(),
        ] {
            let code = Some(ErrorCode::Text("EACCES".to_owned()));
            assert_eq!(disk.error().code, code, "{}", disk.error().message);
        }
    }
}
