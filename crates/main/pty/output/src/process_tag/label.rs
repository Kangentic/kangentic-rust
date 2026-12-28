//! A short name for a process, as the user sees it: `node (vite)`.
//!
//! A command line can hold a token. So a label is the program's name and at most one more short name: a
//! script that exists, the module after `-m`, or the first word of a title the process gave itself. Do
//! not add another argument.

use std::sync::LazyLock;

use kangentic_shared_domain::js::{is_space, trim};
use regex::Regex;

use super::paths::{Files, Platform};
use crate::text::pattern;

/// What a process is called when its reader could not name it.
pub(super) const UNNAMED_LABEL: &str = "process";

static INTERPRETER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"^(?i-u:node|nodejs|bun|deno|python(?:\d+(?:\.\d+)*)?|pythonw|py|ruby|perl|php)$")
});
static MODULE_NAME: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?-u:[A-Za-z_][\w.]{0,80})$"));
static TITLE_WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(?-u:[\w.@-]{1,40})$"));
/// A share, in either form of slash, with or without a device prefix.
static NETWORK_PATH: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\\/]{2}(?:[^\\/?.]|[?.][\\/](?i-u:UNC)[\\/])"));
static EXE_ENDING: LazyLock<Regex> = LazyLock::new(|| pattern(r"\.(?i-u:exe)$"));
static SCRIPT_ENDING: LazyLock<Regex> = LazyLock::new(|| pattern(r"\.(?i-u:cmd|ps1|js|cjs|mjs)$"));

const INLINE_CODE_FLAGS: [&str; 5] = ["-e", "--eval", "-p", "--print", "-c"];
const MODULE_FLAG: &str = "-m";
const SCRIPT_SEARCH_LIMIT: usize = 4;
const FALLBACK_LABEL: &str = "process";

const fn is_separator(character: char) -> bool {
    matches!(character, '/' | '\\')
}

/// The file's name, without `.exe`.
#[must_use]
pub fn program_name(executable_path: &str) -> &str {
    let path = trim(executable_path);
    let name = path.rsplit(is_separator).next().unwrap_or_default();
    without_ending(name, &EXE_ENDING)
}

fn without_ending<'a>(name: &'a str, ending: &Regex) -> &'a str {
    ending
        .find(name)
        .map_or(name, |found| &name[..found.start()])
}

/// The package a script belongs to, or its file name.
#[must_use]
pub fn script_name(script_path: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in script_path.split(is_separator) {
        match segment {
            "" | "." => {}
            ".." if segments.last().is_some_and(|last| *last != "..") => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    let modules = segments
        .iter()
        .rposition(|segment| *segment == "node_modules");
    let inside_modules = modules.map_or(&[][..], |index| &segments[index + 1..]);
    match inside_modules {
        [] => segments.last().copied().unwrap_or(script_path).to_owned(),
        [name] => without_ending(name, &SCRIPT_ENDING).to_owned(),
        [".bin", command, ..] => without_ending(command, &SCRIPT_ENDING).to_owned(),
        [scope, name, ..] if scope.starts_with('@') => format!("{scope}/{name}"),
        [package, ..] => (*package).to_owned(),
    }
}

/// Whether an argument is a file, seen from where its process works. A path on a share is never looked at,
/// because an answer from a server that is gone can take a minute.
#[must_use]
pub fn is_file_from(
    working_directory: Option<&str>,
    candidate: &str,
    platform: Platform,
    files: &impl Files,
) -> bool {
    let is_local_file =
        |path: &str, resolved: &str| !NETWORK_PATH.is_match(path) && files.is_file(resolved);
    if platform.is_absolute(candidate) {
        return is_local_file(candidate, candidate);
    }
    working_directory
        .filter(|directory| !directory.is_empty())
        .is_some_and(|directory| is_local_file(directory, &platform.resolve(directory, candidate)))
}

/// Names a process. `is_file` says whether an argument is a file that exists.
pub fn label_process(
    executable_path: Option<&str>,
    arguments: &[String],
    is_file: impl Fn(&str) -> bool,
) -> String {
    let executable_name = program_name(executable_path.unwrap_or_default());
    let first_argument = arguments.first().map_or("", String::as_str);
    let argument_name = program_name(first_argument);
    // A process that gave itself a title wrote over its arguments.
    let arguments_untouched = INTERPRETER.is_match(argument_name);
    let fallback_name = if TITLE_WORD.is_match(argument_name) {
        argument_name
    } else {
        ""
    };
    let preferred = if arguments_untouched {
        argument_name
    } else {
        executable_name
    };
    let name = [preferred, fallback_name]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or(FALLBACK_LABEL);
    if !INTERPRETER.is_match(name) || arguments.is_empty() {
        return name.to_owned();
    }
    let with_detail = |detail: Option<&str>| {
        detail.map_or_else(|| name.to_owned(), |detail| format!("{name} ({detail})"))
    };
    if !arguments_untouched {
        let title_word = trim(first_argument)
            .split(is_space)
            .next()
            .unwrap_or_default();
        let says_more =
            TITLE_WORD.is_match(title_word) && title_word.to_lowercase() != name.to_lowercase();
        return with_detail(says_more.then_some(title_word));
    }
    for (index, argument) in arguments
        .iter()
        .enumerate()
        .skip(1)
        .take(SCRIPT_SEARCH_LIMIT)
    {
        if INLINE_CODE_FLAGS.contains(&argument.as_str()) {
            return with_detail(None);
        }
        if argument == MODULE_FLAG {
            let module = arguments.get(index + 1).map(String::as_str);
            return with_detail(module.filter(|module| MODULE_NAME.is_match(module)));
        }
        if argument.is_empty() || argument.starts_with('-') {
            continue;
        }
        if is_file(argument) {
            return with_detail(Some(&script_name(argument)));
        }
    }
    with_detail(None)
}

/// Splits a command line as Windows does (`CommandLineToArgvW`).
#[must_use]
pub fn split_windows_command_line(command_line: &str) -> Vec<String> {
    let mut rest = command_line.chars().peekable();
    let mut arguments = Vec::new();
    while rest.next_if(|character| is_space(*character)).is_some() {}
    if rest.peek().is_none() {
        return arguments;
    }
    let mut program = String::new();
    if rest.next_if_eq(&'"').is_some() {
        program.extend(rest.by_ref().take_while(|character| *character != '"'));
    } else {
        while let Some(character) = rest.next_if(|character| !is_space(*character)) {
            program.push(character);
        }
    }
    arguments.push(program);
    loop {
        while rest.next_if(|character| is_space(*character)).is_some() {}
        if rest.peek().is_none() {
            return arguments;
        }
        let mut argument = String::new();
        let mut quoted = false;
        while let Some(character) = rest.next_if(|character| quoted || !is_space(*character)) {
            match character {
                '\\' => {
                    let mut backslashes = 1;
                    while rest.next_if_eq(&'\\').is_some() {
                        backslashes += 1;
                    }
                    if rest.peek() == Some(&'"') {
                        argument.extend(std::iter::repeat_n('\\', backslashes / 2));
                        if backslashes % 2 == 1 {
                            argument.extend(rest.next());
                        }
                    } else {
                        argument.extend(std::iter::repeat_n('\\', backslashes));
                    }
                }
                '"' if quoted && rest.next_if_eq(&'"').is_some() => argument.push('"'),
                '"' => quoted = !quoted,
                other => argument.push(other),
            }
        }
        arguments.push(argument);
    }
}
