//! Claims that fail no test, because Dioxus catches the panic of whatever is drawn.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::crates::{RustCrate, RustFile};
use super::functions::{FN, body_of, closing_brace};
use crate::patterns::pattern;
use crate::rust_code::blank;

/// `assert!` and its kin, and the methods of a recorded case. A `panic!` may be there on purpose, to see what is drawn after it.
static CLAIM: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?-u:\b)(?:debug_)?assert(?:_eq|_ne|_matches)?\s*!|\.\s*assert_(?-u:\w)+\s*\(")
});
static DRAWS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"->\s*(?:(?-u:\w)+\s*::\s*)*Element\s*(?:where(?-u:\b)[^{]*)?$"));
static HOOK: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?-u:\b)use_hook(?:_with_cleanup)?\s*\("));

/// Behind the bracket that closes the one at `open`.
fn closing_bracket(code: &str, open: usize) -> usize {
    let mut depth = 0_i32;
    for (index, byte) in code.bytes().enumerate().skip(open) {
        depth += match byte {
            b'(' => 1,
            b')' => -1,
            _ => 0,
        };
        if depth == 0 {
            return index + 1;
        }
    }
    code.len()
}

/// The parts of the code that run while something is drawn: a component, a hook of our own and the start of `use_hook`.
fn drawn_parts(code: &str) -> Vec<Range<usize>> {
    let functions = FN.captures_iter(code).filter_map(|found| {
        let start = found.get(0)?.start();
        let open = body_of(code, start)?;
        let is_drawn = found[1].starts_with("use_") || DRAWS.is_match(&code[start..open]);
        is_drawn.then(|| open..closing_brace(code, open))
    });
    let hooks = HOOK.find_iter(code).map(|call| {
        let open = call.end() - 1;
        open..closing_bracket(code, open)
    });
    functions.chain(hooks).collect()
}

fn claims_of(file: &RustFile) -> Vec<String> {
    let text = file.text.as_str();
    if !text.contains("assert") || !(text.contains("Element") || text.contains("use_")) {
        return Vec::new();
    }
    let (code, _) = blank(text);
    let drawn = drawn_parts(&code);
    let claims = CLAIM.find_iter(&code).map(|claim| claim.start());
    let swallowed = claims.filter(|at| drawn.iter().any(|part| part.contains(at)));
    let line = |at: usize| code[..at].matches('\n').count() + 1;
    let says = |at| {
        let (path, line) = (&file.path, line(at));
        format!(
            "{path}:{line}: this claim runs while something is drawn, where a panic fails no test. Bring the value out and compare it there, or use VirtualDom::in_scope"
        )
    };
    swallowed.map(says).collect()
}

/// Each claim that cannot fail its test, in the crates that draw. In any other crate `use_` is only a name.
pub fn swallowed_claims(crates: &[RustCrate]) -> Vec<String> {
    let draw = crates.iter().filter(|one| one.manifest.contains("dioxus"));
    let files = draw.flat_map(|one| &one.files);
    files.flat_map(claims_of).collect()
}
