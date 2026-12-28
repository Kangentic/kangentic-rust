//! Takes `<https://a.example/a_b>` out of the way before the marks around it are stripped. One inside code,
//! HTML or a link's destination is not an address of its own, and stays where it is.

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::{char_at, comparison_end, is_space_at, next_line_start, rule_end};
use crate::js::{is_space, pattern};

/// Stands before the number of an address that was taken out. One the text holds itself is doubled.
pub(super) const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';
pub(super) static PLACE: LazyLock<Regex> =
    LazyLock::new(|| pattern("\u{e000}(?:\u{e000}|([0-9]+)\u{e001})"));

/// Covers a line of indented code. One byte, so that places in the text stay the same.
const COVER: &str = "\u{1}";

/// Whether `<http://` or `<https://` starts at `at`.
pub(super) fn starts_web_address(text: &str, at: usize) -> bool {
    let rest = text.as_bytes().get(at..).unwrap_or_default();
    [&b"<http://"[..], b"<https://"].iter().any(|start| {
        rest.get(..start.len())
            .is_some_and(|rest| rest.eq_ignore_ascii_case(start))
    })
}

/// An address between angle brackets, the first of them at `at`.
fn web_address(text: &str, at: usize) -> Option<Range<usize>> {
    if !starts_web_address(text, at) {
        return None;
    }
    let is_part = |character: char| {
        !is_space(character) && !matches!(character, '<' | '>' | '\0'..='\u{1f}' | '\u{7f}')
    };
    let host = at + text[at..].find("//")? + 2;
    let first = char_at(text, host)?;
    let end = host + text[host..].find(|character| !is_part(character))?;
    let is_address =
        end > host && !matches!(first, '/' | '?' | '#') && text[end..].starts_with('>');
    is_address.then_some(at + 1..end)
}

/// `output` with a numbered mark in place of each address, which goes to `addresses`. `text` is what
/// `output` was before its horizontal rules went.
pub(super) fn protect(output: &str, text: &str, addresses: &mut Vec<String>) -> String {
    let mut result = Protected {
        text: output,
        copied: 0,
        result: String::with_capacity(output.len()),
    };
    if !needs_tokens(output) {
        let scan = covered(text, output);
        let mut from = 0;
        while let Some(start) = scan
            .get(from..)
            .and_then(|rest| rest.find('<'))
            .map(|at| from + at)
        {
            if let Some(address) = web_address(&scan, start) {
                from = address.end + 1;
                result.take_out(&scan[address], start, addresses);
            } else {
                from = scan[start..]
                    .find('>')
                    .map_or(scan.len(), |at| start + at + 1);
            }
        }
        return result.finish();
    }

    let has_lone_return = text
        .match_indices('\r')
        .any(|(at, _)| !text[at + 1..].starts_with('\n'));
    let mut code = (!has_lone_return).then(|| CodeLines::new(text));
    let last_candidate = (0..text.len())
        .filter(|&at| starts_web_address(text, at))
        .filter(|&at| {
            code.as_mut()
                .is_none_or(|code| code.end_of_code(at).is_none())
        })
        .last();
    let Some(last_candidate) = last_candidate else {
        return result.finish();
    };

    let mut scan = Cow::Borrowed(output);
    if output != text || has_lone_return {
        scan = covered(text, output);
        code = None;
    }
    let empty_line = if scan.contains("\r\n") {
        "\n\r\n"
    } else {
        "\n\n"
    };
    let mut inline_code = InlineCode::default();
    let mut from = 0;
    while from <= last_candidate {
        let Some(event) = next_context(&scan, from).filter(|&event| event <= last_candidate) else {
            break;
        };
        if let Some(boundary) = scan[from..event].rfind(empty_line) {
            from += boundary + empty_line.len() - 1;
        }
        loop {
            let Some(mut token) = next_token(&scan, from) else {
                return result.finish();
            };
            if !token.is_fence
                && let Some(end) = code.as_mut().and_then(|code| code.end_of_code(token.start))
            {
                from = end;
                break;
            }
            if scan.as_bytes().get(token.start) == Some(&b'`')
                && !token.is_fence
                && let Some(end) = inline_code.end(&scan, token.start, token.end - token.start)
            {
                token.end = end;
            }
            if !token.is_fence
                && let Some(lines) = code.as_mut()
                && holds_indented_line(&scan[token.start..token.end])
                && (starts_tag(&scan[token.start..]) || lines.end_of_code(token.end - 1).is_some())
            {
                // An indented line may hide where the tag or the code ends.
                scan = covered(text, output);
                code = None;
                inline_code = InlineCode::default();
                break;
            }
            if let Some(address) = token.address
                && scan[token.start..].starts_with('<')
            {
                result.take_out(&scan[address], token.start, addresses);
            }
            from = token.end;
            if from > event {
                break;
            }
        }
    }
    result.finish()
}

struct Protected<'a> {
    text: &'a str,
    copied: usize,
    result: String,
}

impl Protected<'_> {
    fn copy_to(&mut self, end: usize) {
        for character in self.text[self.copied..end].chars() {
            self.result.push(character);
            if character == OPEN {
                self.result.push(character);
            }
        }
        self.copied = end;
    }

    fn take_out(&mut self, address: &str, at: usize, addresses: &mut Vec<String>) {
        self.copy_to(at);
        self.result.push(OPEN);
        self.result.push_str(&addresses.len().to_string());
        self.result.push(CLOSE);
        addresses.push(address.to_owned());
        self.copied = at + address.len() + 2;
    }

    fn finish(mut self) -> String {
        self.copy_to(self.text.len());
        self.result
    }
}

/// Whether anything here could hide an address: code, an escape, a link's destination or HTML.
fn needs_tokens(text: &str) -> bool {
    text.contains(['`', '\\'])
        || text.contains("~~~")
        || text.contains("](")
        || text.contains("]:")
        || text
            .match_indices('<')
            .any(|(at, _)| !starts_web_address(text, at))
}

fn is_indented(text: &str) -> bool {
    let spaces = text
        .bytes()
        .take(4)
        .take_while(|&byte| byte == b' ')
        .count();
    spaces == 4 || text.as_bytes().get(spaces) == Some(&b'\t')
}

fn holds_indented_line(text: &str) -> bool {
    text.match_indices('\n')
        .any(|(at, _)| is_indented(&text[at + 1..]))
}

/// `<a`, `</a` or `<!a`.
fn starts_tag(text: &str) -> bool {
    text.strip_prefix('<').is_some_and(|rest| {
        rest.strip_prefix(['/', '!'])
            .unwrap_or(rest)
            .starts_with(|first: char| first.is_ascii_alphabetic())
    })
}

fn skip_blanks(text: &str, at: usize) -> usize {
    at + text[at..]
        .bytes()
        .take_while(|byte| b" \t\r\n".contains(byte))
        .count()
}

/// The next place from `from` on where code, HTML or a link's destination may start.
fn next_context(scan: &str, from: usize) -> Option<usize> {
    (from..scan.len()).find(|&at| {
        let rest = &scan.as_bytes()[at..];
        match rest {
            [b'<', ..] | [b'`', b'`', b'`', ..] | [b'~', b'~', b'~', ..] => true,
            [b']', b'(' | b':', ..] => starts_web_address(scan, skip_blanks(scan, at + 2)),
            _ => false,
        }
    })
}

struct Token {
    start: usize,
    end: usize,
    address: Option<Range<usize>>,
    is_fence: bool,
}

fn next_token(scan: &str, from: usize) -> Option<Token> {
    (from..scan.len()).find_map(|at| token_at(scan, at))
}

fn token_at(scan: &str, at: usize) -> Option<Token> {
    let plain = |end: usize| {
        Some(Token {
            start: at,
            end,
            address: None,
            is_fence: false,
        })
    };
    let bytes = scan.as_bytes();
    let first = *bytes.get(at)?;
    if first == b'\\' && bytes.get(at + 1) == Some(&b'\\') {
        return plain(at + 2);
    }
    let bracket = match (first, bytes.get(at + 1)) {
        (b'<', _) => Some(at),
        (b'\\', _) => Some(at + 1),
        (b']', Some(b'(' | b':')) => Some(skip_blanks(scan, at + 2)),
        _ => None,
    };
    if let Some(address) = bracket.and_then(|bracket| web_address(scan, bracket)) {
        return Some(Token {
            start: at,
            end: address.end + 1,
            address: Some(address),
            is_fence: false,
        });
    }
    let fence = (at == 0)
        .then(|| fence_end(scan, 0))
        .flatten()
        .or_else(|| (first == b'\n').then(|| fence_end(scan, at + 1)).flatten());
    if let Some(end) = fence {
        return Some(Token {
            start: at,
            end,
            address: None,
            is_fence: true,
        });
    }
    match first {
        b'`' => plain(at + run_length(scan, at)),
        b' ' | b'\t' => plain(comparison_end(scan, at)?),
        b'<' => {
            let rest = &scan[at..];
            let closed_by = |opening: usize, closing: &str| {
                rest[opening..]
                    .find(closing)
                    .map_or(scan.len(), |end| at + opening + end + closing.len())
            };
            if rest.starts_with("<!--") {
                return plain(closed_by(4, "-->"));
            }
            if rest
                .get(..9)
                .is_some_and(|start| start.eq_ignore_ascii_case("<![CDATA["))
            {
                return plain(closed_by(9, "]]>"));
            }
            if rest.starts_with("<?") {
                return plain(closed_by(2, "?>"));
            }
            plain(tag_end(scan, at).unwrap_or_else(|| closed_by(1, ">")))
        }
        _ => None,
    }
}

/// How often the byte at `at` repeats from there.
fn run_length(text: &str, at: usize) -> usize {
    let bytes = &text.as_bytes()[at..];
    bytes
        .iter()
        .take_while(|&byte| Some(byte) == bytes.first())
        .count()
}

/// The end of the fenced code whose opening line starts at `start`. A fence nothing closes takes the rest.
fn fence_end(scan: &str, start: usize) -> Option<usize> {
    let bytes = scan.as_bytes();
    let indent_end = |from: usize| {
        from + scan[from..]
            .bytes()
            .take(3)
            .take_while(|&byte| byte == b' ')
            .count()
    };
    let fence = indent_end(start);
    let mark = *bytes
        .get(fence)
        .filter(|&mark| matches!(mark, b'`' | b'~'))?;
    let length = run_length(scan, fence);
    let mut line = scan[fence..].find('\n').map_or(scan.len(), |at| fence + at);
    if length < 3 || (mark == b'`' && scan[fence + length..line].contains('`')) {
        return None;
    }
    while line < scan.len() {
        let closing = indent_end(line + 1);
        if bytes.get(closing) == Some(&mark) && run_length(scan, closing) >= length {
            let mut end = closing + run_length(scan, closing);
            end += scan[end..]
                .bytes()
                .take_while(|byte| b" \t".contains(byte))
                .count();
            end += usize::from(bytes.get(end) == Some(&b'\r'));
            if bytes.get(end).is_none_or(|&byte| byte == b'\n') {
                return Some(end);
            }
        }
        line = scan[line + 1..]
            .find('\n')
            .map_or(scan.len(), |at| line + 1 + at);
    }
    Some(scan.len())
}

/// The end of an HTML tag, past any `>` inside its quotes.
fn tag_end(scan: &str, at: usize) -> Option<usize> {
    let rest = &scan[at..];
    if !starts_tag(rest) {
        return None;
    }
    let mut end = at + 2;
    if !rest.starts_with("<!") {
        let name = at + if rest.starts_with("</") { 2 } else { 1 };
        end = name
            + scan[name..]
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
                .count();
        let goes_on =
            matches!(scan.as_bytes().get(end), Some(b'/' | b'>')) || is_space_at(scan, end);
        if !goes_on {
            return None;
        }
    }
    while let Some(next) = scan[end..].find(['"', '\'', '>']).map(|next| end + next) {
        if scan[next..].starts_with('>') {
            return Some(next + 1);
        }
        let quote = char::from(scan.as_bytes()[next]);
        end = scan[next + 1..]
            .find(quote)
            .map_or(scan.len(), |close| next + close + 2);
    }
    Some(scan.len())
}

/// Pairs runs of backticks of the same length, one paragraph at a time.
#[derive(Default)]
struct InlineCode {
    paragraph_end: Option<usize>,
    /// For each length, where runs of it start, and the first of them not yet passed.
    runs: HashMap<usize, (Vec<usize>, usize)>,
}

impl InlineCode {
    /// The end of the code that the run of `length` backticks at `at` opens.
    fn end(&mut self, scan: &str, at: usize, length: usize) -> Option<usize> {
        if self.paragraph_end.is_none_or(|end| at >= end) {
            let paragraph_end = paragraph_end(scan, at);
            self.paragraph_end = Some(paragraph_end);
            self.runs.clear();
            let paragraph = &scan[..paragraph_end];
            let mut from = at;
            while let Some(run) = paragraph[from..].find('`').map(|run| from + run) {
                let length = run_length(paragraph, run);
                self.runs.entry(length).or_default().0.push(run);
                from = run + length;
            }
        }
        let (starts, passed) = self.runs.get_mut(&length)?;
        while starts.get(*passed).is_some_and(|&start| start <= at) {
            *passed += 1;
        }
        starts.get(*passed).map(|start| start + length)
    }
}

/// The next line break that an empty line follows, or the end of the text.
fn paragraph_end(scan: &str, from: usize) -> usize {
    let line_breaks = scan[from..].match_indices('\n').map(|(at, _)| from + at);
    let mut ends = line_breaks.filter(|&at| {
        let rest = scan[at + 1..].trim_start_matches([' ', '\t']);
        rest.starts_with('\n') || rest.starts_with("\r\n")
    });
    ends.next().unwrap_or(scan.len())
}

/// `output`, with every line of `text` that is indented code covered.
fn covered<'a>(text: &'a str, output: &'a str) -> Cow<'a, str> {
    let Some(cover) = cover_indented_code(text) else {
        return Cow::Borrowed(output);
    };
    if text == output {
        return Cow::Owned(cover);
    }
    // `output` is `text` without its rules, so leave out the same places here.
    let mut scan = String::with_capacity(output.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(start) = next_line_start(text, from) {
        if let Some(end) = rule_end(text, start) {
            scan.push_str(&cover[copied..start]);
            copied = end;
            from = end;
        } else {
            from = super::after(text, start);
        }
    }
    scan.push_str(&cover[copied..]);
    Cow::Owned(scan)
}

static NOT_A_PARAGRAPH: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A(?:#{1,6}(?:S|\z)|`{3,}[^`]*\z|~{3,}|(?:=+|-+)S*\z)"));
static LIST_MARKER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\A([-+*]|[0-9]{1,9}[.)])([ \t]+)"));

/// The column after `blanks` when they start at `column`. A tab goes on to the next fourth one.
fn after_indent(blanks: &str, column: usize) -> usize {
    blanks.bytes().fold(column, |column, blank| {
        column + if blank == b'\t' { 4 - column % 4 } else { 1 }
    })
}

/// `text` with its indented code covered, or `None` when it has none.
///
/// Four columns start code only where a paragraph could start. Inside a list item they count from where
/// the item's text does.
fn cover_indented_code(text: &str) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut has_code = false;
    let mut in_paragraph = false;
    let mut margins = vec![0];
    let mut line_start = 0;
    while line_start < text.len() {
        let content_end = text[line_start..]
            .find(['\r', '\n'])
            .map_or(text.len(), |at| line_start + at);
        let ending = match text.as_bytes().get(content_end..) {
            Some([b'\r', b'\n', ..]) => 2,
            Some([_, ..]) => 1,
            _ => 0,
        };
        let line = &text[line_start..content_end];
        let next_line = content_end + ending;
        let content = line.trim_start_matches([' ', '\t']);
        let column = after_indent(&line[..line.len() - content.len()], 0);
        let mut covers = false;
        if content.is_empty() {
            in_paragraph = false;
        } else {
            while margins.last().is_some_and(|&margin| column < margin) {
                margins.pop();
            }
            covers = !in_paragraph && column >= margins.last().copied().unwrap_or_default() + 4;
            if !covers {
                in_paragraph = !holds_rule(content) && !NOT_A_PARAGRAPH.is_match(content);
                if let Some(marker) = LIST_MARKER.captures(content).filter(|_| in_paragraph) {
                    let marker_end = column + marker[1].len();
                    let margin = after_indent(&marker[2], marker_end);
                    margins.push(if margin - marker_end > 4 {
                        marker_end + 1
                    } else {
                        margin
                    });
                }
            }
        }
        if covers {
            has_code = true;
            result.push_str(&COVER.repeat(line.len()));
            result.push_str(&text[content_end..next_line]);
        } else {
            result.push_str(&text[line_start..next_line]);
        }
        line_start = next_line;
    }
    has_code.then_some(result)
}

fn holds_rule(content: &str) -> bool {
    let mut from = 0;
    while let Some(start) = next_line_start(content, from) {
        if rule_end(content, start).is_some() {
            return true;
        }
        from = super::after(content, start);
    }
    false
}

/// Says whether a place is in indented code, from the list or paragraph around it alone. A line with no
/// indent sets every margin back, so what comes before one does not matter.
struct CodeLines<'a> {
    text: &'a str,
    /// The line asked for last.
    line: Range<usize>,
    is_code: bool,
    block_start: usize,
    block: String,
}

impl<'a> CodeLines<'a> {
    const fn new(text: &'a str) -> Self {
        Self {
            text,
            line: 0..0,
            is_code: false,
            block_start: 0,
            block: String::new(),
        }
    }

    /// The end of the line at `at`, when that line is code.
    fn end_of_code(&mut self, at: usize) -> Option<usize> {
        if !self.line.contains(&at) {
            self.find_line(at);
        }
        self.is_code.then_some(self.line.end)
    }

    fn find_line(&mut self, at: usize) {
        let text = self.text;
        let bytes = text.as_bytes();
        let line_start = |before: usize| {
            let line_break = bytes[..before].iter().rposition(|&byte| byte == b'\n');
            line_break.map_or(0, |line_break| line_break + 1)
        };
        let end = bytes[at..].iter().position(|&byte| byte == b'\n');
        self.line = line_start(at)..end.map_or(text.len(), |end| at + end);
        self.is_code = false;
        let start = self.line.start;
        if !is_indented(&text[start..]) {
            return;
        }
        if start < self.block_start || start >= self.block_start + self.block.len() {
            let mut block_start = start;
            while block_start > 0
                && bytes
                    .get(block_start)
                    .is_some_and(|byte| b" \t\r\n".contains(byte))
            {
                block_start = line_start(block_start - 1);
            }
            let next_flush = text[start..]
                .match_indices('\n')
                .map(|(at, _)| start + at)
                .find(|&at| {
                    bytes
                        .get(at + 1)
                        .is_some_and(|byte| !b" \t\r\n".contains(byte))
                });
            let block = &text[block_start..next_flush.unwrap_or(text.len())];
            self.block_start = block_start;
            self.block = cover_indented_code(block).unwrap_or_else(|| block.to_owned());
        }
        self.is_code =
            self.block.as_bytes().get(start - self.block_start) == Some(&COVER.as_bytes()[0]);
    }
}
