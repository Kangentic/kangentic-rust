//! Which program a shell says it cannot find, told as a fixed word.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::paths::build_spawn_clear_prelude;
use kangentic_shared_domain::js;

use super::{
    POSIX_NOT_FOUND_SHAPES, QUOTED_TERM_SHAPES, TypedInput, class_of_line, deciding_lines_of,
    pattern,
};
use crate::words::words;

words! {
    /// `UnrecognizedTerm`: where the word that cmd or PowerShell does not know comes from.
    pub enum UnrecognizedTerm {
        Head = "head",
        HeadTail = "head_tail",
        LinePiece = "line_piece",
        Prelude = "prelude",
        ShimProgram = "shim_program",
        Other = "other",
    }
}

words! {
    /// `MissingProgram`: which program a POSIX shell does not find.
    pub enum MissingProgram {
        Node = "node",
        Head = "head",
        Other = "other",
    }
}

static SINGLE_QUOTED: LazyLock<JsRegex> = pattern!(r"^'((?:[^']|'')*)'");
static CALL_OPERATOR: LazyLock<JsRegex> = pattern!(r"^&\s+");
static POSIX_LINE_PRELUDE: LazyLock<JsRegex> = pattern!(
    r#"^clear; (?:export [A-Za-z_][A-Za-z0-9_]*=(?:'(?:[^']|'\\'')*'|"(?:[^"\\]|\\.)*"|[^\s;]*); )*"#
);
static PATH_SEPARATORS: LazyLock<JsRegex> = pattern!(r"[\\/]+");

/// How cmd shows a term with the quotes it was typed in.
fn without_cmd_quotes(term: &str) -> &str {
    term.trim_matches('"')
}

/// A console breaks a long line anywhere, so spaces say nothing.
fn without_spaces(text: &str) -> String {
    text.replace(js::is_space, "")
}

fn names_shim_program(term: &str, typed: TypedInput<'_>) -> bool {
    let comparable = |program: &str| {
        PATH_SEPARATORS
            .replace_all(&without_spaces(program), "\\")
            .to_lowercase()
    };
    let wanted = comparable(term);
    let programs = typed.shim_programs.map(|read| read()).unwrap_or_default();
    programs.iter().any(|program| comparable(program) == wanted)
}

/// The term the line that decides the class names, when it is a line of one of these shapes.
fn term_of_deciding_line(
    raw_scrollback: &str,
    shapes: &[JsRegex],
    typed: TypedInput<'_>,
) -> Option<String> {
    for line in deciding_lines_of(raw_scrollback, typed) {
        if let Some(named) = shapes.iter().find_map(|shape| shape.captures(&line)) {
            return named.get(1).map(|term| term.as_str().to_owned());
        }
        if class_of_line(&line, typed).is_some() {
            return None;
        }
    }
    None
}

fn windows_clear_prelude_of(typed_line: &str) -> &'static str {
    let preludes = ["powershell", "cmd.exe"].map(build_spawn_clear_prelude);
    preludes
        .into_iter()
        .find(|prelude| typed_line.starts_with(prelude))
        .unwrap_or_default()
}

/// The program a typed line starts, and where in the line it ends.
struct Head {
    text: String,
    end: usize,
}

fn head_at(typed_line: &str, start: usize) -> Option<Head> {
    let rest = &typed_line[start..];
    if let Some(quoted) = rest.strip_prefix('"') {
        let length = quoted.find('"')?;
        return Some(Head {
            text: quoted[..length].to_owned(),
            end: start + length + 2,
        });
    }
    if rest.starts_with('\'') {
        let quoted = SINGLE_QUOTED.captures(rest)?;
        return Some(Head {
            text: quoted.get(1)?.as_str().replace("''", "'"),
            end: start + quoted.get(0)?.end(),
        });
    }
    let length = rest.find(js::is_space).unwrap_or(rest.len());
    (length > 0).then(|| Head {
        text: rest[..length].to_owned(),
        end: start + length,
    })
}

fn typed_line_head_of(typed_line: &str) -> Option<Head> {
    let start = windows_clear_prelude_of(typed_line).len();
    let operator = CALL_OPERATOR
        .group(&typed_line[start..], 0)
        .map_or(0, str::len);
    head_at(typed_line, start + operator)
}

fn posix_typed_line_head_of(typed_line: &str) -> Option<String> {
    let prelude = POSIX_LINE_PRELUDE.group(typed_line, 0)?;
    head_at(typed_line, prelude.len()).map(|head| head.text)
}

/// `unrecognizedTermOf(rawScrollback, typedLine, typed)`
#[must_use]
pub fn unrecognized_term_of(
    raw_scrollback: &str,
    typed: TypedInput<'_>,
) -> Option<UnrecognizedTerm> {
    let typed_line = typed.typed_line()?;
    let quoted_term = term_of_deciding_line(raw_scrollback, &QUOTED_TERM_SHAPES, typed)?;
    let term = without_spaces(without_cmd_quotes(&quoted_term));
    if term.is_empty() {
        return None;
    }
    let prelude = windows_clear_prelude_of(typed_line);
    let head = typed_line_head_of(typed_line);
    let head_text = head.as_ref().map(|head| without_spaces(&head.text));
    let after_head = head.map_or(prelude.len(), |head| head.end);
    Some(if head_text.as_ref() == Some(&term) {
        UnrecognizedTerm::Head
    } else if without_spaces(&typed_line[after_head..]).contains(&term) {
        UnrecognizedTerm::LinePiece
    } else if prelude.contains(&term) {
        UnrecognizedTerm::Prelude
    } else if head_text.is_some_and(|head| head.ends_with(&term)) {
        UnrecognizedTerm::HeadTail
    } else if names_shim_program(&term, typed) {
        UnrecognizedTerm::ShimProgram
    } else {
        UnrecognizedTerm::Other
    })
}

fn file_name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn names_node(term: &str) -> bool {
    let name = file_name_of(term);
    name.eq_ignore_ascii_case("node") || name.eq_ignore_ascii_case("node.exe")
}

fn names_head(term: &str, head: &str) -> bool {
    term == head || file_name_of(term) == file_name_of(head)
}

/// `missingProgramOf(rawScrollback, typedLine, typed)`
#[must_use]
pub fn missing_program_of(raw_scrollback: &str, typed: TypedInput<'_>) -> Option<MissingProgram> {
    let named = term_of_deciding_line(raw_scrollback, &POSIX_NOT_FOUND_SHAPES, typed)?;
    let term = js::trim(&named);
    if term.is_empty() {
        return None;
    }
    if names_node(term) {
        return Some(MissingProgram::Node);
    }
    let head = match typed.typed_line() {
        Some(line) => posix_typed_line_head_of(line)
            .or_else(|| typed_line_head_of(line).map(|head| head.text)),
        None => Some(typed.command_head()?.to_owned()),
    };
    let is_head = head.is_some_and(|head| !head.is_empty() && names_head(term, &head));
    Some(if is_head {
        MissingProgram::Head
    } else {
        MissingProgram::Other
    })
}

fn launch_names(term: &str, typed: TypedInput<'_>) -> bool {
    match typed.typed_line() {
        Some(line) => without_spaces(line).contains(&without_spaces(term)),
        None => typed
            .command_head()
            .is_some_and(|head| names_head(term, head)),
    }
}

/// The line refuses a program this launch does not name.
pub(super) fn refuses_foreign_term(line: &str, typed: TypedInput<'_>) -> bool {
    if typed.typed_line().is_none() && typed.command_head().is_none() {
        return false;
    }
    let mut shapes = QUOTED_TERM_SHAPES
        .iter()
        .chain(POSIX_NOT_FOUND_SHAPES.iter());
    let Some(named) = shapes.find_map(|shape| shape.captures(line)) else {
        return false;
    };
    let term = named.get(1).map_or("", |term| js::trim(term.as_str()));
    let term = without_cmd_quotes(term);
    !(term.is_empty()
        || names_node(term)
        || launch_names(term, typed)
        || names_shim_program(term, typed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A shell can say that nothing was not found. That names no program that is missing.
    #[test]
    fn a_blank_name_is_no_missing_program() {
        let typed = TypedInput {
            command_head: Some("claude"),
            ..TypedInput::default()
        };
        assert!(missing_program_of("sh:  : not found\r\n", typed).is_none());
        assert!(missing_program_of("sh: claude: not found\r\n", typed).is_some());
    }
}
