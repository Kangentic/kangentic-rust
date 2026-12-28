//! What a copy puts on the clipboard: plain text, and the same with its colors. Parts of `viewModelImpl.js` and
//! `textToHtmlTokenizer.js`.

use std::fmt::Write as _;

use super::characters::{SPACE, TAB, is_full_width};
use super::coloring::Coloring;
use super::cursor::Selection;
use super::text::Text;
use crate::ranges::{Position, Range};
use crate::tokens::{Theme, TokenStyle};

/// Past this many characters a copy has no colors.
const MOST_WITH_COLORS: usize = 65_536;

/// The computer the page runs on, for what monaco does in another way there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Windows,
    Mac,
    Linux,
}

impl System {
    /// `EDITOR_FONT_DEFAULTS.fontFamily`
    fn font_family(self) -> &'static str {
        match self {
            Self::Windows => "Consolas, 'Courier New', monospace",
            Self::Mac => "Menlo, Monaco, 'Courier New', monospace",
            Self::Linux => "'Droid Sans Mono', monospace",
        }
    }
}

/// What a copy takes. With nothing selected it takes the whole line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub text: String,
    pub html: Option<String>,
}

fn whole_line(text: &Text, line: usize) -> Range {
    Range::new(
        Position::new(line, 1),
        Position::new(line, text.last_column(line)),
    )
}

/// Reads what the selections copy, one after the other. `font` is the font family of the page, its size and the height of a row.
#[must_use]
pub fn copy(
    text: &Text,
    coloring: &Coloring,
    selections: &[Selection],
    font: (&str, usize, usize),
    system: System,
) -> Copied {
    let line_end = if system == System::Windows {
        "\r\n"
    } else {
        text.line_end()
    };
    let mut ranges: Vec<Range> = selections
        .iter()
        .map(|selection| selection.range())
        .collect();
    ranges.sort_by_key(|range| (range.start, range.end));
    let mut copied = String::new();
    let mut before = None;
    for range in &ranges {
        let line = range.start.line;
        // A line is copied once, however many cursors with nothing selected are in it.
        let is_done = range.is_empty() && before == Some(line);
        if before.is_some() && !is_done {
            // On Windows the pieces have the line ends of there inside, and those of the text between them. Kept.
            copied.push_str(text.line_end());
        }
        before = Some(line);
        if !range.is_empty() {
            copied.push_str(&text.between(*range, line_end));
        } else if !is_done {
            copied.push_str(&text.between(whole_line(text, line), line_end));
            copied.push_str(line_end);
        }
    }
    let html = match &*ranges {
        [range]
            if coloring.language().name() != "plaintext"
                && copied.encode_utf16().count() < MOST_WITH_COLORS =>
        {
            let range = if range.is_empty() {
                whole_line(text, range.start.line)
            } else {
                *range
            };
            Some(with_colors(text, coloring, range, font, system))
        }
        _ => None,
    };
    Copied { text: copied, html }
}

/// `getRichTextToCopy`
fn with_colors(
    text: &Text,
    coloring: &Coloring,
    range: Range,
    (family, size, row_height): (&str, usize, usize),
    system: System,
) -> String {
    let colors = Colors(coloring.theme());
    let usual = system.font_family();
    let family = if family.contains([':', ';', '\\', '/', '<', '>']) || family == usual {
        usual.to_owned()
    } else {
        let mut family = family.replace('"', "'");
        if !family.contains([',', '\'']) && family.contains(['+', ' ']) {
            family = format!("'{family}'");
        }
        format!("{family}, {usual}")
    };
    let mut html = format!(
        "<div style=\"color: {};background-color: {};font-family: {family};font-weight: normal;font-size: {size}px;line-height: {row_height}px;white-space: pre;\">",
        colors.of(1),
        colors.of(2),
    );
    for number in range.start.line..=range.end.line {
        let line = text.line(number);
        if line.is_empty() {
            html.push_str("<br>");
            continue;
        }
        let start = if number == range.start.line {
            range.start.column - 1
        } else {
            0
        };
        let end = if number == range.end.line {
            range.end.column - 1
        } else {
            line.len()
        };
        let writer = LineWriter {
            tab_size: text.tab_size(),
            hard_spaces: system == System::Windows,
            width: 0,
            was_space: true,
        };
        writer.write(
            &mut html,
            line,
            &coloring.tokens(text, number),
            start..end,
            &colors,
        );
    }
    html.push_str("</div>");
    html
}

struct Colors(Theme);

impl Colors {
    fn of(&self, number: u16) -> String {
        let index = usize::from(number).checked_sub(1);
        let color = index.and_then(|index| self.0.colors().get(index));
        color.map_or_else(
            || "#000000".to_owned(),
            |color| format!("#{}", color.to_lowercase()),
        )
    }

    /// `getInlineStyleFromMetadata`
    fn style(&self, style: TokenStyle) -> String {
        let mut css = format!("color: {};", self.of(style.foreground));
        for (is_set, rule) in [
            (style.italic, "font-style: italic;"),
            (style.bold, "font-weight: bold;"),
            (style.underline, "text-decoration: underline;"),
        ] {
            if is_set {
                css.push_str(rule);
            }
        }
        css
    }
}

/// `tokenizeLineToHTML`
struct LineWriter {
    tab_size: usize,
    /// Windows programs drop a space after a space, so every other one is a hard one there.
    hard_spaces: bool,
    /// How many columns are done. Monaco counts them its own way after a tab.
    width: usize,
    was_space: bool,
}

impl LineWriter {
    fn write(
        mut self,
        html: &mut String,
        line: &[u16],
        pieces: &[(usize, TokenStyle)],
        range: std::ops::Range<usize>,
        colors: &Colors,
    ) {
        html.push_str("<div>");
        let mut at = 0;
        for (piece_end, style) in pieces {
            let mut content: Vec<u16> = Vec::new();
            while at < (*piece_end).min(range.end) {
                let unit = line[at];
                self.width += match unit {
                    TAB => 0,
                    _ if is_full_width(unit) => 2,
                    _ => 1,
                };
                if at >= range.start {
                    self.push(&mut content, unit);
                } else if unit == TAB {
                    self.width += self.to_tab_stop();
                }
                at += 1;
            }
            if *piece_end <= range.start {
                continue;
            }
            let content = String::from_utf16_lossy(&content);
            // Writing into a `String` never fails.
            let _ = write!(
                html,
                "<span style=\"{}\">{content}</span>",
                colors.style(*style)
            );
            if *piece_end > range.end || at >= range.end || range.is_empty() {
                break;
            }
        }
        html.push_str("</div>");
    }

    fn to_tab_stop(&self) -> usize {
        self.tab_size - self.width % self.tab_size
    }

    fn push(&mut self, content: &mut Vec<u16>, unit: u16) {
        let written = match unit {
            TAB => {
                let count = self.to_tab_stop();
                self.width += count;
                for _ in 0..count {
                    self.push_space(content);
                }
                return;
            }
            SPACE => return self.push_space(content),
            0x3C => "&lt;",
            0x3E => "&gt;",
            0x26 => "&amp;",
            0 => "&#00;",
            0xFEFF | 0x2028 | 0x2029 | 0x85 => "\u{FFFD}",
            // With no semicolon after it, as in the original.
            0xD => "&#8203",
            _ => {
                content.push(unit);
                self.was_space = false;
                return;
            }
        };
        content.extend(written.encode_utf16());
        self.was_space = false;
    }

    fn push_space(&mut self, content: &mut Vec<u16>) {
        if self.hard_spaces && self.was_space {
            content.extend("&#160;".encode_utf16());
            self.was_space = false;
        } else {
            content.push(SPACE);
            self.was_space = true;
        }
    }
}
