//! The line a batch file starts its program on, and what a launcher with no such line does.

use std::sync::LazyLock;

use super::batch_text::{
    NON_PROGRAM_COMMAND, ProgramLine, Separator, batch_commands_of, batch_lines_of, batch_words,
    has_unquoted_pipe, last_command_words, program_lines_of, unquoted, unquoted_commands_of,
};
use super::{
    BatchShimArguments, BatchShimGiveUpDetail, BatchShimLineCount, BatchShimShape, BatchShimStarts,
    SHIM_FOLDER_ROOT, is_windows_batch_shim,
};
use crate::js_regex::JsRegex;
use kangentic_shared_domain::js::{trim, trim_start};

pub(super) static FULLY_QUALIFIED_WINDOWS_PATH: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(?:[a-z]:[\\/]|[\\/]{2})", "i"));
/// A word rooted at a variable, whose name may be any that cmd allows, such as `ProgramFiles(x86)`.
static VARIABLE_ROOT: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^%([^\s%~*\d][^%]*)%", ""));

/// A line that starts a program by its full path, or by one under a variable.
#[derive(Debug, Clone)]
pub(super) struct WrapperProgramLine {
    pub shape: BatchShimShape,
    /// The last quoted word before `%*`, with its variables as the line writes them.
    pub written_target: String,
    pub command_words: Vec<String>,
    pub text_after_arguments: bool,
    /// Every program line has the same command.
    pub single_start: bool,
    pub nothing_else_runs: bool,
}

/// `isUnderVariable(writtenPath)`: rooted at a variable other than the shim's own folder.
fn is_under_variable(written_path: &str) -> bool {
    VARIABLE_ROOT
        .group(written_path, 1)
        .is_some_and(|variable| variable.to_lowercase() != "dp0")
}

/// `programLineOf(content)`
pub(super) fn program_line_of(content: &str) -> (BatchShimShape, Option<WrapperProgramLine>) {
    static CALL: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^call$", "i"));
    static SET: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new("^set$", "i"));
    static SHIM_FOLDER_REFERENCE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(SHIM_FOLDER_ROOT, "i"));

    let lines: Vec<String> = batch_lines_of(content)
        .iter()
        .map(|line| trim(line).to_owned())
        .collect();
    let program_lines = program_lines_of(&lines);
    let Some(program_line) = program_lines.last() else {
        return (BatchShimShape::NoProgramLine, None);
    };
    let command_words = last_command_words(program_line.command);
    let first_word = command_words.first().copied().unwrap_or_default();
    let program_word = unquoted(first_word.strip_prefix('@').unwrap_or(first_word));
    // A batch file under a variable, alone on its line, can be read in turn.
    let runs_variable_target =
        command_words.len() == 1 && first_word.starts_with('"') && is_under_variable(program_word);
    if CALL.is_match(program_word) || (is_windows_batch_shim(program_word) && !runs_variable_target)
    {
        return (BatchShimShape::CallsBatch, None);
    }
    if SET.is_match(program_word) {
        return (BatchShimShape::Other, None);
    }
    let Some(quoted_word) = command_words.iter().rfind(|word| word.starts_with('"')) else {
        let in_shim_folder = command_words
            .iter()
            .any(|word| SHIM_FOLDER_REFERENCE.is_match(word));
        let shape = if in_shim_folder {
            BatchShimShape::UnquotedShimFolder
        } else {
            BatchShimShape::UnquotedProgram
        };
        return (shape, None);
    };
    let written_target = unquoted(quoted_word);
    let shape = if FULLY_QUALIFIED_WINDOWS_PATH.is_match(written_target) {
        BatchShimShape::AbsolutePath
    } else if is_under_variable(written_target) {
        BatchShimShape::EnvVarPath
    } else {
        return (BatchShimShape::Other, None);
    };
    let wrapper = WrapperProgramLine {
        shape,
        written_target: written_target.to_owned(),
        command_words: command_words
            .iter()
            .map(|word| (*word).to_owned())
            .collect(),
        text_after_arguments: !trim(program_line.around_arguments().1).is_empty(),
        single_start: program_lines
            .iter()
            .all(|other| other.command == program_line.command),
        nothing_else_runs: nothing_else_runs_beside(&lines, program_line),
    };
    (shape, Some(wrapper))
}

/// `LINE_RUNS_NOTHING`
static LINE_RUNS_NOTHING: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^@?\s*(?:rem(?:\s|$)|::|:[^\s:])", "i"));

/// `nothingElseRunsBeside(lines, programLine)`
fn nothing_else_runs_beside(lines: &[String], program_line: &ProgramLine<'_>) -> bool {
    static INERT_BEFORE_START: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^@?\s*(?:$|echo(?!\w)|rem(?:\s|$)|::|:[^\s:]|title(?:\s|$)|setlocal(?:\s+(?:enableextensions|disableextensions|disabledelayedexpansion))*\s*$|set\s)",
            "i",
        )
    });
    static INERT_AFTER_START: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r"^@?\s*(?:$|echo(?!\w)|rem(?:\s|$)|::|:[^\s:]|endlocal\s*$|exit(?:\s|$)|goto\s+:?eof\s*$)",
            "i",
        )
    });
    let (before_arguments, _) = program_line.around_arguments();
    if has_unquoted_pipe(before_arguments) {
        return false;
    }
    let mut commands_before_program = unquoted_commands_of(before_arguments);
    commands_before_program.pop();
    if !commands_before_program
        .iter()
        .all(|command| INERT_BEFORE_START.is_match(command))
    {
        return false;
    }
    lines.iter().enumerate().all(|(index, line)| {
        if index == program_line.index || LINE_RUNS_NOTHING.is_match(line) {
            return true;
        }
        let inert = if index < program_line.index {
            &INERT_BEFORE_START
        } else {
            &INERT_AFTER_START
        };
        unquoted_commands_of(line)
            .iter()
            .all(|command| inert.is_match(command))
    })
}

/// `withoutCommandLead(command)`: the command without what only decides when or how it runs.
fn without_command_lead(command: &str) -> String {
    static COMMAND_LEAD: LazyLock<JsRegex> = LazyLock::new(|| {
        const IF_OPERAND: &str = r#"(?:"[^"]*"|[^\s"])+"#;
        let leads = [
            r"^(?:(?:@\s*)+".to_owned(),
            r"(?:do|else)(?:\s+|$)".to_owned(),
            format!(
                r#"if\s+(?:/i\s+)?(?:not\s+)?(?:(?:exist|defined|errorlevel|cmdextversion)\s+{IF_OPERAND}|(?:"[^"]*"|[^\s"=])+\s*(?:==|\s(?:equ|neq|lss|leq|gtr|geq)\s)\s*{IF_OPERAND})\s*"#
            ),
            r"call\s+(?!:)".to_owned(),
            r#"start\s+(?:/\S+\s+)*(?:"[^"]*"\s+)?(?:/\S+\s+)*"#.to_owned(),
            r#"(?:cmd(?:\.exe)?|"?%comspec%"?)\s+(?:/\w+(?::\w+)?\s+)+"*)"#.to_owned(),
        ];
        JsRegex::new(&leads.join("|"), "i")
    });
    let mut text = trim(command).to_owned();
    loop {
        let shorter = trim_start(&COMMAND_LEAD.replace(&text, "")).to_owned();
        if shorter == text {
            return text;
        }
        text = shorter;
    }
}

/// `runningCommandsOf(lines)`
fn running_commands_of(lines: &[&str]) -> Vec<String> {
    static HANDLE_COPY: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\d?[<>]&\d", "g"));
    static FOR_LIST_NEXT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^for\s.*\sin$", "i"));
    let mut running = Vec::new();
    let mut depth = 0;
    for line in lines {
        if LINE_RUNS_NOTHING.is_match(line) {
            continue;
        }
        let line = HANDLE_COPY.replace_all(line, "");
        let (commands, depth_after) = batch_commands_of(&line, depth);
        depth = depth_after;
        // Parentheses in the text of an echo cut it into more commands, which are text as well.
        let mut echo_depth: Option<usize> = None;
        let mut for_list_next = false;
        for command in commands {
            if std::mem::take(&mut for_list_next) {
                continue;
            }
            let after_parenthesis = matches!(command.after, Separator::Open | Separator::Close);
            if after_parenthesis && echo_depth.is_some_and(|echo_depth| command.depth >= echo_depth)
            {
                continue;
            }
            let text = without_command_lead(command.text);
            let starts_nothing = text.is_empty() || NON_PROGRAM_COMMAND.is_match(&text);
            echo_depth = (starts_nothing && !text.is_empty()).then_some(command.depth);
            for_list_next = command.before == Separator::Open && FOR_LIST_NEXT.is_match(&text);
            if !starts_nothing {
                running.push(text);
            }
        }
    }
    running
}

/// `programStartedBy(command)`
fn program_started_by(command: &str) -> BatchShimStarts {
    static STARTS_NO_PROGRAM: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            concat!(
                "^(?:assoc|break|call|cd|chcp|chdir|cls|color|copy|date|del|dir|endlocal|erase|exit|for|ftype|goto|if|md|mkdir",
                "|mklink|move|path|pause|popd|prompt|pushd|rd|ren|rename|rmdir|set|setlocal|shift|start|time|title|type|ver",
                r"|verify|vol|where(?:\.exe)?)(?![\w-]|\S*\.(?:exe|cmd|bat|com|ps1|[cm]?js)(?:\s|$))|^:",
            ),
            "i",
        )
    });
    static POWERSHELL: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"(?:^|[\\/]|%~dp0)(?:powershell|pwsh)(?:\.exe)?$", "i"));
    static PS1: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.ps1$", "i"));
    static NODE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"(?:^|[\\/]|%~dp0)node(?:\.exe)?$", "i"));
    static NODE_SCRIPT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.[cm]?js$", "i"));
    static EXE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\.exe$", "i"));

    if STARTS_NO_PROGRAM.is_match(command) {
        return BatchShimStarts::None;
    }
    let words: Vec<&str> = batch_words(command).into_iter().map(unquoted).collect();
    let program = words.first().copied().unwrap_or_default();
    let named = if VARIABLE_ROOT.is_match(program) {
        words
    } else {
        vec![program]
    };
    let names = |pattern: &JsRegex| named.iter().any(|word| pattern.is_match(word));
    if POWERSHELL.is_match(program) || names(&PS1) {
        BatchShimStarts::Powershell
    } else if NODE.is_match(program) || names(&NODE_SCRIPT) {
        BatchShimStarts::Node
    } else if EXE.is_match(program) {
        BatchShimStarts::Exe
    } else {
        BatchShimStarts::Other
    }
}

/// `launcherDetailOf(content)`, on a refusal for a file with no program line.
pub(super) fn with_launcher_detail(
    content: &str,
    detail: BatchShimGiveUpDetail,
) -> BatchShimGiveUpDetail {
    static SHIFT: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^shift(?:\s|$)", "i"));
    static NUMBERED_ARGUMENT: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"(?<!%)%(?:~[a-z$:]*)?[1-9]", "i"));
    static VARIABLE_REFERENCE: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"%[a-z_][^%\s]*%", "gi"));

    let lines = batch_lines_of(content);
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| trim(line))
        .filter(|line| !line.is_empty())
        .collect();
    let commands = running_commands_of(&lines);
    let numbered =
        |command: &String| NUMBERED_ARGUMENT.is_match(&VARIABLE_REFERENCE.replace_all(command, ""));
    let launcher_arguments = if commands.iter().any(|command| SHIFT.is_match(command)) {
        BatchShimArguments::ShiftLoop
    } else if commands.iter().any(numbered) {
        BatchShimArguments::Numbered
    } else {
        BatchShimArguments::None
    };
    // The values are listed with the one to name first.
    let started: Vec<BatchShimStarts> = commands
        .iter()
        .map(|command| program_started_by(command))
        .collect();
    let starts = BatchShimStarts::ALL
        .iter()
        .copied()
        .find(|kind| started.contains(kind));
    BatchShimGiveUpDetail {
        launcher_arguments: Some(launcher_arguments),
        launcher_starts: Some(starts.unwrap_or(BatchShimStarts::None)),
        launcher_lines: Some(match lines.len() {
            0 => BatchShimLineCount::Zero,
            1..10 => BatchShimLineCount::UnderTen,
            10..50 => BatchShimLineCount::UnderFifty,
            _ => BatchShimLineCount::FiftyOrMore,
        }),
        ..detail
    }
}
