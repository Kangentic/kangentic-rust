//! What the description editor does to its text for a key or a paste: lists, bold, links.
//!
//! Every place in the text is a UTF-16 offset, as a text area counts them. The functions only say what to
//! change. [`apply_textarea_edit`] does it, through a [`TextArea`] the screen gives.

use std::sync::LazyLock;

use kangentic_shared_domain::js::{length, parse_int, trim};
use kangentic_shared_types::Number;
use regex::Regex;
use serde::Serialize;

use kangentic_markdown::js::{is_space, pattern};

/// Text to put in place of a range, and what is selected after it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkdownEdit {
    pub replace_start: usize,
    pub replace_end: usize,
    pub insert: String,
    pub selection_start: usize,
    pub selection_end: usize,
}

/// `- `, `* `, `+ `, `1. ` or `1) `, with its indent and a task's checkbox.
static LIST_MARKER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A(S*)([-*+]|[0-9]+[.)])(S+)(\[[ xX]\]S*)?"));
const INDENT_UNIT: &str = "  ";

/// A text as a text area sees it.
struct Units(Vec<u16>);

const LINE_FEED: u16 = 10;

impl Units {
    fn new(text: &str) -> Self {
        Self(text.encode_utf16().collect())
    }

    const fn len(&self) -> usize {
        self.0.len()
    }

    /// `slice(start, end)`. Half an emoji at a cut becomes U+FFFD.
    fn slice(&self, start: usize, end: usize) -> String {
        let end = end.min(self.len());
        String::from_utf16_lossy(self.0.get(start..end).unwrap_or_default())
    }

    /// The start of the line `caret` is on.
    ///
    /// Kept from the original: at the very start of a text that opens with an empty line, the answer is 1.
    fn line_start(&self, caret: usize) -> usize {
        let searched = &self.0[..caret.max(1).min(self.len())];
        searched
            .iter()
            .rposition(|&unit| unit == LINE_FEED)
            .map_or(0, |line_break| line_break + 1)
    }

    fn line_end(&self, from: usize) -> usize {
        let rest = self.0.get(from..).unwrap_or_default();
        rest.iter()
            .position(|&unit| unit == LINE_FEED)
            .map_or(self.len(), |line_break| from + line_break)
    }
}

/// Enter in a list: the next item, or the end of the list when the item is empty.
#[must_use]
pub fn continue_list_on_enter(value: &str, caret: usize) -> Option<MarkdownEdit> {
    let units = Units::new(value);
    let line_start = units.line_start(caret);
    let line_end = units.line_end(caret);
    let line = units.slice(line_start, line_end);
    let marker = LIST_MARKER.captures(&line)?;
    if trim(&line[marker[0].len()..]).is_empty() {
        return Some(MarkdownEdit {
            replace_start: line_start,
            replace_end: line_end,
            insert: String::new(),
            selection_start: line_start,
            selection_end: line_start,
        });
    }
    let next_marker = match marker[2].strip_suffix(['.', ')']) {
        Some(digits) => {
            let next = Number::new(parse_int(digits).unwrap_or(f64::NAN) + 1.0);
            format!("{next}{}", &marker[2][digits.len()..])
        }
        None => marker[2].to_owned(),
    };
    let checkbox = if marker.get(4).is_some() { "[ ] " } else { "" };
    let insert = format!("\n{}{next_marker}{}{checkbox}", &marker[1], &marker[3]);
    let selection = caret + length(&insert);
    Some(MarkdownEdit {
        replace_start: caret,
        replace_end: caret,
        insert,
        selection_start: selection,
        selection_end: selection,
    })
}

/// Tab in a list, or Shift+Tab with `outdent`: moves every selected line by two spaces.
#[must_use]
pub fn indent_list_selection(
    value: &str,
    start: usize,
    end: usize,
    outdent: bool,
) -> Option<MarkdownEdit> {
    let units = Units::new(value);
    let range_start = units.line_start(start);
    let range_end = units.line_end(start.max(end));
    let first_line = units.slice(range_start, units.line_end(range_start));
    if !LIST_MARKER.is_match(&first_line) {
        return None;
    }
    let covered = units.slice(range_start, range_end);
    let mut rewritten = Vec::new();
    let mut lines = Vec::new();
    for line in covered.split('\n') {
        let kept = match line.strip_prefix(' ') {
            Some(rest) if outdent => rest.strip_prefix(' ').unwrap_or(rest),
            _ => line,
        };
        let indent = if outdent || line.is_empty() {
            ""
        } else {
            INDENT_UNIT
        };
        rewritten.push(format!("{indent}{kept}"));
        lines.push((
            length(line).cast_signed(),
            (indent.len() + kept.len()).cast_signed() - line.len().cast_signed(),
        ));
    }
    if lines.iter().all(|&(_, delta)| delta == 0) {
        return None;
    }
    let moved = |offset: usize| {
        let within = remap_offset(offset.cast_signed() - range_start.cast_signed(), &lines);
        range_start.saturating_add_signed(within)
    };
    Some(MarkdownEdit {
        replace_start: range_start,
        replace_end: range_end,
        insert: rewritten.join("\n"),
        selection_start: moved(start),
        selection_end: moved(end),
    })
}

/// Where a place in the old lines is in the new ones. `lines` holds each line's old length and its change.
fn remap_offset(offset: isize, lines: &[(isize, isize)]) -> isize {
    let mut old_start = 0;
    let mut new_start = 0;
    for &(line_length, delta) in lines {
        if offset <= old_start + line_length {
            let within = offset - old_start + delta;
            return new_start + if delta < 0 { within.max(0) } else { within };
        }
        new_start += line_length + delta + 1;
        old_start += line_length + 1;
    }
    new_start
}

/// Puts `marker` (`**`, `_`) around the selection, or takes it away when it is there.
#[must_use]
pub fn toggle_wrap(value: &str, start: usize, end: usize, marker: &str) -> MarkdownEdit {
    let units = Units::new(value);
    let marker_length = length(marker);
    let selected = units.slice(start, end);
    let is_wrapped = start != end
        && units.slice(start.saturating_sub(marker_length), start) == marker
        && units.slice(end, end + marker_length) == marker;
    if is_wrapped {
        return MarkdownEdit {
            replace_start: start - marker_length,
            replace_end: end + marker_length,
            insert: selected,
            selection_start: start - marker_length,
            selection_end: end - marker_length,
        };
    }
    MarkdownEdit {
        replace_start: start,
        replace_end: end,
        selection_start: start + marker_length,
        selection_end: start + marker_length + length(&selected),
        insert: format!("{marker}{selected}{marker}"),
    }
}

/// Makes the selection a link's text and puts the caret where the address goes. With nothing selected the
/// caret goes where the text does.
#[must_use]
pub fn link_selection(value: &str, start: usize, end: usize) -> MarkdownEdit {
    let selected = Units::new(value).slice(start, end);
    let caret = if start == end {
        start + 1
    } else {
        start + 1 + length(&selected) + 2
    };
    MarkdownEdit {
        replace_start: start,
        replace_end: end,
        insert: format!("[{selected}]()"),
        selection_start: caret,
        selection_end: caret,
    }
}

static ABSOLUTE_URL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A[A-Za-z][A-Za-z0-9+.\-]*://N+\z"));

#[must_use]
pub fn is_single_line_absolute_url(text: &str) -> bool {
    let trimmed = trim(text);
    !trimmed.contains(is_space) && ABSOLUTE_URL.is_match(trimmed)
}

/// A URL pasted over selected text links that text.
#[must_use]
pub fn link_from_pasted_url(
    value: &str,
    start: usize,
    end: usize,
    pasted: &str,
) -> Option<MarkdownEdit> {
    if start == end || !is_single_line_absolute_url(pasted) {
        return None;
    }
    let selected = Units::new(value).slice(start, end);
    let insert = format!("[{selected}]({})", trim(pasted));
    let caret = start + length(&insert);
    Some(MarkdownEdit {
        replace_start: start,
        replace_end: end,
        insert,
        selection_start: caret,
        selection_end: caret,
    })
}

static STRUCTURAL_HTML_TAG: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i-u)<(?:a|h[1-6]|ul|ol|li|pre|code|table|blockquote|strong|b|em|i)\b")
});

/// Whether pasted HTML holds structure that its plain text would lose.
#[must_use]
pub fn should_convert_pasted_html(html: &str) -> bool {
    STRUCTURAL_HTML_TAG.is_match(html)
}

/// The text area an edit goes to. Offsets are the browser's own.
pub trait TextArea {
    fn focus(&self);
    fn value(&self) -> String;
    fn set_selection_range(&self, start: usize, end: usize);
    /// `document.execCommand('insertText')`, which keeps undo working. False when it did nothing.
    fn insert_text(&self, text: &str) -> bool;
    /// `document.execCommand('delete')`.
    fn delete_selection(&self) -> bool;
    /// Focuses and selects on the next frame, once the screen has drawn the new value.
    fn select_on_next_frame(&self, start: usize, end: usize);
}

/// Does an edit. `on_change` gets the new value only when the browser's own command did nothing.
pub fn apply_textarea_edit(
    textarea: &impl TextArea,
    edit: &MarkdownEdit,
    on_change: impl FnOnce(String),
) {
    textarea.focus();
    // `delete` with nothing selected would take the character before the caret.
    if edit.insert.is_empty() && edit.replace_start == edit.replace_end {
        textarea.set_selection_range(edit.selection_start, edit.selection_end);
        return;
    }
    textarea.set_selection_range(edit.replace_start, edit.replace_end);
    let applied = if edit.insert.is_empty() {
        textarea.delete_selection()
    } else {
        textarea.insert_text(&edit.insert)
    };
    if applied {
        textarea.set_selection_range(edit.selection_start, edit.selection_end);
        return;
    }
    let units = Units::new(&textarea.value());
    let before = units.slice(0, edit.replace_start);
    let after = units.slice(edit.replace_end, units.len());
    on_change(format!("{before}{}{after}", edit.insert));
    textarea.select_on_next_frame(edit.selection_start, edit.selection_end);
}
