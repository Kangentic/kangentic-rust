//! Claims that fail no test, because Dioxus catches the panic of whatever is drawn.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::crates::{RustCrate, RustFile};
use super::functions::{FN, IS_TEST, attributes_from, body_of, closing};
use crate::patterns::pattern;
use crate::rust_code::blank;

/// `assert!` and its kin, and the methods of a recorded case. A `panic!` may be there on purpose, to see what is drawn after it.
static CLAIM: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?-u:\b)(?:debug_)?assert(?:_eq|_ne|_matches)?\s*!|\.\s*assert_(?-u:\w)+\s*\(")
});
static DRAWS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"->\s*(?:(?-u:\w)+\s*::\s*)*Element\s*(?:where(?-u:\b)[^{]*)?$"));
/// What runs a closure while something is drawn: the start of a hook, and a page whose component has no name.
static TAKES_DRAWN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?-u:\b)(?:use_hook(?:_with_cleanup)?|VirtualDom\s*::\s*new(?:_with_props)?)\s*(?:::\s*<[^(;]*>\s*)?\(",
    )
});

/// The parts of the code that run while something is drawn: a component, a hook of our own, and what `TAKES_DRAWN` is given.
fn drawn_parts(code: &str) -> Vec<Range<usize>> {
    let functions = FN.captures_iter(code).filter_map(|found| {
        let start = found.get(0)?.start();
        let open = body_of(code, start)?;
        let signature = &code[start..open];
        // A function that gives a closure to draw with draws nothing itself.
        let is_component = DRAWS.is_match(signature) && !signature.contains("-> impl ");
        let is_test = IS_TEST.is_match(&code[attributes_from(code, start)..start]);
        let is_drawn = !is_test && (is_component || found[1].starts_with("use_"));
        is_drawn.then(|| open..closing(code, open))
    });
    let given = TAKES_DRAWN.find_iter(code).map(|call| {
        let open = call.end() - 1;
        open..closing(code, open)
    });
    functions.chain(given).collect()
}

fn claims_of(file: &RustFile) -> Vec<String> {
    let text = file.text.as_str();
    if !text.contains("assert")
        || !["Element", "use_", "VirtualDom"]
            .iter()
            .any(|word| text.contains(word))
    {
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
