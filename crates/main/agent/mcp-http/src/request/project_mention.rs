//! `project-mention.ts`: whether a new task's text names another project than the one it goes to.

use std::collections::HashSet;
use std::sync::LazyLock;

use kangentic_shared_domain::js::{first_units, is_space, last_units, length, trim, trim_start};
use regex::{Regex, RegexBuilder};

use crate::js::pattern;

/// The ways a user names the project a task goes to, for the server's instructions.
pub const PROJECT_TARGETING_PHRASES: [&str; 6] = [
    "in X",
    "in the X board",
    "on X's board",
    "the X to do",
    "X's backlog",
    "add it to X",
];

/// A shorter name matches too much.
pub const MIN_PROJECT_NAME_MATCH_LENGTH: usize = 3;

/// `Strong` when the text places the task in that project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MentionStrength {
    Strong,
    Weak,
}

/// Where the strongest mention was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MentionSource {
    Title,
    /// In the description, in words that place the task.
    Phrase,
    /// Elsewhere in the description.
    Mention,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMention {
    /// The name with its spaces collapsed, as it was looked for.
    pub name: String,
    pub registered_name: String,
    pub strength: MentionStrength,
    pub source: MentionSource,
}

/// A project whose name is looked for.
#[derive(Debug, Clone, Copy)]
pub struct MentionCandidate<'a> {
    pub name: &'a str,
    /// The project the task goes to anyway.
    pub is_active: bool,
}

// The text these run on has had every run of white space made one space. JavaScript's `\b` and `i` know
// ASCII only, hence `-u`.
static BOARD_NOUN_AFTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:'s|\x{2019}s|'S|\x{2019}S)? (?i-u:(?:board|backlog)\b)"));
static TODO_AFTER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^ (?i-u:(?:to do|todo)\b)"));
static POSSESSIVE_TODO_AFTER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:'|\x{2019})[sS] (?i-u:(?:to do|todo)\b)"));
static THE_BEFORE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i-u:\bthe) $"));
static PLACING_VERB_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i-u:\b(?:add|put|move|create)\b)(?: [^ .!?]+){0,3}? (?i-u:to|into|onto|under) $")
});
static PLACING_ITEM_IN_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i-u:\b(?:add|put|move|create)) (?:[^ .!?]+ ){0,2}?(?i-u:(?:task|card|item|ticket|bug|issue)s?) (?i-u:in) $",
    )
});
static IN_BEFORE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i-u:\bin) $"));
/// `\S` of JavaScript, which counts U+FEFF as white space and U+0085 not.
const NOT_SPACE: &str = r"[^\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
static URL_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?-u:\b)[A-Za-z][A-Za-z0-9+.-]{{0,31}}://{NOT_SPACE}+|(?-u:\b)www\.{NOT_SPACE}+"
    ))
});
static COMMON_WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\p{Lu}\p{Ll}+$"));

/// The run of three or more backticks or tildes a line opens or closes a code block with.
fn fence_of(line: &str) -> Option<&str> {
    let line = trim_start(line);
    let mark = line
        .chars()
        .next()
        .filter(|mark| matches!(mark, '`' | '~'))?;
    let run = line.len() - line.trim_start_matches(mark).len();
    (run >= 3).then(|| &line[..run])
}

/// Blanks each code span in a line: from a run of backticks to the next run of the same length.
fn without_inline_code(line: &str) -> String {
    let runs: Vec<(usize, usize)> = {
        let mut runs = Vec::new();
        let mut at = 0;
        while let Some(found) = line[at..].find('`') {
            let start = at + found;
            let end = start
                + line[start..]
                    .bytes()
                    .take_while(|byte| *byte == b'`')
                    .count();
            runs.push((start, end));
            at = end;
        }
        runs
    };
    // The next run of the same length, for each run, found from the end so that it stays linear.
    let mut next_of_length = std::collections::HashMap::new();
    let mut closing = vec![None; runs.len()];
    for (index, (start, end)) in runs.iter().enumerate().rev() {
        closing[index] = next_of_length.insert(end - start, index);
    }
    let mut kept = String::with_capacity(line.len());
    let (mut copied_to, mut index) = (0, 0);
    while let Some((start, _)) = runs.get(index) {
        let Some(close) = closing[index] else {
            index += 1;
            continue;
        };
        kept.push_str(&line[copied_to..*start]);
        kept.push(' ');
        copied_to = runs[close].1;
        index = close + 1;
    }
    kept.push_str(&line[copied_to..]);
    kept
}

/// The text with its code, addresses and paths blanked, and its white space collapsed.
fn blank_non_prose(text: &str) -> String {
    let mut open_fence: Option<&str> = None;
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let fence = fence_of(line);
        match (open_fence, fence) {
            (Some(open), Some(close))
                if close.as_bytes()[0] == open.as_bytes()[0] && close.len() >= open.len() =>
            {
                open_fence = None;
            }
            (Some(_), _) => {}
            (None, Some(fence)) => open_fence = Some(fence),
            (None, None) => {
                lines.push(without_inline_code(line));
                continue;
            }
        }
        lines.push(" ".to_owned());
    }
    let text = lines.join("\n");
    let text = URL_TOKEN.replace_all(&text, " ");
    let mut prose = String::with_capacity(text.len());
    let mut in_space = false;
    let mut rest = &*text;
    while !rest.is_empty() {
        let token_end = rest.find(is_space).unwrap_or(rest.len());
        let (token, after) = rest.split_at(token_end);
        if token.contains(['\\', '/']) {
            if !in_space {
                prose.push(' ');
            }
            in_space = true;
        } else if !token.is_empty() {
            prose.push_str(token);
            in_space = false;
        }
        let space_end = after
            .find(|character| !is_space(character))
            .unwrap_or(after.len());
        if space_end > 0 && !in_space {
            prose.push(' ');
            in_space = true;
        }
        rest = &after[space_end..];
    }
    prose
}

/// Whether the name reads like ordinary words: each starts with a capital and goes on in small letters.
#[must_use]
pub fn is_common_word_name(name: &str) -> bool {
    name.split(' ').all(|word| COMMON_WORD.is_match(word))
}

fn is_word(character: char) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\p{L}\p{N}_]$"));
    let mut bytes = [0; 4];
    character.is_ascii_alphanumeric()
        || character == '_'
        || (!character.is_ascii() && WORD.is_match(character.encode_utf8(&mut bytes)))
}

/// Finds a name that stands on its own, not inside a longer word, a path or an address.
struct NameFinder(Option<Regex>);

impl NameFinder {
    fn new(name: &str) -> Self {
        let regex = RegexBuilder::new(&regex::escape(name))
            .case_insensitive(!is_common_word_name(name))
            .build();
        Self(regex.ok())
    }

    fn matches<'t>(&self, text: &'t str) -> impl Iterator<Item = (usize, usize)> + use<'_, 't> {
        let mut at = 0;
        std::iter::from_fn(move || {
            loop {
                let found = self.0.as_ref()?.find_at(text, at)?;
                let before = text[..found.start()].chars().next_back();
                let mut after = text[found.end()..].chars();
                let (next, second) = (after.next(), after.next());
                let joins_before = before
                    .is_some_and(|character| is_word(character) || "-./\\@".contains(character));
                let joins_after = next
                    .is_some_and(|character| is_word(character) || "-/\\".contains(character))
                    || (next == Some('.') && second.is_some_and(is_word));
                if !joins_before && !joins_after {
                    at = found.end();
                    return Some((found.start(), found.end()));
                }
                at = found.start()
                    + text[found.start()..]
                        .chars()
                        .next()
                        .map_or(1, char::len_utf8);
            }
        })
    }
}

fn is_in_targeting_phrase(text: &str, (start, end): (usize, usize)) -> bool {
    let before = last_units(&text[..start], 80);
    let after = first_units(&text[end..], 20);
    BOARD_NOUN_AFTER.is_match(after)
        || POSSESSIVE_TODO_AFTER.is_match(after)
        || (THE_BEFORE.is_match(before) && TODO_AFTER.is_match(after))
        || PLACING_VERB_BEFORE.is_match(before)
        || PLACING_ITEM_IN_BEFORE.is_match(before)
}

fn title_strength(title: &str, name: &str) -> Option<MentionStrength> {
    let is_common_word = is_common_word_name(name);
    let mut strength = None;
    for found in NameFinder::new(name).matches(title) {
        if !is_common_word
            || IN_BEFORE.is_match(last_units(&title[..found.0], 80))
            || is_in_targeting_phrase(title, found)
        {
            return Some(MentionStrength::Strong);
        }
        strength = Some(MentionStrength::Weak);
    }
    strength
}

fn description_strength(description: &str, name: &str) -> Option<MentionStrength> {
    let mut strength = None;
    for found in NameFinder::new(name).matches(description) {
        if is_in_targeting_phrase(description, found) {
            return Some(MentionStrength::Strong);
        }
        strength = Some(MentionStrength::Weak);
    }
    strength
}

/// Every other project the text names, each once, in the order of `projects`.
#[must_use]
pub fn find_project_mentions(
    projects: &[MentionCandidate<'_>],
    title: &str,
    description: &str,
) -> Vec<ProjectMention> {
    use MentionStrength::{Strong, Weak};
    let title = blank_non_prose(title);
    let description = blank_non_prose(description);
    let mut mentions = Vec::new();
    let mut seen = HashSet::new();
    for project in projects.iter().filter(|project| !project.is_active) {
        let name = trim(project.name)
            .split(is_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if length(&name) < MIN_PROJECT_NAME_MATCH_LENGTH || seen.contains(&name) {
            continue;
        }
        let in_title = title_strength(&title, &name);
        let found = if in_title == Some(Strong) {
            Some((Strong, MentionSource::Title))
        } else {
            match (description_strength(&description, &name), in_title) {
                (Some(Strong), _) => Some((Strong, MentionSource::Phrase)),
                (_, Some(_)) => Some((Weak, MentionSource::Title)),
                (Some(Weak), None) => Some((Weak, MentionSource::Mention)),
                (None, None) => None,
            }
        };
        if let Some((strength, source)) = found {
            seen.insert(name.clone());
            mentions.push(ProjectMention {
                name,
                registered_name: project.name.to_owned(),
                strength,
                source,
            });
        }
    }
    mentions
}

#[cfg(test)]
mod tests {
    use super::blank_non_prose;

    /// The answer is that of the chain of replacements in the original.
    #[test]
    fn leaves_a_space_where_a_path_started_the_text() {
        assert_eq!(
            blank_non_prose("/srv/x in the Website board"),
            " in the Website board"
        );
    }
}
