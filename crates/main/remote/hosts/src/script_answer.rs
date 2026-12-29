//! What a script on a host answers: lines that start with `KG:`, among whatever a login shell prints.

use kangentic_remote_link::protocol::messages::HostCommandResult;
pub(crate) use kangentic_shared_domain::js::from_base64;
use kangentic_shared_domain::js::trim;

const LINE_PREFIX: &str = "KG:";

/// Why a script gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScriptFailure {
    /// It did not run, in the host's words.
    NotRun(String),
    TimedOut,
    /// The script's own `KG:error:` line.
    Said(String),
    /// Its shell failed.
    Exited {
        stderr: String,
        code: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScriptAnswer {
    /// The script's lines, without their prefix.
    pub lines: Vec<String>,
    pub failure: Option<ScriptFailure>,
}

pub(crate) fn read_answer(result: HostCommandResult) -> ScriptAnswer {
    let no_lines = |failure| ScriptAnswer {
        lines: Vec::new(),
        failure: Some(failure),
    };
    if let Some(error) = result.error.filter(|error| !error.is_empty()) {
        return no_lines(ScriptFailure::NotRun(error));
    }
    if result.timed_out {
        return no_lines(ScriptFailure::TimedOut);
    }
    let lines: Vec<String> = result
        .stdout
        .split('\n')
        .filter_map(|line| trim(line).strip_prefix(LINE_PREFIX))
        .map(str::to_owned)
        .collect();
    let said = lines.iter().find_map(|line| line.strip_prefix("error:"));
    let failure = match said {
        Some(said) => Some(ScriptFailure::Said(said.to_owned())),
        None if result.code == Some(0) => None,
        None => Some(ScriptFailure::Exited {
            stderr: trim(&result.stderr).to_owned(),
            code: result
                .code
                .map_or_else(|| "null".to_owned(), |code| code.to_string()),
        }),
    };
    ScriptAnswer { lines, failure }
}

/// Whether one of the lines is this word.
pub(crate) fn says(lines: &[String], word: &str) -> bool {
    lines.iter().any(|line| line == word)
}

/// What the first line of the form `key:value` holds.
pub(crate) fn line_value<'a>(lines: &'a [String], key: &str) -> Option<&'a str> {
    lines
        .iter()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
}

/// `/^\d+$/`. A number past `u64` is no size a file has.
pub(crate) fn whole_number(text: &str) -> Option<u64> {
    let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then(|| text.parse().unwrap_or(u64::MAX))
}
