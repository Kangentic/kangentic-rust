//! Runs one program on the host through the user's own shell, so it sees the `PATH` their terminal has.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_shared_domain::js::{self, length};
use kangentic_shared_domain::utils::{is_fish_shell, is_nushell_shell};
use kangentic_shared_types::Number;
use tokio::time::{Instant, sleep_until};

use super::host_files::{HostFiles, on_disk};
use crate::host_path::base_name;
use crate::process::{
    ProgramEvent, ProgramInput, ProgramStart, ProgramStarter, ProgramWriter, RunningProgram,
    StopMode,
};
use crate::protocol::messages::{HostCommandRequest, HostCommandResult, host_command_reply_of};
use crate::text::TextPieces;
use crate::timer_delay;

const BEGIN_MARKER_LINE: &str = "__KANGENTIC_BEGIN__\n";
const END_MARKER_START: &str = "__KANGENTIC_END__ ";
/// Counted as JavaScript counts a text's length.
const MAX_OUTPUT_UNITS: usize = 8 * 1024 * 1024;
/// How long the output of a program that ended may stay open. Something it left running can hold it.
const PIPE_DRAIN_GRACE: Duration = Duration::from_millis(2000);

/// Prints a marker, runs its arguments, then prints the status. So what a startup file prints is told apart
/// from the program's own output.
const SCRIPT: &str = r#"printf '%s\n' __KANGENTIC_BEGIN__; "$0" "$@"; kangentic_status=$?; printf '\n%s %s\n' __KANGENTIC_END__ "$kangentic_status""#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCommandPlan {
    pub file: String,
    pub args: Vec<String>,
}

/// How to run a program through a shell. The program and its arguments are never part of the script.
#[must_use]
pub fn plan_host_command(shell_path: &str, file: &str, args: &[String]) -> HostCommandPlan {
    let name = base_name(shell_path).to_lowercase();
    let speaks_posix = !is_fish_shell(&name) && !is_nushell_shell(&name);
    let (shell, option) = match name.as_str() {
        "bash" | "zsh" | "ksh" if speaks_posix => (shell_path, "-ilc"),
        // dash rejects -i with -c in some builds.
        "sh" | "dash" | "ash" if speaks_posix => (shell_path, "-lc"),
        _ => ("/bin/sh", "-lc"),
    };
    let args = [option, SCRIPT, file]
        .into_iter()
        .map(str::to_owned)
        .chain(args.iter().cloned())
        .collect();
    HostCommandPlan {
        file: shell.to_owned(),
        args,
    }
}

/// What the program printed, and its exit status when the closing marker came.
#[must_use]
pub fn read_bracketed_output(raw: &str) -> (&str, Option<i64>) {
    let Some(begin) = raw.find(BEGIN_MARKER_LINE) else {
        return ("", None);
    };
    let after_begin = begin + BEGIN_MARKER_LINE.len();
    let end = raw
        .rfind(&format!("\n{END_MARKER_START}"))
        .filter(|end| end + 1 >= after_begin);
    let Some(end) = end else {
        return (&raw[after_begin..], None);
    };
    let status = js::trim(
        raw[end + 1 + END_MARKER_START.len()..]
            .split('\n')
            .next()
            .unwrap_or_default(),
    );
    let digits = status.strip_prefix('-').unwrap_or(status);
    let is_number = !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit());
    let status = if is_number { status.parse().ok() } else { None };
    // An empty output ends where it begins, on the marker line's own newline.
    (&raw[after_begin..end.max(after_begin)], status)
}

/// What to do after a piece of output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    GoOn,
    /// The awaited reply came, so the program gets no more input.
    EndInput,
    /// It printed too much.
    Stop,
}

/// What a program has printed so far.
#[derive(Default)]
struct Printed {
    output: String,
    output_units: usize,
    output_pieces: TextPieces,
    errors: String,
    error_units: usize,
    error_pieces: TextPieces,
    awaited_reply_id: Option<Number>,
    /// Where the line that may be the reply starts, once the opening marker came.
    reply_line_start: Option<usize>,
    capped: bool,
    timed_out: bool,
}

impl Printed {
    fn take_output(&mut self, bytes: &[u8]) -> Next {
        let text = self.output_pieces.push(bytes);
        self.add_output(&text)
    }

    fn add_output(&mut self, text: &str) -> Next {
        let piece_start = self.output.len();
        self.output.push_str(text);
        self.output_units += length(text);
        if self.output_units > MAX_OUTPUT_UNITS && !self.capped {
            self.capped = true;
            return Next::Stop;
        }
        match self.awaited_reply_id {
            Some(id) if !self.capped && !self.timed_out => self.look_for_reply(id, piece_start),
            _ => Next::GoOn,
        }
    }

    fn look_for_reply(&mut self, id: Number, piece_start: usize) -> Next {
        let mut line_start = match self.reply_line_start {
            Some(start) => start,
            None => {
                // The marker can start in an earlier piece.
                let from = piece_start.saturating_sub(BEGIN_MARKER_LINE.len() - 1);
                let from = self.output.floor_char_boundary(from);
                let Some(begin) = self.output[from..].find(BEGIN_MARKER_LINE) else {
                    return Next::GoOn;
                };
                from + begin + BEGIN_MARKER_LINE.len()
            }
        };
        let mut look_from = piece_start.max(line_start);
        while let Some(length) = self.output[look_from..].find('\n') {
            let line = &self.output[line_start..look_from + length];
            if line.starts_with(END_MARKER_START) {
                self.awaited_reply_id = None;
                return Next::GoOn;
            }
            if host_command_reply_of(line, id).is_some() {
                self.awaited_reply_id = None;
                return Next::EndInput;
            }
            line_start = look_from + length + 1;
            look_from = line_start;
        }
        self.reply_line_start = Some(line_start);
        Next::GoOn
    }

    /// The output ended, so half a character that waited for its rest is all there is.
    fn end_output(&mut self) {
        let rest = self.output_pieces.end();
        self.add_output(rest);
    }

    fn end_errors(&mut self) {
        let rest = self.error_pieces.end();
        self.add_errors(rest);
    }

    fn take_errors(&mut self, bytes: &[u8]) {
        let text = self.error_pieces.push(bytes);
        self.add_errors(&text);
    }

    fn add_errors(&mut self, text: &str) {
        if self.error_units < MAX_OUTPUT_UNITS {
            self.errors.push_str(text);
            self.error_units += length(text);
        }
    }

    fn result(self, shell: &str, file: &str, exit_code: Option<i64>) -> HostCommandResult {
        let (output, status) = read_bracketed_output(&self.output);
        let (code, error) = if self.timed_out {
            (None, None)
        } else if self.capped {
            let error = "The program printed more than 8 MB, so it was stopped.";
            (None, Some(error.to_owned()))
        } else if status.is_none() {
            let how = exit_code.map_or_else(String::new, |code| format!(" (exit {code})"));
            let error = format!(
                "The host's shell ({}) ended before running {file}{how}.",
                base_name(shell)
            );
            (None, Some(error))
        } else {
            (status, None)
        };
        HostCommandResult {
            code,
            stdout: output.to_owned(),
            stderr: self.errors,
            timed_out: self.timed_out,
            error,
        }
    }
}

fn not_run(error: String) -> HostCommandResult {
    HostCommandResult {
        code: None,
        stdout: String::new(),
        stderr: String::new(),
        timed_out: false,
        error: Some(error),
    }
}

pub struct HostCommandOptions {
    pub shell_path: String,
    pub cwd: String,
    pub base_env: IndexMap<String, String>,
}

/// Run a program on this host and wait for it. Every way it can fail is an answer.
pub async fn run_host_command(
    request: &HostCommandRequest,
    options: HostCommandOptions,
    files: &Arc<dyn HostFiles>,
    programs: &dyn ProgramStarter,
) -> HostCommandResult {
    let file = &request.file;
    let plan = plan_host_command(&options.shell_path, file, &request.args);
    let mut env = options.base_env;
    env.extend(request.env.clone().unwrap_or_default());
    let cwd = options.cwd.clone();
    if on_disk(files, move |files| files.access(&cwd))
        .await
        .is_err()
    {
        return not_run(format!(
            "The folder {} does not exist on this host, so {file} was not run.",
            options.cwd
        ));
    }
    let started = programs.start(ProgramStart {
        program: plan.file.clone(),
        args: plan.args,
        folder: Some(options.cwd),
        env,
        input: ProgramInput::Written,
        reads_output: true,
        leads_group: true,
    });
    let program = match started {
        Ok(program) => program,
        Err(error) => return not_run(error.message),
    };
    let mut printed = Printed::default();
    let input = program.input.clone();
    if let (Some(input), Some(text)) = (&input, &request.stdin) {
        printed.awaited_reply_id = request.stdin_close_after_reply_id;
        input.write(Bytes::from(text.clone()));
    }
    if printed.awaited_reply_id.is_none() {
        end(input.as_ref());
    }
    let time_limit = timer_delay(request.timeout_ms.get());
    follow(
        program,
        input.as_ref(),
        printed,
        time_limit,
        &plan.file,
        file,
    )
    .await
}

fn end(input: Option<&ProgramWriter>) {
    if let Some(input) = input {
        input.end();
    }
}

/// Read the program to its end, or to its time limit.
async fn follow(
    mut program: RunningProgram,
    input: Option<&ProgramWriter>,
    mut printed: Printed,
    time_limit: Duration,
    shell: &str,
    file: &str,
) -> HostCommandResult {
    let time_out_at = Instant::now() + time_limit;
    let mut drained_at = None;
    let mut exit_code = None;
    loop {
        tokio::select! {
            event = program.events.recv() => match event {
                Some(ProgramEvent::Output(bytes)) => match printed.take_output(&bytes) {
                    Next::GoOn => {}
                    Next::EndInput => end(input),
                    Next::Stop => program.stop.stop(StopMode::TreeNow),
                },
                Some(ProgramEvent::ErrorOutput(bytes)) => printed.take_errors(&bytes),
                Some(ProgramEvent::OutputEnded) => printed.end_output(),
                Some(ProgramEvent::ErrorOutputEnded) => printed.end_errors(),
                Some(ProgramEvent::Exited(exit)) => {
                    exit_code = exit.code();
                    drained_at = Some(Instant::now() + PIPE_DRAIN_GRACE);
                }
                Some(ProgramEvent::Closed(exit)) => {
                    printed.end_output();
                    printed.end_errors();
                    return printed.result(shell, file, exit.code());
                }
                Some(ProgramEvent::Failed(error)) => {
                    return HostCommandResult { stderr: printed.errors, ..not_run(error.message) };
                }
                None => return printed.result(shell, file, exit_code),
            },
            () = sleep_until(time_out_at), if !printed.timed_out => {
                printed.timed_out = true;
                program.stop.stop(StopMode::TreeNow);
            }
            () = sleep_until(drained_at.unwrap_or(time_out_at)), if drained_at.is_some() => {
                return printed.result(shell, file, exit_code);
            }
        }
    }
}
