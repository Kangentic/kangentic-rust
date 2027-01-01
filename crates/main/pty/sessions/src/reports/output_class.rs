//! What a launch that failed had printed, told as a fixed word. No text of it goes into a report.

mod terms;
mod typed_launch;

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::terminal::{FINAL_LINES, final_lines_of};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_error_reporting::user_configuration_error::UserSetupFailure;
use kangentic_pty_output::buffer::spawn_handoff::{find_spawn_handoff_clear, spawn_clear_shape_of};

use crate::agent::SessionAgent;
use crate::words::words;
use terms::refuses_foreign_term;
use typed_launch::{Origin, origin_of};

pub use terms::{MissingProgram, UnrecognizedTerm, missing_program_of, unrecognized_term_of};
pub use typed_launch::{
    NewestLine, OtherFrom, OtherUnknownBy, ShellLineState, newest_line_of, other_from_of,
    shell_at_bare_prompt, shell_line_state_of,
};

/// A pattern of the original, as it was written there.
macro_rules! pattern {
    ($source:expr) => {
        LazyLock::new(|| JsRegex::new($source, ""))
    };
}
use pattern;

fn patterns(sources: &[&str]) -> Vec<JsRegex> {
    sources
        .iter()
        .map(|source| JsRegex::new(source, ""))
        .collect()
}

fn matches_any(shapes: &[JsRegex], line: &str) -> bool {
    shapes.iter().any(|shape| shape.is_match(line))
}

words! {
    /// `LaunchOutputClass`: what a launch died of, as far as its output says.
    pub enum LaunchOutputClass {
        CommandNotFound = "command_not_found",
        PermissionDenied = "permission_denied",
        NoSuchFile = "no_such_file",
        BadInterpreter = "bad_interpreter",
        /// The shell cannot read the script the command was put in.
        LauncherUnreadable = "launcher_unreadable",
        ExecFormat = "exec_format",
        FileInUse = "file_in_use",
        BadCpuType = "bad_cpu_type",
        Killed = "killed",
        Crashed = "crashed",
        UnknownOption = "unknown_option",
        LineTooLong = "line_too_long",
        ConversationMissing = "conversation_missing",
        /// The agent waits on a screen of its own.
        StartupScreen = "startup_screen",
        LoginRequired = "login_required",
        BadConfiguration = "bad_configuration",
        Other = "other",
        /// Nobody could read it, or it is empty.
        NotRead = "not_read",
        /// The read failed.
        Unreadable = "unreadable",
    }
}

impl From<UserSetupFailure> for LaunchOutputClass {
    fn from(failure: UserSetupFailure) -> Self {
        match failure {
            UserSetupFailure::LoginRequired => Self::LoginRequired,
            UserSetupFailure::BadConfiguration => Self::BadConfiguration,
        }
    }
}

const CMD_UNRECOGNIZED_TERM: &str =
    r"^'([^']+)' is not recognized as an internal or external command";
const POWERSHELL_UNRECOGNIZED_TERM: &str = r"^[^:]+\s?: The term '([^']+)' is not recognized";
const CMD_PATH_NOT_FOUND: &str = r"^The system cannot find the (?:path|file) specified";
const CMD_NOT_A_PROGRAM: &str =
    r"^This version of .+ is not compatible with the version of Windows you're running\.";
const CMD_FILE_IN_USE: &str =
    r"^The process cannot access the file because it is being used by another process\.$";
const CMD_ACCESS_DENIED: &str = r"^Access is denied\.$";
const POWERSHELL_NOT_A_PROGRAM: &str = r"^(?:[^\s:]+: )?Program '[^']*' failed to run: .*The specified executable is not a valid application for this OS platform";
const POWERSHELL_FILE_IN_USE: &str = r"^(?:[^\s:]+: )?Program '[^']*' failed to run: .*The process cannot access the file because it is being used by another process";
const ZSH_COMMAND_NOT_FOUND: &str =
    r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:\d+:\s)?command not found:(?:\s*(\S.*))?";
const SH_COMMAND_NOT_FOUND: &str =
    r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:line \d+:\s)?(?:\d+:\s)?([^:]+):\s(?:command )?not found$";
const LINE_TOO_LONG: [&str; 2] = [
    r"^The input line is too long\.$",
    r"^The command line is too long\.$",
];

static QUOTED_TERM_SHAPES: LazyLock<Vec<JsRegex>> =
    LazyLock::new(|| patterns(&[CMD_UNRECOGNIZED_TERM, POWERSHELL_UNRECOGNIZED_TERM]));
static POSIX_NOT_FOUND_SHAPES: LazyLock<Vec<JsRegex>> =
    LazyLock::new(|| patterns(&[ZSH_COMMAND_NOT_FOUND, SH_COMMAND_NOT_FOUND]));
static CMD_REFUSALS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    patterns(&[
        CMD_UNRECOGNIZED_TERM,
        CMD_PATH_NOT_FOUND,
        CMD_NOT_A_PROGRAM,
        CMD_FILE_IN_USE,
        CMD_ACCESS_DENIED,
    ])
});
/// Refusals that name no program, so one from before the clear is of the shell's own start.
static STARTUP_PROGRAM_REFUSALS: LazyLock<Vec<JsRegex>> = LazyLock::new(|| {
    patterns(&[
        CMD_PATH_NOT_FOUND,
        CMD_NOT_A_PROGRAM,
        CMD_FILE_IN_USE,
        CMD_ACCESS_DENIED,
        POWERSHELL_NOT_A_PROGRAM,
        POWERSHELL_FILE_IN_USE,
    ])
});
static LINE_TOO_LONG_SENTENCES: LazyLock<Vec<JsRegex>> = LazyLock::new(|| patterns(&LINE_TOO_LONG));

/// The lines shells and programs print when they fail. The first class with a match is the one.
static OUTPUT_SHAPES: LazyLock<Vec<(LaunchOutputClass, Vec<JsRegex>)>> = LazyLock::new(|| {
    use LaunchOutputClass as Class;
    let shapes: [(Class, &[&str]); 12] = [
        (
            Class::LauncherUnreadable,
            &[
                r"^cat: '?.*\/launch\.sh'?: (?:No such file or directory|Permission denied)$",
                r"^source: Error encountered while sourcing file '+.*\/launch\.fish'+:$",
                r"^Error: nu::parser::sourced_file_not_found$",
                r"^\.\s?: The term '[^']*[\\/]launch\.ps1' is not recognized",
            ],
        ),
        (
            Class::CommandNotFound,
            &[
                ZSH_COMMAND_NOT_FOUND,
                SH_COMMAND_NOT_FOUND,
                CMD_UNRECOGNIZED_TERM,
                POWERSHELL_UNRECOGNIZED_TERM,
                r"^fish: Unknown command",
                r"^Error: nu::shell::external_command",
            ],
        ),
        (
            Class::ExecFormat,
            &[
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:line \d+:\s)?(?:\d+:\s)?[^:]+:\s(?:cannot execute binary file:\s)?Exec format error$",
                r"^(?:[\w./-]*\/)?zsh:\s(?:\d+:\s)?exec format error:\s",
                r"^exec: Failed to execute process: '.*' the file could not be run by the operating system\.$",
                CMD_NOT_A_PROGRAM,
                POWERSHELL_NOT_A_PROGRAM,
            ],
        ),
        (Class::FileInUse, &[CMD_FILE_IN_USE, POWERSHELL_FILE_IN_USE]),
        (
            Class::BadCpuType,
            &[r"^(?:[\w./-]*\/)?zsh:\s(?:\d+:\s)?bad CPU type in executable:\s"],
        ),
        (
            Class::PermissionDenied,
            &[
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:\d+:\s)?permission denied:",
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:line \d+:\s)?(?:\d+:\s)?[^:]+:\s(?:Permission denied|cannot execute)",
                r"^fish: The file .* is not executable",
                CMD_ACCESS_DENIED,
            ],
        ),
        (
            Class::BadInterpreter,
            &[
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:line \d+:\s)?(?:\d+:\s)?[^:]+:\s(?:[^:]+:\s)?bad interpreter\b",
            ],
        ),
        (
            Class::NoSuchFile,
            &[
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:\d+:\s)?no such file or directory:",
                r"^(?:[\w./-]*\/)?[a-z]*sh:\s(?:line \d+:\s)?(?:\d+:\s)?[^:]+:\s(?:[^:]+:\s)?No such file or directory",
                CMD_PATH_NOT_FOUND,
            ],
        ),
        (
            Class::Killed,
            &[
                r"^Killed$",
                r"^(?:[\w./-]*\/)?zsh:\s(?:\d+:\s)?killed(?:\s|$)",
                r"^fish: Job \d+, '.*' terminated by signal SIGKILL\b",
                r"(?:^|\s)╰── terminated by SIGKILL \(\d+\)$",
            ],
        ),
        (
            Class::Crashed,
            &[
                r"^(?:Segmentation fault|Bus error|Aborted|Illegal instruction)(?: \(core dumped\))?$",
                r"^(?:[\w./-]*\/)?zsh:\s(?:\d+:\s)?segmentation fault(?: \(core dumped\))?(?:\s|$)",
                r"^fish: Job \d+, '.*' terminated by signal SIG(?:SEGV|BUS|ABRT|ILL)\b",
                r"^Error: nu::shell::core_dumped$",
                r"(?:^|\s)╰── (?:terminated by|core dumped with) SIG(?:SEGV|BUS|ABRT|ILL) \(\d+\)$",
            ],
        ),
        // These three ignore case, which the list below adds.
        (Class::UnknownOption, &[]),
        (Class::LineTooLong, &LINE_TOO_LONG),
    ];
    let unknown_option = [
        r"^error: unknown (?:option|command)\b",
        r"^error: unexpected argument\b",
        r"^(?:[\w.-]+:\s)?(?:unknown|unrecognized|invalid) (?:option|argument|flag)\b",
    ];
    let compiled = shapes.into_iter().map(|(class, sources)| {
        let shapes = match class {
            Class::UnknownOption => unknown_option
                .map(|source| JsRegex::new(source, "i"))
                .into(),
            _ => patterns(sources),
        };
        (class, shapes)
    });
    compiled.collect()
});

/// What is known of the line that was typed to start the agent.
#[derive(Clone, Copy, Default)]
pub struct TypedInput<'a> {
    pub typed_line: Option<&'a str>,
    /// The line of every start, as the terminal echoes it.
    pub typed_line_echo: Option<&'a str>,
    /// The agent's own program.
    pub command_head: Option<&'a str>,
    /// Somebody typed into the terminal, so a refusal can be of that.
    pub user_typed: bool,
    /// On an SSH host, where cmd's own sentences mean nothing.
    pub on_host: bool,
    /// The programs the agent's `.cmd` starts. Reads the disk.
    pub shim_programs: Option<&'a dyn Fn() -> Rc<[String]>>,
}

impl<'a> TypedInput<'a> {
    fn typed_line(self) -> Option<&'a str> {
        self.typed_line.filter(|line| !line.is_empty())
    }

    fn command_head(self) -> Option<&'a str> {
        self.command_head.filter(|head| !head.is_empty())
    }
}

/// `lineTooLongSentence(rawScrollback)`: cmd's sentence for a line it cannot take.
#[must_use]
pub fn line_too_long_sentence(raw_scrollback: &str) -> Option<String> {
    let mut lines = final_lines_of(raw_scrollback, FINAL_LINES).into_iter();
    lines.find(|line| matches_any(&LINE_TOO_LONG_SENTENCES, line))
}

fn class_of_line(line: &str, typed: TypedInput<'_>) -> Option<LaunchOutputClass> {
    if typed.on_host && matches_any(&CMD_REFUSALS, line) {
        return None;
    }
    let mut shapes = OUTPUT_SHAPES.iter();
    shapes
        .find(|(_, shapes)| matches_any(shapes, line))
        .map(|(class, _)| *class)
}

static POWERSHELL_CONCISE_ERROR_POSITION: LazyLock<JsRegex> = pattern!(r"^\|\s+~+$");
static POWERSHELL_RECORD_START: LazyLock<JsRegex> =
    pattern!(r"^[^:]+\s?: The term '|^(?:[^\s:]+: )?Program '[^']*' failed to run: ");
static POWERSHELL_RECORD_END: LazyLock<JsRegex> = pattern!(r"^\+\s*FullyQualifiedErrorId\s*:");
/// How many rows an error record is looked for in.
const POWERSHELL_RECORD_ROWS: usize = 60;
static POWERSHELL_CONCISE_HEADER: LazyLock<JsRegex> = pattern!(r"^([^\s:]+): .+:\d+$");
static POWERSHELL_CONCISE_SOURCE: LazyLock<JsRegex> = pattern!(r"^\d+ \|");
static POWERSHELL_CONCISE_ROW: LazyLock<JsRegex> = pattern!(r"^\|\s*");

/// An error PowerShell broke over several rows, as one line, and the row after it.
struct WholeError {
    line: String,
    next_row: usize,
}

fn error_record_at(rows: &[String], row: usize) -> Option<WholeError> {
    if !POWERSHELL_RECORD_START.is_match(&rows[row]) {
        return None;
    }
    let record = &rows[row..rows.len().min(row + POWERSHELL_RECORD_ROWS)];
    let length = 1 + record
        .iter()
        .position(|record_row| POWERSHELL_RECORD_END.is_match(record_row))?;
    Some(WholeError {
        line: record[..length].join(" "),
        next_row: row + length,
    })
}

/// The shorter form PowerShell 7 prints for an error in a script.
fn script_error_at(rows: &[String], row: usize) -> Option<WholeError> {
    let name = POWERSHELL_CONCISE_HEADER.group(&rows[row], 1)?;
    let has_title = rows.get(row + 1).is_some_and(|title| title == "Line |");
    let has_source = || {
        rows.get(row + 2)
            .is_some_and(|source| POWERSHELL_CONCISE_SOURCE.is_match(source))
    };
    if !has_title || !has_source() {
        return None;
    }
    let first = row + 3;
    let message_rows = rows[first..]
        .iter()
        .take_while(|row| POWERSHELL_CONCISE_ROW.is_match(row));
    let next_row = first + message_rows.clone().count();
    let message: Vec<_> = message_rows
        .filter(|row| !POWERSHELL_CONCISE_ERROR_POSITION.is_match(row))
        .map(|row| POWERSHELL_CONCISE_ROW.replace(row, ""))
        .collect();
    (!message.is_empty()).then(|| WholeError {
        line: format!("{name}: {}", message.join(" ")),
        next_row,
    })
}

/// The last lines, the newest first, with an error of several rows as one of them.
fn whole_tail_lines_of(raw_scrollback: &str) -> Vec<String> {
    // A count of 0 is every line.
    let mut rows = final_lines_of(raw_scrollback, 0);
    rows.reverse();
    let mut lines = Vec::with_capacity(rows.len());
    let mut row = 0;
    while row < rows.len() {
        match error_record_at(&rows, row).or_else(|| script_error_at(&rows, row)) {
            Some(error) => {
                lines.push(error.line);
                row = error.next_row;
            }
            None => {
                lines.push(rows[row].clone());
                row += 1;
            }
        }
    }
    lines.reverse();
    lines
}

/// The line refuses something the user typed.
fn refuses_user_input(line: &str, typed: TypedInput<'_>) -> bool {
    typed.user_typed && typed.typed_line().is_some() && refuses_foreign_term(line, typed)
}

/// Which lines are a refusal from before the agent's own command, such as of a profile that starts a program
/// that is gone.
fn startup_refusals_of(
    raw_scrollback: &str,
    lines: &[String],
    typed: TypedInput<'_>,
) -> HashSet<usize> {
    let refuses_command = |line: &str| {
        refuses_foreign_term(line, typed) || matches_any(&STARTUP_PROGRAM_REFUSALS, line)
    };
    let mut refusals: HashSet<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| refuses_command(line))
        .map(|(index, _)| index)
        .collect();
    if refusals.is_empty() {
        return refusals;
    }
    let Some(handoff) = find_spawn_handoff_clear(raw_scrollback, false) else {
        return HashSet::new();
    };
    let lines_after_clear = whole_tail_lines_of(&raw_scrollback[handoff.end..]).len();
    refusals.retain(|index| *index >= lines_after_clear);
    refusals
}

/// The lines that can say why the launch failed, the newest first.
fn deciding_lines_of(raw_scrollback: &str, typed: TypedInput<'_>) -> Vec<String> {
    let lines = whole_tail_lines_of(raw_scrollback);
    let startup_refusals = startup_refusals_of(raw_scrollback, &lines, typed);
    let mut deciding = Vec::new();
    let mut lines_left = FINAL_LINES;
    for (index, line) in lines.into_iter().enumerate() {
        if lines_left == 0 {
            break;
        }
        if refuses_user_input(&line, typed) {
            lines_left = FINAL_LINES;
        } else if !startup_refusals.contains(&index) {
            deciding.push(line);
            lines_left -= 1;
        }
    }
    deciding
}

/// `classifyLaunchOutput(rawScrollback, agentParser, resumedAgentSessionId, typed)`
#[must_use]
pub fn classify_launch_output(
    raw_scrollback: &str,
    agent: Option<&dyn SessionAgent>,
    resumed_agent_session_id: Option<&str>,
    typed: TypedInput<'_>,
) -> LaunchOutputClass {
    if let Some(agent) = agent {
        if let Some(setup) = agent.identify_user_setup_failure(raw_scrollback) {
            return setup.failure.into();
        }
        let resumed = resumed_agent_session_id.filter(|id| !id.is_empty());
        if resumed.is_some_and(|id| agent.names_missing_conversation(raw_scrollback, id)) {
            return LaunchOutputClass::ConversationMissing;
        }
        if agent.names_startup_screen(raw_scrollback).is_some() {
            return LaunchOutputClass::StartupScreen;
        }
    }
    deciding_lines_of(raw_scrollback, typed)
        .iter()
        .find_map(|line| class_of_line(line, typed))
        .unwrap_or(LaunchOutputClass::Other)
}

/// `launchOutputDetailTags(rawScrollback, outputClass, agentParser, typed)`: what a report adds to the class.
#[must_use]
pub fn launch_output_detail_tags(
    raw_scrollback: &str,
    output_class: LaunchOutputClass,
    agent: Option<&dyn SessionAgent>,
    typed: TypedInput<'_>,
) -> Tags {
    let mut tags = Tags::new();
    let mut add = |name: &str, value: &str| {
        tags.insert(name.to_owned(), value.to_owned());
    };
    match output_class {
        LaunchOutputClass::Other => {
            let lines = whole_tail_lines_of(raw_scrollback);
            let mut origin = origin_of(raw_scrollback);
            // The refusal is of what the user typed, and says nothing about the launch.
            if origin.from == OtherFrom::Shell
                && lines.iter().any(|line| refuses_user_input(line, typed))
            {
                origin = Origin::unknown(OtherUnknownBy::UserTyped);
            }
            add("other_from", origin.from.as_str());
            add("clear_shape", spawn_clear_shape_of(raw_scrollback).as_str());
            if let Some(unknown_by) = origin.unknown_by {
                add("other_unknown_by", unknown_by.as_str());
            }
            if origin.unknown_by == Some(OtherUnknownBy::NoHandoff) {
                let newest_line = newest_line_of(raw_scrollback, typed.typed_line_echo);
                add("newest_line", newest_line.as_str());
            }
            if !startup_refusals_of(raw_scrollback, &lines, typed).is_empty() {
                add("startup_refused", "yes");
            }
        }
        LaunchOutputClass::CommandNotFound => {
            if let Some(term) = unrecognized_term_of(raw_scrollback, typed) {
                add("unrecognized_term", term.as_str());
            } else if let Some(program) = missing_program_of(raw_scrollback, typed) {
                add("missing_program", program.as_str());
            }
        }
        LaunchOutputClass::StartupScreen => {
            if let Some(screen) = agent.and_then(|agent| agent.names_startup_screen(raw_scrollback))
            {
                add("startup_screen", screen.as_str());
            }
        }
        _ => {}
    }
    tags
}
