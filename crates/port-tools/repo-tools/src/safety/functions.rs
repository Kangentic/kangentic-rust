//! Every function of a file, with what it does itself and the names it uses.

use std::sync::LazyLock;

use indexmap::IndexSet;
use regex::Regex;

use super::crates::RustFile;
use crate::patterns::pattern;
use crate::rust_code::{angle_end, blank, is_word};

static STARTS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?-u:\b)(?:(?-u:\w)*Command(?:Builder)?\s*::\s*new|CreateProcess(?:AsUser)?[AW]?|ShellExecute(?:Ex)?[AW]?|spawn_command|posix_spawnp?|execvp?e?)\s*\(",
    )
});
static STARTS_GIT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"^[^(]*\(\s*"git(?:\.exe)?"\s*\)"#));
static ENDS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?-u:\b)(?:TerminateProcess|TerminateJobObject|GenerateConsoleCtrlEvent)\s*\(|(?-u:\b)(?:libc|nix|signal)\s*::\s*(?:(?-u:\w)+\s*::\s*)*kill(?:pg)?\s*\(",
    )
});
/// `Fence` of run-guard is the door that every end goes through. A function may keep it in a variable first.
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?-u:\b)Fence\s*::\s*(?:here|around)\s*\("));
static ENDS_BY_FENCE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\.\s*(?:end|end_held|hold_tree|signal|signal_group)\s*\("));
/// A trait's own `kill` is fine, and so is a fake's. These count only beside a library that has a real one.
static ENDS_BY_METHOD: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\.\s*(?:kill|kill_with|start_kill)\s*\("));
static REAL_PROCESS_LIBRARY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?-u:\b)(?:sysinfo|portable_pty|OpenProcess)(?-u:\b)"));
/// The strings count only in a test itself, because `"::"` is also what a Rust path is split at.
static EVERY_ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?-u:\b)(?:UNSPECIFIED|INADDR_ANY)(?-u:\b)"));
static EVERY_ADDRESS_TEXT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#""(?:0\.0\.0\.0|\[::\]|::)(?::[0-9]+)?""#));

static IMPL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)impl(?-u:\b)([^{;]*)\{"));
static WHERE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)where(?-u:\b)"));
static FOR: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)for(?-u:\b)"));
static TYPE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^[\s&]*(?:mut\s+|dyn\s+)?(?:(?-u:\w)+\s*::\s*)*((?-u:\w)+)"));
pub(super) static FN: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?-u:\b)fn\s+((?-u:\w)+)"));
pub(super) static IS_TEST: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"#\[\s*(?:(?-u:\w)+\s*::\s*)*(?:test|rstest|test_case)(?-u:\b)"));
static IS_IGNORED: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"#\[\s*(?:ignore(?-u:\b)|cfg_attr(?-u:\b)[^\]]*(?-u:\b)ignore(?-u:\b))")
});
/// Three words in the line of the comment itself. Those of the next line can be code.
static SAYS_WHY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"//[ \t]*runs-here:[ \t]*\S+[ \t]+\S+[ \t]+\S+"));

/// The names that a piece of code has in it.
#[derive(Debug, Default)]
pub struct Used {
    pub words: IndexSet<String>,
    /// Those that a bracket follows, as in `reap(`. A method, as in `.reap(`, is none of them.
    pub called: IndexSet<String>,
}

impl Used {
    fn of(code: &str) -> Self {
        let mut used = Self::default();
        let bytes = code.as_bytes();
        let mut index = 0;
        while index < bytes.len() {
            if !is_word(bytes[index]) {
                index += 1;
                continue;
            }
            let length = bytes[index..]
                .iter()
                .take_while(|byte| is_word(**byte))
                .count();
            let word = &code[index..index + length];
            let is_method = index > 0 && bytes[index - 1] == b'.';
            if !is_method && code[index + length..].trim_start().starts_with('(') {
                used.called.insert(word.to_owned());
            }
            used.words.insert(word.to_owned());
            index += length;
        }
        used
    }
}

#[derive(Debug)]
pub struct Function<'file> {
    pub file: &'file str,
    pub line: usize,
    pub name: String,
    /// The type whose method it is.
    pub owner: Option<String>,
    pub used: Used,
    pub is_test: bool,
    pub is_ignored: bool,
    pub says_why: bool,
    /// It listens on every network address itself.
    pub listens: bool,
    /// It starts or ends a process itself.
    pub is_direct: bool,
}

/// Behind the brace or the round bracket that closes the one at `open`.
pub fn closing(code: &str, open: usize) -> usize {
    let (opens, closes) = if code.as_bytes().get(open) == Some(&b'(') {
        (b'(', b')')
    } else {
        (b'{', b'}')
    };
    let mut depth = 0_i32;
    for (index, byte) in code.bytes().enumerate().skip(open) {
        if byte == opens {
            depth += 1;
        } else if byte == closes {
            depth -= 1;
            if depth == 0 {
                return index + 1;
            }
        }
    }
    code.len()
}

/// Where the attributes of the function that begins at `start` can begin.
pub(super) fn attributes_from(code: &str, start: usize) -> usize {
    code[..start].rfind([';', '{', '}']).map_or(0, |at| at + 1)
}

/// `impl<T> Trait for System<T> where ...` gives `System`.
fn implemented_type(header: &str) -> Option<String> {
    let header = header.trim_start();
    let after = if header.starts_with('<') {
        angle_end(header)
    } else {
        0
    };
    let target = WHERE.split(&header[after..]).next()?;
    let target = FOR.split(target).last()?;
    Some(TYPE.captures(target)?[1].to_owned())
}

/// Where the body of the function that begins at `start` opens. One without a body has none.
pub(super) fn body_of(code: &str, start: usize) -> Option<usize> {
    let mut depth = 0_i32;
    for (index, byte) in code.bytes().enumerate().skip(start) {
        match byte {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'{' if depth == 0 => return Some(index),
            b';' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

pub fn functions_of(file: &RustFile) -> Vec<Function<'_>> {
    let text = file.text.as_str();
    let (code, _) = blank(text);
    let blocks = IMPL.captures_iter(&code).filter_map(|found| {
        let open = found.get(0)?.end() - 1;
        let header = found.get(1)?.as_str();
        Some((open..closing(&code, open), implemented_type(header)))
    });
    let blocks: Vec<_> = blocks.collect();
    let ends_by_method = REAL_PROCESS_LIBRARY.is_match(&code);
    let mut functions = Vec::new();
    let (mut line, mut counted) = (1, 0);
    for found in FN.captures_iter(&code) {
        let Some(start) = found.get(0).map(|found| found.start()) else {
            continue;
        };
        let Some(open) = body_of(&code, start) else {
            continue;
        };
        line += text.as_bytes()[counted..start]
            .iter()
            .filter(|byte| **byte == b'\n')
            .count();
        counted = start;
        let before = attributes_from(&code, start);
        let attributes = &code[before..start];
        let end = closing(&code, open);
        let body = &code[open..end];
        let starts = STARTS
            .find_iter(body)
            .any(|call| !STARTS_GIT.is_match(&text[open + call.start()..end]));
        let is_test = IS_TEST.is_match(attributes);
        let around = blocks
            .iter()
            .rfind(|(block, _)| block.start < start && start < block.end);
        functions.push(Function {
            file: &file.path,
            line,
            name: found[1].to_owned(),
            owner: around.and_then(|(_, owner)| owner.clone()),
            used: Used::of(body),
            is_test,
            is_ignored: IS_IGNORED.is_match(attributes),
            says_why: SAYS_WHY.is_match(&text[before..start]),
            listens: EVERY_ADDRESS.is_match(body)
                || (is_test && EVERY_ADDRESS_TEXT.is_match(&text[open..end])),
            is_direct: starts
                || ENDS.is_match(body)
                || (FENCE.is_match(body) && ENDS_BY_FENCE.is_match(body))
                || (ends_by_method && ENDS_BY_METHOD.is_match(body)),
        });
    }
    functions
}
