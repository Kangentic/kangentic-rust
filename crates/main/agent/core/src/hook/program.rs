//! The hook program itself: what each script of the original does around its answer.
//!
//! `agent-hook <script> <arguments>`, where the arguments are the ones the script took. The CLI gives the hook
//! its input on stdin, and reads the answer from stdout.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;

use jiff::Timestamp;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::hooks::hook_utils::HookScript;
use kangentic_crash_reports::{Hook, ProgramName};
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::HookEvent;
use kangentic_remote_link::node_error::file_error;
use kangentic_run_guard::{RunGuard, TestBox};
use kangentic_shared_domain::js;

use super::background::background_shell_hint_reply;
use super::browser_policy::browser_policy_reply;
use super::design_edit::{MAX_DRAWING_UNITS, UNCHECKED_TEXT, design_edit_reply};
use super::event::{hook_reply_from, transform_hook_event};
use super::json::Json;
use super::plan_approval::plan_approval_answer;
use super::{MAX_INPUT_UNITS, is_longer_than, relay};

/// The exit code Claude Code and Droid both read as a refusal.
const BLOCKED: u8 = 2;

/// What a hook reaches outside its own process.
pub trait HookMachine {
    fn now(&self) -> Timestamp;
    fn environment(&self, name: &str) -> Option<String>;
    /// # Errors
    /// When the file cannot be read.
    fn read(&self, path: &str) -> io::Result<String>;
    /// # Errors
    /// When the file cannot be written.
    fn write(&self, path: &str, text: &str) -> io::Result<()>;
    /// Adds to the file in one write, so a reader never sees half of it.
    ///
    /// # Errors
    /// When the file cannot be written.
    fn append(&self, path: &str, text: &str) -> io::Result<()>;
    /// Prints the hook's answer.
    ///
    /// # Errors
    /// When nobody reads it any more.
    fn print(&self, answer: &str) -> io::Result<()>;
}

/// This computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemHookMachine;

impl HookMachine for SystemHookMachine {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn environment(&self, name: &str) -> Option<String> {
        if name.is_empty() {
            return None;
        }
        Some(std::env::var_os(name)?.to_string_lossy().into_owned())
    }

    fn read(&self, path: &str) -> io::Result<String> {
        Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
    }

    fn write(&self, path: &str, text: &str) -> io::Result<()> {
        std::fs::write(path, text)
    }

    fn append(&self, path: &str, text: &str) -> io::Result<()> {
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        file.write_all(text.as_bytes())
    }

    fn print(&self, answer: &str) -> io::Result<()> {
        let mut output = io::stdout().lock();
        output.write_all(answer.as_bytes())?;
        output.flush()
    }
}

/// Milliseconds since 1970, as `Date.now()` counts them.
fn milliseconds(time: Timestamp) -> f64 {
    time.as_millisecond() as f64
}

/// Reads the whole input. `None` is one with more than `limit` units, which is dropped as it arrives.
fn read_input(input: &mut impl Read, limit: Option<usize>) -> io::Result<Option<String>> {
    // No character takes more than three bytes for one unit, so more bytes than this are too many units.
    let most = limit.map_or(usize::MAX, |limit| limit.saturating_mul(3));
    let mut bytes = Vec::new();
    input
        .take(u64::try_from(most).unwrap_or(u64::MAX))
        .read_to_end(&mut bytes)?;
    if limit.is_some() && io::copy(input, &mut io::sink())? > 0 {
        return Ok(None);
    }
    let text = match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    };
    Ok(Some(text).filter(|text| limit.is_none_or(|limit| !is_longer_than(text, limit))))
}

/// `event-bridge.js <events file> <event type> [directives]`
fn report_event(machine: &impl HookMachine, arguments: &[String], input: &str) {
    let path = match arguments.first().map(String::as_str) {
        // One hook file can serve every session in a folder. Each session's start sets the variable, and a CLI
        // the user started by hand has none, so nothing is written for it.
        Some(path) => match path.strip_prefix("env:") {
            Some(name) => machine.environment(name).unwrap_or_default(),
            None => path.to_owned(),
        },
        None => String::new(),
    };
    let event_type = arguments
        .get(1)
        .map(String::as_str)
        .filter(|kind| !kind.is_empty());
    let event_type = event_type.unwrap_or("idle");
    let directives: Vec<&str> = arguments.iter().skip(2).map(String::as_str).collect();

    // The reply goes first, whatever happens to the file: the CLI waits for it.
    if let Some(reply) = hook_reply_from(&directives) {
        // A CLI that has closed the pipe wants no reply. The event is still to be written.
        let _ = machine.print(&reply);
    }
    if path.is_empty() {
        return;
    }
    let log_error = |message: &str| {
        // As in the original, a file with another name gets the errors itself.
        let log = path.strip_suffix("events.jsonl").map_or_else(
            || path.clone(),
            |folder| format!("{folder}events-bridge.error.log"),
        );
        let line = format!(
            "{} {event_type} {message}\n",
            js::to_iso_string(machine.now())
        );
        // There is nowhere left to say that the log failed.
        let _ = machine.append(&log, &line);
    };
    let call = HookEvent {
        event_type,
        directives,
        input,
        now_ms: milliseconds(machine.now()),
    };
    let lines = transform_hook_event(&call, &log_error);
    if lines.is_empty() {
        return;
    }
    if let Err(error) = machine.append(&path, &format!("{}\n", lines.join("\n"))) {
        log_error(&file_error(&error, "open", Some(&path)).message);
    }
}

/// `plan-approval-bridge.js <decision file> <events file> <spec>`
fn approve_plan(
    machine: &impl HookMachine,
    platform: Platform,
    arguments: &[String],
    input: &str,
) -> io::Result<()> {
    let argument = |index: usize| arguments.get(index).map_or("", String::as_str);
    let (decision_path, events_path, spec) = (argument(0), argument(1), argument(2));
    if decision_path.is_empty() || spec.is_empty() {
        return Ok(());
    }
    let read_decision = || {
        let text = machine.read(decision_path).unwrap_or_default();
        Json::parse(&text).unwrap_or(Json::Null)
    };
    let answered = plan_approval_answer(spec, input, read_decision, milliseconds(machine.now()));
    let approved = answered
        .map_err(|error| error.to_string())
        .and_then(|answer| {
            // The marker first. Without it the app would show "needs you" for a call the CLI runs, so a marker that
            // cannot be written leaves the prompt to the user.
            if let Some(answer) = &answer
                && !events_path.is_empty()
            {
                machine
                    .append(events_path, &format!("{}\n", answer.marker.stringify()))
                    .map_err(|error| file_error(&error, "open", Some(events_path)).message)?;
            }
            Ok(answer)
        });
    match approved {
        Ok(Some(answer)) => return machine.print(&answer.reply),
        Ok(None) => {}
        Err(message) => {
            let log = platform.join(&[
                &platform.dirname(decision_path),
                "plan-approval-bridge.error.log",
            ]);
            let line = format!("{} {message}\n", js::to_iso_string(machine.now()));
            // There is nowhere left to say that the log failed.
            let _ = machine.append(&log, &line);
        }
    }
    Ok(())
}

/// Runs one script on an input.
///
/// # Errors
/// When the input cannot be read, or the answer cannot be printed.
pub fn run_script(
    machine: &impl HookMachine,
    platform: Platform,
    script: HookScript,
    arguments: &[String],
    input: &mut impl Read,
) -> io::Result<()> {
    let limit = match script {
        HookScript::BackgroundShellHint | HookScript::BrowserPolicy => Some(MAX_INPUT_UNITS),
        HookScript::DesignEdit => Some(MAX_DRAWING_UNITS),
        _ => None,
    };
    let input = read_input(input, limit)?;
    let first = arguments.first().map_or("", String::as_str);
    let text = input.as_deref().unwrap_or_default();
    let reply = match script {
        HookScript::Event => {
            report_event(machine, arguments, text);
            None
        }
        HookScript::Status => {
            if !first.is_empty() {
                // The next status line writes it again.
                let _ = machine.write(first, text);
            }
            None
        }
        HookScript::PlanApproval => {
            approve_plan(machine, platform, arguments, text)?;
            None
        }
        HookScript::BackgroundShellHint => {
            input.and_then(|input| background_shell_hint_reply(first, &input))
        }
        HookScript::BrowserPolicy => {
            input.and_then(|input| browser_policy_reply(first, &input, |path| machine.read(path)))
        }
        HookScript::DesignEdit => design_edit_reply(first, input.as_deref()),
        HookScript::McpRelay => None,
    };
    if let Some(reply) = reply {
        machine.print(&reply)?;
    }
    Ok(())
}

/// Ends the program when a hook breaks. A Design agent's edit is refused then, since it was not checked. Any
/// other call goes on as it would without the hook.
fn on_panic(script: HookScript) {
    std::panic::set_hook(Box::new(move |panic| {
        // Only now, so that a hook that works does nothing for it.
        if let Some(hook) = failures() {
            hook.panicked(panic);
        }
        if script == HookScript::DesignEdit {
            // With nobody to read it only the text is lost. The exit code still says it.
            let _ = writeln!(io::stderr(), "{UNCHECKED_TEXT}");
            std::process::exit(i32::from(BLOCKED));
        }
        std::process::exit(0);
    }));
}

/// Where a panic is written down for the core, when it reports any. The terminals hand the folder down.
fn failures() -> Option<Hook> {
    let folder = std::env::var_os("KANGENTIC_DATA_DIR")?;
    let guard = RunGuard::new(Path::new(&folder)).ok()?;
    let is_test_box = || TestBox::here().is_ok();
    Hook::of_small_program(ProgramName::AgentHook, guard.data_dir(), is_test_box)
}

/// The program: its arguments without its own name, and its exit code.
#[must_use]
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> u8 {
    let mut arguments = arguments
        .into_iter()
        .map(|argument| argument.to_string_lossy().into_owned());
    let name = arguments.next().unwrap_or_default();
    if name == "--version" {
        // An update asks it before a version in the home folder of a Linux user counts as whole. Only the exit code is read.
        let _ = writeln!(io::stdout(), "{}", env!("CARGO_PKG_VERSION"));
        return 0;
    }
    let Some(script) = HookScript::ALL
        .iter()
        .copied()
        .find(|script| script.as_str() == name)
    else {
        // With nobody to read it only the text is lost. The exit code still says it.
        let _ = writeln!(io::stderr(), "agent-hook: unknown hook \"{name}\"");
        return 1;
    };
    on_panic(script);
    if script == HookScript::McpRelay {
        relay::run();
        return 0;
    }
    let arguments: Vec<String> = arguments.collect();
    let mut input = io::stdin().lock();
    match run_script(
        &SystemHookMachine,
        Platform::current(),
        script,
        &arguments,
        &mut input,
    ) {
        Ok(()) => 0,
        Err(_) if script == HookScript::DesignEdit => {
            // With nobody to read it only the text is lost. The exit code still says it.
            let _ = writeln!(io::stderr(), "{UNCHECKED_TEXT}");
            BLOCKED
        }
        Err(_) => 1,
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use kangentic_crash_reports::{Kind, Spool};

    use super::*;

    /// The app that runs asks this of every later release, so neither the word nor the answer can change.
    #[test]
    fn it_answers_to_its_version_and_refuses_a_hook_it_does_not_know() {
        assert_eq!(main(["--version".into()]), 0);
        assert_eq!(main(["no-hook".into()]), 1);
    }

    const PANICS: &str = "KANGENTIC_TEST_HOOK_PANICS";

    /// The other process of the test below. Alone it does nothing.
    #[test]
    #[ignore = "needs the VM"]
    fn panics_when_it_is_asked_to() {
        if std::env::var_os(PANICS).is_some() {
            TestBox::here().unwrap();
            on_panic(HookScript::Event);
            panic!("a title of the user");
        }
    }

    #[test]
    #[ignore = "needs the VM"]
    fn a_hook_that_breaks_lets_the_call_go_on_and_writes_down_where() {
        TestBox::here().unwrap();
        let folder = tempfile::tempdir().unwrap();
        for (reporting, expected) in [("0", 0), ("1", 1)] {
            let ended = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "hook::program::tests::panics_when_it_is_asked_to",
                ])
                .args(["--include-ignored", "--nocapture"])
                .env(PANICS, "1")
                .env("KANGENTIC_DATA_DIR", folder.path())
                .env("KANGENTIC_ERROR_REPORTING", reporting)
                .env(
                    "KANGENTIC_ERROR_REPORT_STAND_IN",
                    "http://key@127.0.0.1:9/1",
                )
                .output()
                .unwrap();
            assert_eq!(ended.status.code(), Some(0));
            let spool = Spool::in_data_folder(folder.path());
            assert_eq!(spool.folder().exists(), expected == 1);
            let kept = spool.waiting();
            assert_eq!(kept.len(), expected, "reporting is {reporting}");
            for kept in kept {
                assert_eq!(kept.record.program, ProgramName::AgentHook);
                let Kind::Panic {
                    place: Some(place), ..
                } = &kept.record.kind
                else {
                    panic!("{kept:?}");
                };
                assert_eq!(place.file, "crates/main/agent/core/src/hook/program.rs");
            }
        }
    }
}
