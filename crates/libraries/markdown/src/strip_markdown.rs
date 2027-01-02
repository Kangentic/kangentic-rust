//! Markdown as the plain text a card or a tooltip shows.
//!
//! The original calls the npm package `remove-markdown` 0.8.4 (MIT, Copyright (c) 2015 Stian Grytøyr)
//! with `useImgAltText: false`. This is that package for those options, quirks included.

mod autolinks;

use std::sync::LazyLock;

use regex::{Captures, Regex};

use crate::js::{is_line_break, is_space, pattern, trim};

/// `text` without its markdown. An image leaves nothing behind, not even its description.
#[must_use]
pub fn strip_markdown(text: &str) -> String {
    let mut output = without_rules(text);
    // Addresses like <https://a.example/a_b_c> sit the rest out, for their punctuation is not markdown.
    let mut addresses = None;
    let is_web_address = |(at, _)| autolinks::starts_web_address(&output, at);
    if output.match_indices('<').any(is_web_address) {
        let mut found = Vec::new();
        output = autolinks::protect(&output, text, &mut found);
        addresses = Some(found);
    }
    output = replace_at_line_starts(&output, list_leader);
    output = UNDERLINE.replace(output, |_| "\n".to_owned());
    output = TILDE_FENCE.replace(output, |found| {
        found
            .get(1)
            .map_or_else(|| found[0].to_owned(), |_| String::new())
    });
    if output.contains("~~") {
        output = output.replace("~~", "");
    }
    output = CODE_BLOCK.replace(output, |found| {
        found
            .get(1)
            .map_or(&found[0], |code| trim(code.as_str()))
            .to_owned()
    });
    output = without_html(&output);
    if output.starts_with(['=', '-']) {
        output = replace(&ONLY_UNDERLINE, &output, |_| String::new());
    }
    output = without_footnotes(&output);
    output = without_last_reference(&output);
    output = IMAGE.replace(output, |found| {
        found
            .get(1)
            .map_or_else(|| found[0].to_owned(), |_| String::new())
    });
    output = LINK.replace(output, |found| {
        found
            .get(1)
            .map_or(&found[0], |label| label.as_str())
            .to_owned()
    });
    output = replace_at_line_starts(&output, quote_marker);
    output = ONLY_REFERENCE.replace(output, |_| String::new());
    output = without_heading_marks(&output);
    output = without_delimiters(&output, b'*', 1, false);
    output = without_delimiters(&output, b'_', 1, true);
    output = without_delimiters(&output, b'`', 3, false);
    output = INLINE_CODE.replace(output, |found| found[1].to_owned());
    output = STRUCK.replace(output, |found| found[1].to_owned());
    if let Some(addresses) = addresses {
        output = replace(&autolinks::PLACE, &output, |found| {
            let index = found.get(1).and_then(|index| index.as_str().parse().ok());
            index
                .and_then(|index: usize| addresses.get(index).cloned())
                .unwrap_or_else(|| autolinks::OPEN.to_string())
        });
    }
    output
}

/// A pattern that only matches where `mark` is. Most texts on a board hold none of these, and a board strips hundreds
/// of texts at once, so the mark is looked for first.
struct Rare {
    mark: &'static str,
    pattern: LazyLock<Regex>,
}

impl Rare {
    fn replace(&self, text: String, replacement: impl Fn(&Captures<'_>) -> String) -> String {
        if text.contains(self.mark) {
            replace(&self.pattern, &text, replacement)
        } else {
            text
        }
    }
}

// In a pattern, S is `\s` and D is `.`.
static UNDERLINE: Rare = Rare {
    mark: "\n==",
    pattern: LazyLock::new(|| pattern(r"\n={2,}")),
};
static TILDE_FENCE: Rare = Rare {
    mark: "~~~",
    pattern: LazyLock::new(|| pattern(r"~{3}D*(\n)?")),
};
static CODE_BLOCK: Rare = Rare {
    mark: "```",
    pattern: LazyLock::new(|| pattern(r"```D*(?:\n((?s:.)*?)```)?")),
};
static ONLY_UNDERLINE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\A[=\-]{2,}S*\z"));
static FOOTNOTE: LazyLock<Regex> = LazyLock::new(|| pattern(r"\[\^(?:D+?\]|D*)"));
static FOOTNOTE_ON_LAST_LINE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\[\^(?:D+?\](?:: D*?\z)?|D*)"));
static LAST_REFERENCE: LazyLock<Regex> = LazyLock::new(|| pattern(r"S{0,2}\[D*?\]: D*?\z"));
static IMAGE: Rare = Rare {
    mark: "![",
    pattern: LazyLock::new(|| pattern(r"!\[(?:(D*?)\][\[(]D*?[\])]|D*)")),
};
static LINK: Rare = Rare {
    mark: "[",
    pattern: LazyLock::new(|| pattern(r"\[(?:((?s:.)*?)\]S*[(\[]D*?[)\]]|(?s:.)*)")),
};
static ONLY_REFERENCE: Rare = Rare {
    mark: "]: ",
    pattern: LazyLock::new(|| pattern(r#"\AS{1,2}\[D*?\]: N+(?: "D*?")?S*\z"#)),
};
static INLINE_CODE: Rare = Rare {
    mark: "`",
    pattern: LazyLock::new(|| pattern(r"`(D+?)`")),
};
static STRUCK: Rare = Rare {
    mark: "~",
    pattern: LazyLock::new(|| pattern(r"~(D*?)~")),
};

fn replace(pattern: &Regex, text: &str, replacement: impl Fn(&Captures<'_>) -> String) -> String {
    pattern.replace_all(text, replacement).into_owned()
}

fn char_at(text: &str, at: usize) -> Option<char> {
    text.get(at..)?.chars().next()
}

fn char_before(text: &str, at: usize) -> Option<char> {
    text.get(..at)?.chars().next_back()
}

fn is_space_at(text: &str, at: usize) -> bool {
    char_at(text, at).is_some_and(is_space)
}

fn is_space_before(text: &str, at: usize) -> bool {
    char_before(text, at).is_some_and(is_space)
}

/// The first line break from `from` on, or the end of the text.
fn line_end(text: &str, from: usize) -> usize {
    text.get(from..)
        .and_then(|rest| rest.find(is_line_break))
        .map_or(text.len(), |at| from + at)
}

/// The place after the character at `at`, or one past the end.
fn after(text: &str, at: usize) -> usize {
    at + char_at(text, at).map_or(1, char::len_utf8)
}

/// Where the next line starts, `from` included.
fn next_line_start(text: &str, from: usize) -> Option<usize> {
    if from > text.len() {
        return None;
    }
    if from == 0 || char_before(text, from).is_some_and(is_line_break) {
        return Some(from);
    }
    let end = line_end(text, from);
    (end < text.len()).then(|| after(text, end))
}

/// The end of `text[start..]`'s first characters that `accepts` takes, at most `limit` of them.
fn run_end(text: &str, start: usize, limit: usize, accepts: impl Fn(char) -> bool) -> usize {
    let rest = text.get(start..).unwrap_or_default();
    let run = rest
        .chars()
        .take(limit)
        .take_while(|&character| accepts(character));
    start + run.map(char::len_utf8).sum::<usize>()
}

/// A match at the start of a line: where it ends, and how much of its start stays.
struct Found {
    end: usize,
    kept_to: usize,
}

fn replace_at_line_starts(text: &str, matches: impl Fn(&str, usize) -> Option<Found>) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(start) = next_line_start(text, from) {
        if let Some(found) = matches(text, start) {
            output.push_str(&text[copied..start]);
            output.push_str(&text[start..found.kept_to]);
            copied = found.end;
            from = found.end;
        } else {
            from = after(text, start);
        }
    }
    output.push_str(&text[copied..]);
    output
}

/// The end of a horizontal rule at the start of a line, the empty lines after it included.
fn rule_end(text: &str, start: usize) -> Option<usize> {
    let from = run_end(text, start, 3, |character| character == ' ');
    let mark = char_at(text, from).filter(|mark| matches!(mark, '-' | '_' | '*'))?;
    let end = run_end(text, from, usize::MAX, |character| {
        character == mark || matches!(character, ' ' | '\t')
    });
    if text[from..end].matches(mark).count() < 3 {
        return None;
    }
    let after_lines = run_end(text, end, usize::MAX, |character| character == '\n');
    char_at(text, end)
        .is_none_or(is_line_break)
        .then_some(after_lines)
}

fn without_rules(text: &str) -> String {
    replace_at_line_starts(text, |text, start| {
        rule_end(text, start).map(|end| Found {
            end,
            kept_to: start,
        })
    })
}

/// `- `, `+ `, `* ` or `1. `, with every space and empty line after it. The indent stays.
fn list_leader(text: &str, start: usize) -> Option<Found> {
    let kept_to = run_end(text, start, usize::MAX, |character| {
        is_space(character) && !is_line_break(character)
    });
    let marker_end = match char_at(text, kept_to)? {
        '*' | '-' | '+' => kept_to + 1,
        _ => {
            let digits_end = run_end(text, kept_to, usize::MAX, |digit| digit.is_ascii_digit());
            if digits_end == kept_to || char_at(text, digits_end) != Some('.') {
                return None;
            }
            digits_end + 1
        }
    };
    let end = run_end(text, marker_end, usize::MAX, is_space);
    (end > marker_end).then_some(Found { end, kept_to })
}

/// `> `, and an empty line before it, which stays.
fn quote_marker(text: &str, start: usize) -> Option<Found> {
    let kept_to = run_end(text, start, 1, |character| character == '\n');
    let mark = run_end(text, kept_to, 3, is_space);
    (char_at(text, mark) == Some('>')).then(|| Found {
        end: run_end(text, mark + 1, 1, is_space),
        kept_to,
    })
}

/// The end of `a < b` and `a <= b`, whose `<` opens no tag. `at` is the space before it.
fn comparison_end(text: &str, at: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if !matches!(bytes.get(at), Some(b' ' | b'\t')) || bytes.get(at + 1) != Some(&b'<') {
        return None;
    }
    if bytes.get(at + 2) == Some(&b'=') && is_space_at(text, at + 3) {
        return Some(at + 3);
    }
    is_space_at(text, at + 2).then_some(at + 2)
}

fn without_html(text: &str) -> String {
    let Some(last) = text.rfind('>') else {
        return text.to_owned();
    };
    let (html, tail) = text.split_at(last + 1);
    let mut output = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(next) = html.get(at..).and_then(|rest| rest.find([' ', '\t', '<'])) {
        let start = at + next;
        output.push_str(&html[at..start]);
        at = if html[start..].starts_with('<') {
            html[start..]
                .find('>')
                .map_or(html.len(), |end| start + end + 1)
        } else {
            let end = comparison_end(html, start).unwrap_or(start + 1);
            output.push_str(&html[start..end]);
            end
        };
    }
    output.push_str(html.get(at..).unwrap_or_default());
    output + tail
}

/// Where the last line starts.
fn last_line_start(text: &str) -> usize {
    text.char_indices()
        .rev()
        .find(|&(_, character)| is_line_break(character))
        .map_or(0, |(at, character)| at + character.len_utf8())
}

fn without_footnotes(text: &str) -> String {
    if !text.contains("[^") {
        return text.to_owned();
    }
    let without_closed = |pattern: &Regex, text: &str| {
        replace(pattern, text, |found| {
            // The bracket right after `[^` does not count as the closing one.
            let mut rest = found[0].chars().skip(3);
            if rest.any(|character| character == ']') {
                String::new()
            } else {
                found[0].to_owned()
            }
        })
    };
    let (lines, last) = text.split_at(last_line_start(text));
    without_closed(&FOOTNOTE, lines) + &without_closed(&FOOTNOTE_ON_LAST_LINE, last)
}

/// Drops `[name]: address` when it ends the text.
fn without_last_reference(text: &str) -> String {
    let line = last_line_start(text);
    let is_reference = text[line..]
        .split_once('[')
        .is_some_and(|(_, rest)| rest.contains("]: "));
    if !is_reference {
        return text.to_owned();
    }
    let start = text[..line]
        .char_indices()
        .rev()
        .nth(1)
        .map_or(0, |(at, _)| at);
    let (kept, last) = text.split_at(start);
    kept.to_owned() + &replace(&LAST_REFERENCE, last, |_| String::new())
}

/// Drops the `#` marks of headings. Kept from the original: the spaces after them can reach into the next
/// line, so `#` alone on a line takes the line break along, and `# ` before a list keeps only its end.
fn without_heading_marks(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    let mut from = 0;
    while let Some(marks) = text
        .get(from..)
        .and_then(|rest| rest.find('#'))
        .map(|at| from + at)
    {
        let mut spaces = marks;
        while spaces > from && is_space_before(text, spaces) {
            spaces -= char_before(text, spaces).map_or(1, char::len_utf8);
        }
        let start = if spaces == 0 || char_before(text, spaces).is_some_and(is_line_break) {
            Some(spaces)
        } else {
            let end = line_end(text, spaces);
            (end < marks).then(|| after(text, end))
        };
        let Some(start) = start else {
            from = after(text, line_end(text, marks + 1));
            continue;
        };
        let line_break = if text[start..].starts_with('\n') {
            "\n"
        } else {
            ""
        };
        let marks_end = run_end(text, marks, 6, |character| character == '#');
        let content = run_end(text, marks_end, usize::MAX, is_space);
        if content == text.len() {
            output.push_str(&text[copied..start]);
            output.push_str(line_break);
            copied = text.len();
            break;
        }
        let last_break = text[marks_end..content]
            .rfind(is_line_break)
            .map(|at| marks_end + at);
        let line_start = last_break.map_or(marks_end, |at| after(text, at));
        let end = line_end(text, content);
        if let Some(space) = text[line_start..content]
            .rfind(' ')
            .map(|at| line_start + at)
        {
            let mut kept = space + 1..end;
            let closing = content + text[content..end].trim_end_matches('#').len();
            if closing < end {
                if closing == content && space + 1 == content {
                    kept.start = kept.end;
                } else if closing > kept.start && text[..closing].ends_with(' ') {
                    kept.end = closing - 1;
                }
            }
            output.push_str(&text[copied..start]);
            output.push_str(line_break);
            output.push_str(&text[kept]);
            copied = end;
            from = after(text, end);
        } else if let Some(last_break) = last_break {
            output.push_str(&text[copied..start]);
            output.push_str(line_break);
            copied = last_break;
            from = last_break;
        } else {
            from = after(text, end);
        }
    }
    output.push_str(&text[copied..]);
    output
}

/// One unbroken run of a delimiter on a line.
struct Run {
    start: usize,
    end: usize,
    /// How long a closing delimiter this run can be.
    closes: usize,
}

fn is_word_at(text: &str, at: usize) -> bool {
    text.as_bytes()
        .get(at)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

/// Past the character at `at`. The original counts in UTF-16, so of an emoji it takes only the first half,
/// and what follows the emoji is not used up.
fn past_one_unit(text: &str, at: usize) -> usize {
    let is_one_unit = char_at(text, at).is_some_and(|character| character.len_utf16() == 1);
    if is_one_unit { after(text, at) } else { at + 1 }
}

/// Drops pairs of delimiters around text on one line: `*a*`, `_a_` and ` ```a``` `.
///
/// With `at_word_edge` a pair counts only where a word does not go on past it, so `snake_case_name` stays.
fn without_delimiters(text: &str, delimiter: u8, shortest: usize, at_word_edge: bool) -> String {
    let mark = char::from(delimiter);
    let needle = mark.to_string().repeat(shortest);
    let find = |from: usize| text.get(from..)?.find(&needle).map(|at| from + at);
    let mut output = String::with_capacity(text.len());
    let mut copied = 0;
    // One past the character the last match ended on, which cannot be the edge of the next.
    let mut used_to = 0;
    let mut next = find(0);
    while let Some(first) = next {
        let end_of_line = line_end(text, first);
        let mut runs = Vec::new();
        while let Some(start) = next.filter(|&start| start < end_of_line) {
            let end = run_end(text, start, usize::MAX, |character| character == mark);
            let length = end - start;
            let closes = if shortest > 1 {
                length
            } else if at_word_edge && is_word_at(text, end) {
                0
            } else if start > 0 && !is_space_before(text, start) {
                length
            } else {
                length - 1
            };
            runs.push(Run { start, end, closes });
            next = find(end);
        }
        let mut longest_later = vec![0; runs.len()];
        let mut longest = 0;
        for (later, run) in longest_later.iter_mut().zip(&runs).rev() {
            *later = longest;
            longest = longest.max(run.closes);
        }

        let mut index = 0;
        while let (Some(&Run { start, end, .. }), Some(&later)) =
            (runs.get(index), longest_later.get(index))
        {
            let length = end - start;
            if at_word_edge && start > 0 && (start <= used_to || is_word_at(text, start - 1)) {
                index += 1;
                continue;
            }
            // How long a pair this run makes with a later one, and with itself.
            let (opens, alone) = if shortest > 1 {
                (length, length / 2)
            } else {
                let opens = if !is_space_at(text, end) {
                    length
                } else {
                    length - 1
                };
                let can_be_alone = !at_word_edge || !is_word_at(text, end);
                (
                    opens,
                    if can_be_alone && length >= 3 {
                        (length - 1) / 2
                    } else {
                        0
                    },
                )
            };
            let pair = opens.min(later);
            if pair >= shortest && pair > alone {
                let closing = (index + 1..runs.len()).find(|&at| runs[at].closes >= pair);
                let Some(closing) = closing else { break };
                let run = &mut runs[closing];
                let close = if shortest > 1 {
                    run.start
                } else if at_word_edge {
                    run.end - pair
                } else if run.start > 0 && !is_space_before(text, run.start) {
                    run.start
                } else {
                    run.start + 1
                };
                output.push_str(&text[copied..start]);
                output.push_str(&text[start + pair..close]);
                copied = close + pair;
                index = closing + 1;
                if at_word_edge {
                    if run.end < text.len() {
                        used_to = past_one_unit(text, run.end);
                    }
                } else if copied < run.end {
                    run.start = copied;
                    index = closing;
                }
            } else if alone >= shortest {
                output.push_str(&text[copied..start]);
                if at_word_edge {
                    output.push_str(&text[start + alone..end - alone]);
                    copied = end;
                    if end < text.len() {
                        used_to = past_one_unit(text, end);
                    }
                    index += 1;
                    continue;
                }
                copied = start + 2 * alone;
                if shortest == 1 {
                    output.push(mark);
                    copied += 1;
                }
                if copied < end {
                    runs[index].start = copied;
                } else {
                    index += 1;
                }
            } else {
                index += 1;
            }
        }
    }
    output.push_str(&text[copied..]);
    output
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PIECES: &[&str] = &[
        "\n",
        "\r\n",
        " ",
        "a",
        "=",
        "==",
        "-",
        "~",
        "~~~",
        "`",
        "```",
        "!",
        "[",
        "^",
        "]",
        "(",
        ")",
        ":",
        ": ",
        "\"",
        "\u{1f389}",
    ];

    proptest! {
        /// A text without the mark is handed back unread, so the pattern must have had nothing to say about it.
        #[test]
        fn no_pattern_matches_a_text_without_its_mark(
            pieces in proptest::collection::vec(proptest::sample::select(PIECES), 0..12),
        ) {
            let text = pieces.concat();
            let all = [
                &UNDERLINE, &TILDE_FENCE, &CODE_BLOCK, &IMAGE, &LINK, &ONLY_REFERENCE, &INLINE_CODE, &STRUCK,
            ];
            for rare in all {
                prop_assert!(text.contains(rare.mark) || !rare.pattern.is_match(&text), "{}", rare.mark);
            }
            let has_footnote = FOOTNOTE.is_match(&text) || FOOTNOTE_ON_LAST_LINE.is_match(&text);
            prop_assert!(text.contains("[^") || !has_footnote);
            prop_assert!(text.starts_with(['=', '-']) || !ONLY_UNDERLINE.is_match(&text));
        }
    }
}
