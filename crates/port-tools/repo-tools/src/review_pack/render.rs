//! Writes the lines of a changed file: a mark, the number of the line in five places, a tab and the text.

use std::collections::{HashMap, HashSet};

use super::change::Hunk;

/// Two windows closer than this become one, because the line that tells of a gap costs a line too.
const MERGED_GAP: usize = 5;

/// The first and the last line that are shown.
pub type Window = (usize, usize);

pub struct Rendered {
    pub text: String,
    /// Finders go to a line by its number, so this is what was written, removed lines and gaps included.
    pub lines: usize,
}

fn rendered(parts: &[String]) -> Rendered {
    Rendered {
        text: parts.join("\n"),
        lines: parts.len(),
    }
}

fn removed(parts: &mut Vec<String>, lines: &[String]) {
    parts.extend(lines.iter().map(|text| format!("-     \t{text}")));
}

fn gap(parts: &mut Vec<String>, from: usize, to: usize) {
    if to >= from {
        let count = to + 1 - from;
        parts.push(format!(
            "      ..... {count} unchanged lines omitted ({from}-{to}) ....."
        ));
    }
}

/// The changed places with `context` lines around each.
pub fn windows(hunks: &[Hunk], total: usize, context: usize) -> Vec<Window> {
    let mut places: Vec<Window> = hunks
        .iter()
        .map(|hunk| {
            // Nothing is left of a pure deletion, so it is shown where it was.
            let end = hunk.new_start + hunk.new_length.saturating_sub(1);
            (
                hunk.new_start.saturating_sub(context).max(1),
                (end + context).min(total),
            )
        })
        .filter(|(start, end)| end >= start)
        .collect();
    places.sort_by_key(|(start, _)| *start);
    let mut merged: Vec<Window> = Vec::new();
    for (start, end) in places {
        match merged.last_mut() {
            Some(last) if start <= last.1 + MERGED_GAP => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
}

/// These windows of a file. A removed line stands above the one that came for it, or where it was.
pub fn body(lines: &[String], hunks: &[Hunk], windows: &[Window]) -> Rendered {
    let mut added = HashSet::new();
    let mut removed_above: HashMap<usize, Vec<String>> = HashMap::new();
    for hunk in hunks {
        added.extend(hunk.new_start..hunk.new_start + hunk.new_length);
        let above = hunk.new_start + usize::from(hunk.new_length == 0);
        removed_above
            .entry(above)
            .or_default()
            .extend(hunk.removed.iter().cloned());
    }
    let above = |number: usize| removed_above.get(&number).map_or(&[][..], Vec::as_slice);
    let mut parts = Vec::new();
    let mut shown = 0;
    for &(start, end) in windows {
        gap(&mut parts, shown + 1, start - 1);
        for (number, text) in (start..=end).zip(&lines[start - 1..]) {
            removed(&mut parts, above(number));
            let mark = if added.contains(&number) { '+' } else { ' ' };
            parts.push(format!("{mark}{number:>5}\t{text}"));
        }
        shown = end;
    }
    if shown == lines.len() {
        // Below the last line, in a file that does not end with a line feed.
        removed(&mut parts, above(shown + 1));
    }
    gap(&mut parts, shown + 1, lines.len());
    rendered(&parts)
}

/// The changed lines alone, of a file that is deleted or too large.
pub fn hunks_only(hunks: &[Hunk]) -> Rendered {
    let mut parts = Vec::new();
    let mut shown = 0;
    for hunk in hunks {
        let before = if hunk.new_length > 0 {
            hunk.new_start.saturating_sub(1)
        } else {
            hunk.new_start
        };
        gap(&mut parts, shown + 1, before);
        removed(&mut parts, &hunk.removed);
        for (number, text) in (hunk.new_start..).zip(&hunk.added) {
            parts.push(format!("+{number:>5}\t{text}"));
        }
        shown = before + hunk.new_length;
    }
    rendered(&parts)
}
