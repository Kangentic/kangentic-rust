//! Code spans behind backticks that nothing closes.
//!
//! When comrak has looked for the end of a code span in vain, it goes by the backticks it saw last, and so it misses
//! spans that come after the next one: in `` a ``` and `b` or `c` `` the last one stays a text. A backslash before the unclosed backticks keeps it from
//! looking, and shows the same.

use std::collections::HashMap;
use std::ops::Range;

use comrak::nodes::{AstNode, NodeValue, Sourcepos};

/// The places of these backticks in the text, in order. None when comrak has read it right, as it has nearly always.
pub(crate) fn unclosed_ticks<'a>(root: &'a AstNode<'a>, text: &str, lines: &[&str]) -> Vec<usize> {
    let mut ticks = Vec::new();
    let mut starts = None;
    for node in root.descendants().filter(|node| shows_ticks(node)) {
        let starts = starts.get_or_insert_with(|| line_starts(lines));
        ticks.extend(unclosed_in(node, text, starts).unwrap_or_default());
    }
    ticks.sort_unstable();
    ticks.dedup();
    ticks
}

/// Those of one paragraph, heading or cell. None when comrak names a place that the text does not have.
fn unclosed_in<'a>(node: &'a AstNode<'a>, text: &str, starts: &[usize]) -> Option<Vec<usize>> {
    let place = place_of(starts, node.data().sourcepos)?;
    let mut part = text.get(place.clone())?.as_bytes().to_vec();
    let others = node
        .descendants()
        .filter_map(|node| other_ticks(node, starts));
    for other in others {
        let inside = other.start.saturating_sub(place.start)..other.end.saturating_sub(place.start);
        if let Some(bytes) = part.get_mut(inside) {
            bytes.fill(b' ');
        }
    }
    let ticks = unclosed(&part).into_iter();
    Some(ticks.map(|tick| place.start + tick).collect())
}

/// Whether text with a backtick stands in a paragraph, a heading or a cell.
fn shows_ticks<'a>(node: &'a AstNode<'a>) -> bool {
    matches!(
        node.data().value,
        NodeValue::Paragraph | NodeValue::Heading(_) | NodeValue::TableCell
    ) && node
        .descendants()
        .any(|inner| matches!(&inner.data().value, NodeValue::Text(text) if text.contains('`')))
}

fn line_starts(lines: &[&str]) -> Vec<usize> {
    let mut next = 0;
    let start = |line: &&str| {
        let start = next;
        next += line.len();
        start
    };
    lines.iter().map(start).collect()
}

/// Where a node is in the text.
fn place_of(starts: &[usize], place: Sourcepos) -> Option<Range<usize>> {
    let start =
        starts.get(place.start.line.checked_sub(1)?)? + place.start.column.checked_sub(1)?;
    let end = starts.get(place.end.line.checked_sub(1)?)? + place.end.column;
    Some(start..end)
}

/// Where backticks belong to something else than code: in a tag, and in the address of a link or picture.
fn other_ticks<'a>(node: &'a AstNode<'a>, starts: &[usize]) -> Option<Range<usize>> {
    let place = place_of(starts, node.data().sourcepos)?;
    match &node.data().value {
        NodeValue::HtmlInline(_) => Some(place),
        NodeValue::Link(_) | NodeValue::Image(_) => {
            let shown = node.last_child()?.data().sourcepos;
            Some(place_of(starts, shown)?.end..place.end)
        }
        _ => None,
    }
}

/// The backticks that nothing closes, when two code spans come after them.
fn unclosed(bytes: &[u8]) -> Vec<usize> {
    let run_at = |at: usize| bytes[at..].iter().take_while(|&&byte| byte == b'`').count();
    let mut runs: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut at = 0;
    while at < bytes.len() {
        let length = run_at(at);
        if length > 0 {
            runs.entry(length).or_default().push(at);
        }
        at += length.max(1);
    }
    let mut ticks = Vec::new();
    let mut spans_after = 0;
    let mut at = 0;
    while at < bytes.len() {
        let length = run_at(at);
        if length == 0 {
            // What a backslash stands before opens nothing.
            at += if bytes[at] == b'\\' { 2 } else { 1 };
            continue;
        }
        let end = at + length;
        let closing = runs.get(&length).and_then(|places| {
            let next = places.partition_point(|&place| place < end);
            places.get(next)
        });
        if let Some(closing) = closing {
            spans_after += usize::from(!ticks.is_empty());
            at = closing + length;
        } else {
            ticks.extend(at..end);
            at = end;
        }
    }
    if spans_after < 2 {
        ticks.clear();
    }
    ticks
}

#[cfg(test)]
mod tests {
    fn unclosed(text: &str) -> Vec<usize> {
        super::unclosed(text.as_bytes())
    }

    #[test]
    fn only_what_hides_a_later_span_is_named() {
        let none: [usize; 0] = [];
        for harmless in [
            "",
            "a",
            "`a` `b`",
            "a ``` b",
            "a ``` `b`",
            "`a` `b` ```",
            "\\``` `b` `c",
        ] {
            assert_eq!(unclosed(harmless), none, "{harmless}");
        }
        assert_eq!(unclosed("a ``` `b` `c`"), [2, 3, 4]);
        assert_eq!(unclosed("`` ``` ``d`` `e` `f`"), [10, 11]);
        assert_eq!(unclosed("``` ``b`c`` `d`"), [0, 1, 2]);
        assert_eq!(unclosed("\\`` `b``` `c` `"), none);
        assert_eq!(
            unclosed("\u{4e2d}``` `b` `c` ````"),
            [3, 4, 5, 15, 16, 17, 18]
        );
    }
}
