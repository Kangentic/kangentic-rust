//! The lines, commands and words of a batch file.

use std::sync::LazyLock;

use crate::js_regex::JsRegex;
use kangentic_shared_domain::js::trim;

/// What stands between two commands on one line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Separator {
    /// The start or the end of the line.
    None,
    And,
    AndAnd,
    Pipe,
    OrOr,
    Open,
    Close,
}

/// One command of a line.
#[derive(Debug, Clone, Copy)]
pub(super) struct BatchCommand<'line> {
    pub text: &'line str,
    /// What the command comes after.
    pub after: Separator,
    /// What the command comes before.
    pub before: Separator,
    /// How many blocks it is in.
    pub depth: usize,
}

/// `batchCommandsOf(line, depth)`: the commands of a line that starts inside `depth` blocks, and how many it
/// ends in.
pub(super) fn batch_commands_of(line: &str, depth: usize) -> (Vec<BatchCommand<'_>>, usize) {
    // Every character that means something is ASCII, so bytes will do.
    let bytes = line.as_bytes();
    let mut commands = Vec::new();
    let mut current_depth = depth;
    let mut command_start = 0;
    let mut command_depth = depth;
    let mut after = Separator::None;
    let mut quoted = false;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        let start = index;
        index += 1;
        if byte == b'"' {
            quoted = !quoted;
            continue;
        }
        if quoted {
            continue;
        }
        let doubled = bytes.get(index) == Some(&byte);
        let separator = match byte {
            b'^' => {
                index += 1;
                continue;
            }
            b'&' if doubled => Separator::AndAnd,
            b'&' => Separator::And,
            b'|' if doubled => Separator::OrOr,
            b'|' => Separator::Pipe,
            b'(' => Separator::Open,
            b')' => Separator::Close,
            _ => continue,
        };
        if matches!(separator, Separator::AndAnd | Separator::OrOr) {
            index += 1;
        }
        commands.push(BatchCommand {
            text: &line[command_start..start],
            after,
            before: separator,
            depth: command_depth,
        });
        after = separator;
        command_start = index;
        match separator {
            Separator::Open => current_depth += 1,
            Separator::Close => current_depth = current_depth.saturating_sub(1),
            _ => {}
        }
        command_depth = current_depth;
    }
    commands.push(BatchCommand {
        text: &line[command_start..],
        after,
        before: Separator::None,
        depth: command_depth,
    });
    (commands, current_depth)
}

/// `batchWords(text)`
pub(super) fn batch_words(text: &str) -> Vec<&str> {
    static WORDS: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r#""[^"]*"|[&|()]+|[^\s"&|()]+"#, "g"));
    WORDS.all(text)
}

/// `unquoted(word)`
pub(super) fn unquoted(word: &str) -> &str {
    let word = word.strip_prefix('"').unwrap_or(word);
    word.strip_suffix('"').unwrap_or(word)
}

/// `lastCommandWords(text)`: the words after the last operator.
pub(super) fn last_command_words(text: &str) -> Vec<&str> {
    let mut words = batch_words(text);
    let is_operator = |word: &&str| word.bytes().all(|byte| b"&|()".contains(&byte));
    if let Some(operator) = words.iter().rposition(is_operator) {
        words.drain(..=operator);
    }
    if words.first() == Some(&"@") {
        words.remove(0);
    }
    words
}

/// `unquotedCommandsOf(text)`: the text cut at every `&` and `|` outside quotes. A caret means nothing here.
pub(super) fn unquoted_commands_of(text: &str) -> Vec<&str> {
    let mut quoted = false;
    text.split(|character: char| {
        if character == '"' {
            quoted = !quoted;
        }
        !quoted && matches!(character, '&' | '|')
    })
    .map(trim)
    .collect()
}

/// `hasUnquotedPipe(text)`
pub(super) fn has_unquoted_pipe(text: &str) -> bool {
    let mut quoted = false;
    text.chars().any(|character| {
        if character == '"' {
            quoted = !quoted;
        }
        !quoted && character == '|'
    })
}

/// `text.split(/\r?\n/)`
pub(super) fn split_lines(text: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = text.split('\n').collect();
    let ended = lines.len() - 1;
    for line in &mut lines[..ended] {
        *line = line.strip_suffix('\r').unwrap_or(line);
    }
    lines
}

/// `batchLinesOf(content)`: a line that ends in a caret goes on in the next.
pub(super) fn batch_lines_of(content: &str) -> Vec<String> {
    static CONTINUED: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\^\r?\n", "g"));
    let joined = CONTINUED.replace_all(content, "");
    split_lines(&joined).into_iter().map(str::to_owned).collect()
}

/// `COMMENT_LINE`
pub(super) static COMMENT_LINE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^@?\s*(?:rem(?:\s|$)|::)", "i"));

/// `NON_PROGRAM_COMMAND`: one that writes text, or none.
pub(super) static NON_PROGRAM_COMMAND: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^@?\s*(?:echo(?!\w)|rem(?:\s|$)|::)", "i"));

/// A line that passes the shim's arguments on.
#[derive(Debug, Clone, Copy)]
pub(super) struct ProgramLine<'content> {
    pub line: &'content str,
    pub index: usize,
    /// What stands before the arguments, from the last operator.
    pub command: &'content str,
}

impl<'content> ProgramLine<'content> {
    /// The line up to its arguments, and what comes after them.
    pub fn around_arguments(&self) -> (&'content str, &'content str) {
        self.line.rsplit_once("%*").unwrap_or((self.line, ""))
    }
}

/// `programLinesOf(lines)`
pub(super) fn program_lines_of(lines: &[String]) -> Vec<ProgramLine<'_>> {
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let (before_arguments, _) = line.rsplit_once("%*")?;
            let command = unquoted_commands_of(before_arguments).pop().unwrap_or_default();
            let runs = !COMMENT_LINE.is_match(line) && !NON_PROGRAM_COMMAND.is_match(command);
            runs.then_some(ProgramLine { line, index, command })
        })
        .collect()
}
