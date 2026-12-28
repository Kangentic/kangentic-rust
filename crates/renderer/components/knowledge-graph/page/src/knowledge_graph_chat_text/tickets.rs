//! The tickets in an answer's Markdown, and its protocol line.
//!
//! The original does this with regular expressions that look behind, which `regex` has not. What each looks for is
//! written out here.

use std::collections::BTreeSet;

use kangentic_shared_types::KnowledgeGraphRelatedTask;

/// How many digits a ticket has at most.
const MAX_DIGITS: usize = 6;
const PROTOCOL: &str = "SELECTED:";

/// The answer without its `SELECTED:` line, finished or still being written.
#[must_use]
pub fn strip_protocol_line(text: &str) -> &str {
    // An answer that ends in a line break has an empty last line, so that goes first.
    let trimmed = trim_end(text);
    let (before, last_line) = trimmed.rsplit_once('\n').unwrap_or(("", trimmed));
    let last_line = last_line.trim_matches(is_space).to_uppercase();
    let is_protocol = last_line.starts_with(PROTOCOL)
        || (!last_line.is_empty() && PROTOCOL.starts_with(&last_line));
    if is_protocol {
        trim_end(before)
    } else {
        trimmed
    }
}

/// What JavaScript takes for white space: one more than Rust, and one less.
fn is_space(character: char) -> bool {
    character == '\u{feff}' || (character.is_whitespace() && character != '\u{85}')
}

fn trim_end(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// What an answer writes for a task: `#561`, or `mobile#88` from another project.
#[must_use]
pub fn ticket_ref(task: &KnowledgeGraphRelatedTask) -> Option<String> {
    task.r#ref
        .clone()
        .or_else(|| task.display_id.map(|id| format!("#{id}")))
}

/// The ticket a link leads to, and the project in front of it.
#[must_use]
pub fn ticket_of_fragment(href: &str) -> Option<(&str, Option<&str>)> {
    let named = href.strip_prefix("#kng-ticket-")?;
    let digits = named.len()
        - named
            .trim_start_matches(|at: char| at.is_ascii_digit())
            .len();
    let (ticket, rest) = named.split_at(digits);
    if ticket.is_empty() {
        return None;
    }
    if rest.is_empty() {
        return Some((ticket, None));
    }
    let prefix = rest.strip_prefix('-')?;
    let is_prefix = !prefix.is_empty() && prefix.bytes().all(is_prefix_byte);
    is_prefix.then_some((ticket, Some(prefix)))
}

const fn is_prefix_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'
}

const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// Makes a link of each `#561`, for the Markdown reader to find. A ticket of another project (`mobile#88`) becomes one
/// for the `prefixes` that the answer's tasks have, so an unrelated `a#12` stays text. Code stays as it is.
#[must_use]
pub fn linkify_tickets(text: &str, prefixes: &BTreeSet<String>) -> String {
    let mut in_fence = false;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let start = line.trim_start_matches(is_space);
        if start.starts_with("```") || start.starts_with("~~~") {
            in_fence = !in_fence;
            lines.push(line.to_owned());
        } else if in_fence {
            lines.push(line.to_owned());
        } else {
            lines.push(linkify_line(line, prefixes));
        }
    }
    lines.join("\n")
}

/// A line, but for the code in it.
fn linkify_line(line: &str, prefixes: &BTreeSet<String>) -> String {
    let mut linked = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let code = rest.find('`').and_then(|start| {
            let length = rest[start + 1..].find('`')?;
            Some((start, start + length + 2))
        });
        let (start, end) = code.unwrap_or((rest.len(), rest.len()));
        linked.push_str(&linkify_part(&rest[..start], prefixes));
        linked.push_str(&rest[start..end]);
        rest = &rest[end..];
    }
    linked
}

fn linkify_part(part: &str, prefixes: &BTreeSet<String>) -> String {
    // Kept from the original: what follows a lone backtick is not looked at when the backtick comes first.
    if part.starts_with('`') {
        return part.to_owned();
    }
    let part = without_bold_tickets(part);
    let part = if prefixes.is_empty() {
        part
    } else {
        // It comes first: the `#` of such a ticket follows a word.
        replace_tickets(&part, |text, at| prefixed_ticket(text, at, prefixes))
    };
    replace_tickets(&part, bare_ticket)
}

/// Where a ticket ends, and the link that stands for it.
type Linked = (usize, String);

/// Replaces what `ticket` finds, from left to right. `ticket` gets the place where one would start.
fn replace_tickets(text: &str, ticket: impl Fn(&str, usize) -> Option<Linked>) -> String {
    let mut replaced = String::with_capacity(text.len());
    let mut kept = 0;
    let mut at = 0;
    while at < text.len() {
        if text.is_char_boundary(at)
            && let Some((end, link)) = ticket(text, at)
        {
            replaced.push_str(&text[kept..at]);
            replaced.push_str(&link);
            kept = end;
            at = end;
        } else {
            at += 1;
        }
    }
    replaced.push_str(&text[kept..]);
    replaced
}

/// The digits of a ticket whose `#` stands at `at`. It has six at most, and no letter after them.
fn digits_after(text: &str, at: usize) -> Option<&str> {
    let after = text[at..].strip_prefix('#')?;
    let count = after.bytes().take_while(u8::is_ascii_digit).count();
    let is_ticket = (1..=MAX_DIGITS).contains(&count)
        && !after
            .as_bytes()
            .get(count)
            .copied()
            .is_some_and(is_word_byte);
    is_ticket.then(|| &after[..count])
}

/// Whether the text ends in a ticket.
fn ends_in_ticket(text: &str) -> bool {
    let before = text.trim_end_matches(|at: char| at.is_ascii_digit());
    (1..=MAX_DIGITS).contains(&(text.len() - before.len())) && before.ends_with('#')
}

/// Whether the text ends in the address of a ticket that is a link by now.
fn ends_in_ticket_link(text: &str) -> bool {
    let Some(text) = text.strip_suffix(')') else {
        return false;
    };
    let before = text.trim_end_matches(|at: char| at.is_ascii() && is_prefix_byte(at as u8));
    let is_named = text[before.len()..]
        .strip_prefix("kng-ticket-")
        .is_some_and(|name| !name.is_empty());
    is_named && before.ends_with("(#")
}

/// `mobile#88`, for a prefix the answer carries.
fn prefixed_ticket(text: &str, at: usize, prefixes: &BTreeSet<String>) -> Option<Linked> {
    let before = &text[..at];
    let may_follow = match before.chars().next_back() {
        None => true,
        // A path is no ticket, but "kangentic#383/kangentic#440" is two.
        Some('/') => ends_in_ticket(&before[..before.len() - 1]),
        Some('#' | '&' | '[' | '-') => false,
        Some(character) => !(character.is_ascii() && is_word_byte(character as u8)),
    };
    if !may_follow {
        return None;
    }
    let hash = at + text[at..].find('#')?;
    let prefix = &text[at..hash];
    if !prefixes
        .iter()
        .any(|known| known.eq_ignore_ascii_case(prefix))
    {
        return None;
    }
    let ticket = digits_after(text, hash)?;
    let link = format!(
        "[{prefix}#{ticket}](#kng-ticket-{ticket}-{})",
        prefix.to_ascii_lowercase()
    );
    Some((hash + 1 + ticket.len(), link))
}

/// `#561`. Not after a word, an entity (`&`), the start of a link's text (`[`) or the `/` of an address, but after the
/// `/` that follows another ticket.
fn bare_ticket(text: &str, at: usize) -> Option<Linked> {
    let before = &text[..at];
    let may_follow = match before.chars().next_back() {
        None => true,
        Some('/') => {
            let before = &before[..before.len() - 1];
            ends_in_ticket(before) || ends_in_ticket_link(before)
        }
        Some('#' | '&' | '[') => false,
        Some(character) => !(character.is_ascii() && is_word_byte(character as u8)),
    };
    if !may_follow || names_pull_request(before) {
        return None;
    }
    let ticket = digits_after(text, at)?;
    Some((
        at + 1 + ticket.len(),
        format!("[#{ticket}](#kng-ticket-{ticket})"),
    ))
}

/// "PR #417" is a pull request, and not the task of that number. One character stands between the two.
fn names_pull_request(before: &str) -> bool {
    let mut characters = before.chars();
    // An emoji is two for the original, so none stands between them alone.
    if characters
        .next_back()
        .is_some_and(|between| between.len_utf16() == 2)
    {
        return false;
    }
    let before = characters.as_str();
    ["PR", "pr", "Pull request", "pull request"]
        .iter()
        .any(|name| {
            before
                .strip_suffix(name)
                .is_some_and(|before| !before.bytes().next_back().is_some_and(is_word_byte))
        })
}

/// Without the bold around nothing but tickets ("**#377, #378 and #381**"), which reads as shouting.
fn without_bold_tickets(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("**") {
        let inside = &rest[start + 2..];
        let length = inside.find('*').unwrap_or(inside.len());
        let (tickets, after) = inside.split_at(length);
        if let Some(after) = after.strip_prefix("**").filter(|_| lists_tickets(tickets)) {
            plain.push_str(&rest[..start]);
            plain.push_str(tickets);
            rest = after;
        } else {
            plain.push_str(&rest[..=start]);
            rest = &rest[start + 1..];
        }
    }
    plain.push_str(rest);
    plain
}

/// Whether the text is one ticket or more, and between them only space, `,`, `&` and "and".
fn lists_tickets(text: &str) -> bool {
    let bytes = text.as_bytes();
    // For each place in the text whether it can be read up to there, without a ticket and with one.
    let mut reached = vec![[false; 2]; text.len() + 1];
    reached[0][0] = true;
    for (at, character) in text.char_indices() {
        let [plain, with_ticket] = reached[at];
        if !plain && !with_ticket {
            continue;
        }
        let mut reach = |to: usize, is_ticket: bool| {
            reached[to][0] |= plain && !is_ticket;
            reached[to][1] |= with_ticket || is_ticket;
        };
        if is_space(character) || matches!(character, ',' | '&') {
            reach(at + character.len_utf8(), false);
        }
        if text[at..].starts_with("and") {
            reach(at + 3, false);
        }
        let is_name = |byte: &&u8| is_word_byte(**byte) || **byte == b'-';
        let hash = at + bytes[at..].iter().take_while(is_name).count();
        if bytes.get(hash) == Some(&b'#') {
            let digits = bytes[hash + 1..]
                .iter()
                .take_while(|byte| byte.is_ascii_digit());
            for count in 1..=digits.take(MAX_DIGITS).count() {
                reach(hash + 1 + count, true);
            }
        }
    }
    reached[text.len()][1]
}
