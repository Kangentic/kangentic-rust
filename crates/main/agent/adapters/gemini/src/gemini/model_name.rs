//! `model-display-name.ts`: the name of a model, and the model a command names.

use std::iter;
use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;

/// `geminiModelDisplayName(modelId)`: `Gemini 2.5 Pro` for `gemini-2.5-pro`.
#[must_use]
pub fn gemini_model_display_name(model_id: &str) -> Option<String> {
    let segments = js::trim(model_id)
        .split('-')
        .filter(|segment| !segment.is_empty());
    let named = segments.map(|segment| match segment.as_bytes() {
        [first, ..] if first.is_ascii_alphabetic() => {
            format!("{}{}", first.to_ascii_uppercase() as char, &segment[1..])
        }
        _ => segment.to_owned(),
    });
    let named: Vec<String> = named.collect();
    (!named.is_empty()).then(|| named.join(" "))
}

/// The options with a value that the command builder writes. Any other word ends the search.
const BUILDER_VALUE_FLAGS: [&str; 5] = [
    "--approval-mode",
    "--resume",
    "--session-id",
    "--include-directories",
    "--model",
];

/// How the shell that ran the command reads a word in single quotes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SingleQuotes {
    /// fish: a backslash escapes a quote and a backslash.
    Escape,
    /// A POSIX shell: every character stands for itself.
    Literal,
}

fn unquoted(piece: &str, quotes: SingleQuotes) -> String {
    static IN_DOUBLE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#"\\(["\\])"#, "g"));
    static IN_SINGLE: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\\(['\\])", "g"));
    let inner = || piece.get(1..piece.len() - 1).unwrap_or_default();
    match piece.as_bytes().first() {
        Some(b'"') => IN_DOUBLE.replace_all(inner(), "$1"),
        Some(b'\'') if quotes == SingleQuotes::Escape => IN_SINGLE.replace_all(inner(), "$1"),
        Some(b'\'') => inner().to_owned(),
        Some(b'\\') => piece[1..].to_owned(),
        _ => piece.to_owned(),
    }
}

/// `shellWords(command, singleQuoteEscapes)`. It ends early at a quote that is never closed.
fn shell_words(command: &str, quotes: SingleQuotes) -> impl Iterator<Item = String> {
    static FISH: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r#"^(?:"(?:[^"\\]|\\(?!"(?:\s|$))[\s\S]|\\)*"|'(?:[^'\\]|\\[\s\S])*'|\\[\s\S]|[^\s"'\\]+)"#,
            "",
        )
    });
    static POSIX: LazyLock<JsRegex> = LazyLock::new(|| {
        JsRegex::new(
            r#"^(?:"(?:[^"\\]|\\(?!"(?:\s|$))[\s\S]|\\)*"|'[^']*'|\\[\s\S]|[^\s"'\\]+)"#,
            "",
        )
    });
    let pattern = if quotes == SingleQuotes::Escape {
        &FISH
    } else {
        &POSIX
    };
    let mut rest = command;
    iter::from_fn(move || {
        rest = js::trim_start(rest);
        if rest.is_empty() {
            return None;
        }
        let mut word = String::new();
        while !rest.is_empty() && !rest.starts_with(js::is_space) {
            let Some(piece) = pattern.group(rest, 0) else {
                rest = "";
                return None;
            };
            word.push_str(&unquoted(piece, quotes));
            rest = &rest[piece.len()..];
        }
        Some(word)
    })
}

/// `modelFromGeminiCommand(command)`: the model of a command this adapter built, in whichever shell it ran.
#[must_use]
pub fn model_from_gemini_command(command: &str) -> Option<String> {
    model_from_words(shell_words(command, SingleQuotes::Escape))
        .or_else(|| model_from_words(shell_words(command, SingleQuotes::Literal)))
}

fn model_from_words(mut words: impl Iterator<Item = String>) -> Option<String> {
    let program = words.next()?;
    if program == "&" {
        words.next()?;
    }
    loop {
        let flag = words.next()?;
        if !BUILDER_VALUE_FLAGS.contains(&flag.as_str()) {
            return None;
        }
        let value = words.next()?;
        if flag == "--model" {
            let model = js::trim(&value);
            return (!model.is_empty()).then(|| model.to_owned());
        }
    }
}
