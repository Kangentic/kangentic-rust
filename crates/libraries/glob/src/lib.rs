//! `path.matchesGlob` of Node 24: whether a path fits a glob.
//!
//! Node answers with the minimatch it carries, and no library for Rust knows all of its patterns. This is the
//! part of minimatch 10 (Blue Oak Model License) and of its brace expansion (MIT) that an entry of the settings
//! can reach. An entry has no `\` by the time it gets here, so nothing is escaped, and no path starts with a
//! drive.
//!
//! A pattern becomes the same source of a regular expression as there, because its odd corners come from how
//! those texts are joined: `!(@(a))` takes any name, and `[[:alpha:]]-*` is refused.

mod glob_part;

use std::collections::HashSet;

use fancy_regex::{Regex, RegexBuilder};
use thiserror::Error;

use self::glob_part::PartPattern;

/// `EXPANSION_MAX`: how many patterns the braces of one may make.
const EXPANSION_MAX: usize = 100_000;
/// `maxGlobstarRecursion`
const MAX_GLOBSTAR_DEPTH: usize = 200;
/// What stands for a brace that is only text while braces are expanded.
const ESCAPED_OPEN: &str = "\0O";
const ESCAPED_CLOSE: &str = "\0C";

/// What one part of a path is held against.
enum Matcher {
    Text(String),
    /// Whether it takes a character as one, which only the flag `u` does. Without it `?` takes a unit of UTF-16.
    Pattern(Box<Regex>, bool),
}

/// Why a glob was refused, in the words of JavaScript.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct GlobError(String);

/// A glob, ready to be matched against many paths.
pub struct Glob {
    /// Each pattern as what stands between its `**`: one list when it has none.
    patterns: Vec<Vec<Vec<Matcher>>>,
}

impl Glob {
    /// Reads a glob with `/` between its parts. Node reads it again for each path, and ignores the case on Windows and macOS.
    ///
    /// # Errors
    /// When JavaScript refuses the expression it becomes.
    pub fn new(glob: &str, ignore_case: bool) -> Result<Self, GlobError> {
        let patterns = patterns_of(glob)?
            .iter()
            .map(|parts| {
                let sections = parts.split(|part| part == "**");
                let matchers = |section: &[String]| {
                    let parts = section.iter();
                    parts.map(|part| Matcher::new(part, ignore_case)).collect()
                };
                sections.map(matchers).collect()
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { patterns })
    }

    /// `path.matchesGlob(path, glob)`, for a path with `/` between its parts.
    #[must_use]
    pub fn matches(&self, path: &str) -> bool {
        let file: Vec<&str> = path.split('/').collect();
        self.patterns
            .iter()
            .any(|pattern| match_path(&file, pattern))
    }
}

/// The parts of each pattern a glob becomes.
fn patterns_of(glob: &str) -> Result<Vec<Vec<String>>, GlobError> {
    let mut seen = HashSet::new();
    let expanded = expand_braces(glob)?.into_iter();
    let parts = expanded
        .filter(|pattern| seen.insert(pattern.clone()))
        .map(|pattern| slash_split(&pattern))
        .collect();
    Ok(merge_patterns(resolve_dots(parts)))
}

/// Each unit of UTF-16 as a character. One of two units becomes two private ones. So does one that Rust takes
/// for another in any case and JavaScript does not without the flag `u`: the long s, the sharp S, the theta
/// symbol, and the signs for ohm, kelvin and angstrom.
fn as_utf16(text: &str) -> String {
    let mut units = [0; 2];
    text.chars()
        .flat_map(|character| {
            let encoded = character.encode_utf16(&mut units);
            let private =
                |unit: u16| char::from_u32(0xF_0000 + u32::from(unit)).unwrap_or(character);
            if let [first, second] = *encoded {
                [Some(private(first)), Some(private(second))]
            } else if matches!(
                character,
                '\u{17f}' | '\u{1e9e}' | '\u{3f4}' | '\u{2126}' | '\u{212a}' | '\u{212b}'
            ) {
                [Some(private(encoded[0])), None]
            } else {
                [Some(character), None]
            }
        })
        .flatten()
        .collect()
}

/// `slashSplit`: slashes in a row are one.
fn slash_split(pattern: &str) -> Vec<String> {
    let mut parts: Vec<String> = pattern.split('/').map(str::to_owned).collect();
    let last = parts.len() - 1;
    let mut index = 0;
    parts.retain(|part| {
        index += 1;
        index == 1 || index > last || !part.is_empty()
    });
    parts
}

/// What a part becomes. In an expression without the flag `u` each unit of UTF-16 is a character.
fn pattern_of(part: &str) -> PartPattern {
    match PartPattern::of(&as_utf16(part)) {
        of_units @ PartPattern::Expression { unicode: false, .. } => of_units,
        _ => PartPattern::of(part),
    }
}

impl Matcher {
    /// `parse(pattern)`
    fn new(part: &str, ignore_case: bool) -> Result<Self, GlobError> {
        let (source, unicode) = match pattern_of(part) {
            PartPattern::Text(text) => return Ok(Self::Text(text)),
            PartPattern::Expression { source, unicode } => (source, unicode),
        };
        let refused = |why: &str| {
            let flags = [
                if ignore_case { "i" } else { "" },
                if unicode { "u" } else { "" },
            ]
            .concat();
            GlobError(format!(
                "Invalid regular expression: /^{source}$/{flags}: {why}"
            ))
        };
        if unicode && has_identity_escape(&source) {
            return Err(refused("Invalid escape"));
        }
        // Rust repeats no group that is empty, which JavaScript does to no effect.
        let repeatable = ["*", "+", "?"]
            .iter()
            .fold(source.clone(), |source, repeat| {
                source.replace(&format!("(?:){repeat}"), "(?:)")
            });
        RegexBuilder::new(&format!("^(?:{repeatable})$"))
            .case_insensitive(ignore_case)
            .backtrack_limit(usize::MAX)
            .build()
            .map(|regex| Self::Pattern(Box::new(regex), unicode))
            .map_err(|_| refused("Nothing to repeat"))
    }

    fn matches(&self, part: &str) -> bool {
        match self {
            Self::Text(text) => text == part,
            // With no limit set, the only error left is one of memory.
            Self::Pattern(regex, true) => regex.is_match(part).unwrap_or(false),
            Self::Pattern(regex, false) => regex.is_match(&as_utf16(part)).unwrap_or(false),
        }
    }
}

/// Whether the source escapes a character outside a class that needs no escape, which JavaScript refuses with
/// the flag `u`.
fn has_identity_escape(source: &str) -> bool {
    let mut characters = source.chars();
    let mut in_class = false;
    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                let escaped = characters.next();
                let is_allowed =
                    escaped.is_some_and(|escaped| r"^$\.*+?()[]{}|/".contains(escaped));
                if !in_class && !is_allowed {
                    return true;
                }
            }
            '[' => in_class = true,
            ']' => in_class = false,
            _ => {}
        }
    }
    false
}

// The patterns of one glob.

/// `braceExpand(pattern)`
fn expand_braces(pattern: &str) -> Result<Vec<String>, GlobError> {
    let has_braces = pattern.match_indices('{').any(|(at, _)| {
        let inside = pattern[at + 1..].split('{').next().unwrap_or_default();
        inside.contains('}')
    });
    if !has_braces {
        return Ok(vec![pattern.to_owned()]);
    }
    let escaped = pattern
        .strip_prefix("{}")
        .map(|rest| format!("{ESCAPED_OPEN}{ESCAPED_CLOSE}{rest}"));
    let expanded = expand(escaped.as_deref().unwrap_or(pattern), true)?;
    let restored = expanded
        .into_iter()
        .map(|text| text.replace(ESCAPED_OPEN, "{").replace(ESCAPED_CLOSE, "}"));
    Ok(restored.collect())
}

/// `balanced('{', '}', text)`: what is before the first pair, in it and after it.
fn balanced(text: &str) -> Option<(&str, &str, &str)> {
    let mut opens = Vec::new();
    // The widest pair that closed while an earlier `{` stayed open.
    let mut widest: Option<(usize, usize)> = None;
    for (at, character) in text.char_indices() {
        if character == '{' {
            opens.push(at);
        } else if character == '}'
            && let Some(open) = opens.pop()
        {
            if opens.is_empty() {
                widest = Some((open, at));
                break;
            }
            if widest.is_none_or(|(left, _)| open < left) {
                widest = Some((open, at));
            }
        }
    }
    let (open, close) = widest?;
    Some((&text[..open], &text[open + 1..close], &text[close + 1..]))
}

/// `parseCommaParts(text)`: the parts between the commas that are in no inner pair.
fn comma_parts(text: &str) -> Vec<String> {
    let Some((before, inside, after)) = balanced(text) else {
        return text.split(',').map(str::to_owned).collect();
    };
    let mut parts: Vec<String> = before.split(',').map(str::to_owned).collect();
    let last = parts.pop().unwrap_or_default();
    // Without a text after it, that is one empty part.
    let mut rest = comma_parts(after).into_iter();
    let joined = rest.next().unwrap_or_default();
    parts.push(format!("{last}{{{inside}}}{joined}"));
    parts.extend(rest);
    parts
}

/// `expand_(text, max, isTop)`
fn expand(text: &str, is_top: bool) -> Result<Vec<String>, GlobError> {
    let Some((before, inside, after)) = balanced(text) else {
        return Ok(vec![text.to_owned()]);
    };
    let ends = if after.is_empty() {
        vec![String::new()]
    } else {
        expand(after, false)?
    };
    let with_ends = |middle: &str| {
        let ends = ends.iter();
        ends.map(|end| format!("{before}{{{middle}}}{end}"))
            .collect()
    };
    if before.ends_with('$') {
        return Ok(with_ends(inside));
    }
    let sequence = sequence_of(inside)?;
    let is_sequence = sequence.is_some();
    let middles = match sequence {
        Some(sequence) => sequence,
        None if !inside.contains(',') => {
            let after_comma = after.split_once(',').map(|(_, rest)| rest);
            if after_comma.is_some_and(|rest| rest.contains('}')) {
                return expand(&format!("{before}{{{inside}{ESCAPED_CLOSE}{after}"), true);
            }
            return Ok(vec![text.to_owned()]);
        }
        None => {
            let parts = comma_parts(inside);
            if let [only] = parts.as_slice() {
                let inner = expand(only, false)?;
                if let [one] = inner.as_slice() {
                    return Ok(with_ends(one));
                }
                let inner: Vec<String> = inner.iter().map(|one| format!("{{{one}}}")).collect();
                expand_all(&inner)?
            } else {
                expand_all(&parts)?
            }
        }
    };
    let expanded = middles
        .iter()
        .flat_map(|middle| ends.iter().map(move |end| format!("{before}{middle}{end}")))
        .filter(|expanded| !is_top || is_sequence || !expanded.is_empty())
        .take(EXPANSION_MAX);
    Ok(expanded.collect())
}

fn expand_all(parts: &[String]) -> Result<Vec<String>, GlobError> {
    let mut expanded = Vec::new();
    for part in parts {
        expanded.extend(expand(part, false)?);
    }
    Ok(expanded)
}

/// What `1..9`, `01..09..2` or `a..e` counts through.
///
/// # Errors
/// When the step is zero. The original then counts for seconds, until its list is as long as one can be.
fn sequence_of(text: &str) -> Result<Option<Vec<String>>, GlobError> {
    let parts: Vec<&str> = text.split("..").collect();
    let (from, to, step) = match parts.as_slice() {
        [from, to] => (*from, *to, None),
        [from, to, step] => (*from, *to, Some(*step)),
        _ => return Ok(None),
    };
    let is_number = |text: &str| {
        let digits = text.strip_prefix('-').unwrap_or(text);
        !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
    };
    let letter = |text: &str| match text.as_bytes() {
        [byte] if byte.is_ascii_alphabetic() => Some(i64::from(*byte)),
        _ => None,
    };
    if step.is_some_and(|step| !is_number(step)) {
        return Ok(None);
    }
    let number = |text: &str| text.parse::<i64>().unwrap_or(i64::MAX);
    let (start, end, is_letters) = match (letter(from), letter(to)) {
        (Some(start), Some(end)) => (start, end, true),
        _ if is_number(from) && is_number(to) => (number(from), number(to), false),
        _ => return Ok(None),
    };
    let is_padded = |text: &&str| {
        let digits = text.strip_prefix('-').unwrap_or(text).as_bytes();
        matches!(digits, [b'0', next, ..] if next.is_ascii_digit())
    };
    let width = from.len().max(to.len());
    let padded = parts.iter().any(is_padded);
    let step = step.map_or(1, |step| number(step).saturating_abs());
    if step == 0 {
        return Err(GlobError("Invalid array length".to_owned()));
    }
    let step = if end < start { -step } else { step };
    let counted = std::iter::successors(Some(start), |at| at.checked_add(step))
        .take_while(|at| if end < start { *at >= end } else { *at <= end })
        .take(EXPANSION_MAX);
    let written = counted.map(|at| {
        if is_letters {
            let letter = u8::try_from(at).map_or(' ', char::from);
            return if letter == '\\' {
                String::new()
            } else {
                letter.to_string()
            };
        }
        let digits = at.unsigned_abs().to_string();
        let sign = if at < 0 { "-" } else { "" };
        let zeros = width.saturating_sub(sign.len() + digits.len());
        let zeros = if padded {
            "0".repeat(zeros)
        } else {
            String::new()
        };
        format!("{sign}{zeros}{digits}")
    });
    Ok(Some(written.collect()))
}

fn is_plain(part: Option<&String>) -> bool {
    part.is_some_and(|part| !matches!(part.as_str(), "" | "." | ".."))
}

fn position_of(parts: &[String], wanted: &str, from: usize) -> Option<usize> {
    let found = parts.iter().skip(from).position(|part| part == wanted)?;
    Some(from + found)
}

/// `firstPhasePreProcess(globParts)`: takes out `.`, `..` and repeated `**`.
fn resolve_dots(mut patterns: Vec<Vec<String>>) -> Vec<Vec<String>> {
    loop {
        let mut did_something = false;
        let mut index = 0;
        while index < patterns.len() {
            let mut added = Vec::new();
            did_something |= resolve_dots_of(&mut patterns[index], &mut added);
            patterns.append(&mut added);
            index += 1;
        }
        if !did_something {
            return patterns;
        }
    }
}

fn resolve_dots_of(parts: &mut Vec<String>, added: &mut Vec<Vec<String>>) -> bool {
    let mut did_something = false;
    let mut from = 0;
    while let Some(at) = position_of(parts, "**", from) {
        while parts.get(at + 1).is_some_and(|next| next == "**") {
            parts.remove(at + 1);
        }
        let leads_up = parts.get(at + 1).is_some_and(|next| next == "..");
        if !leads_up || !is_plain(parts.get(at + 2)) || !is_plain(parts.get(at + 3)) {
            from = at + 1;
            continue;
        }
        did_something = true;
        parts.remove(at);
        let mut other = parts.clone();
        "**".clone_into(&mut other[at]);
        added.push(other);
        from = at;
    }
    let mut index = 1;
    while index + 1 < parts.len() {
        if matches!(parts[index].as_str(), "." | "") {
            did_something = true;
            parts.remove(index);
        } else {
            index += 1;
        }
    }
    if parts.len() == 2 && parts[0] == "." && matches!(parts[1].as_str(), "." | "") {
        did_something = true;
        parts.pop();
    }
    let mut from = 1;
    while let Some(at) = position_of(parts, "..", from) {
        let before = at.checked_sub(1).and_then(|before| parts.get(before));
        if !is_plain(before) || before.is_some_and(|before| before == "**") {
            from = at + 1;
            continue;
        }
        did_something = true;
        let needs_dot = at == 1 && parts.get(at + 1).is_some_and(|next| next == "**");
        parts.splice(at - 1..=at, needs_dot.then(|| ".".to_owned()));
        if parts.is_empty() {
            parts.push(String::new());
        }
        from = at.saturating_sub(1);
    }
    did_something
}

/// `secondPhasePreProcess(globParts)`: two patterns of which one covers the other become one.
fn merge_patterns(mut patterns: Vec<Vec<String>>) -> Vec<Vec<String>> {
    for left in 0..patterns.len() {
        let merged = (left + 1..patterns.len())
            .find_map(|right| Some((right, merge(&patterns[left], &patterns[right])?)));
        if let Some((right, merged)) = merged {
            patterns[left].clear();
            patterns[right] = merged;
        }
    }
    patterns.retain(|parts| !parts.is_empty());
    patterns
}

/// `partsMatch(a, b, true)`
fn merge(left: &[String], right: &[String]) -> Option<Vec<String>> {
    let is_covered = |part: &str| !part.is_empty() && !part.starts_with('.') && part != "**";
    let (mut at_left, mut at_right) = (0, 0);
    let mut merged = Vec::new();
    // Whether the right one is the wider.
    let mut right_is_wider: Option<bool> = None;
    while let (Some(one), Some(other)) = (left.get(at_left), right.get(at_right)) {
        if one == other {
            merged.push(one.clone());
            at_left += 1;
            at_right += 1;
        } else if one == "**" && left.get(at_left + 1) == Some(other) {
            merged.push(one.clone());
            at_left += 1;
        } else if other == "**" && right.get(at_right + 1) == Some(one) {
            merged.push(other.clone());
            at_right += 1;
        } else {
            let is_right = if one == "*" && is_covered(other) {
                false
            } else if other == "*" && is_covered(one) {
                true
            } else {
                return None;
            };
            if right_is_wider.is_some_and(|before| before != is_right) {
                return None;
            }
            right_is_wider = Some(is_right);
            merged.push("*".to_owned());
            at_left += 1;
            at_right += 1;
        }
    }
    (left.len() == right.len()).then_some(merged)
}

// The match.

fn match_path(file: &[&str], pattern: &[Vec<Matcher>]) -> bool {
    if let [head, between @ .., tail] = pattern {
        match_globstar(file, head, between, tail)
    } else {
        pattern.iter().all(|parts| match_parts(file, parts))
    }
}

/// `#matchOne`: each part by its own matcher.
fn match_parts(file: &[&str], pattern: &[Matcher]) -> bool {
    file.len() == pattern.len()
        && pattern
            .iter()
            .zip(file)
            .all(|(matcher, part)| matcher.matches(part))
}

/// What `**` does not walk through.
fn stops_globstar(part: &str) -> bool {
    part.starts_with('.')
}

/// `#matchGlobstar`
fn match_globstar(
    file: &[&str],
    head: &[Matcher],
    between: &[Vec<Matcher>],
    tail: &[Matcher],
) -> bool {
    if file.len() < head.len() + tail.len() {
        return false;
    }
    let end = file.len() - tail.len();
    if !match_parts(&file[..head.len()], head) || !match_parts(&file[end..], tail) {
        return false;
    }
    if between.is_empty() {
        let middle = &file[head.len()..end];
        let is_open = !middle.iter().any(|part| stops_globstar(part));
        return is_open && !(middle.is_empty() && tail.is_empty());
    }
    // How many parts the sections before each one have.
    let lengths = between.iter().map(Vec::len);
    let before: Vec<usize> = lengths
        .scan(0, |sum, length| {
            let before = *sum;
            *sum += length;
            Some(before)
        })
        .collect();
    // The last place where a section may start. The original counts the parts before the section that is as far
    // from the other end, not those after it. So `**/a/b/**/c/**` does not find `a/b/c`.
    let sections: Vec<Section> = between
        .iter()
        .zip(before.iter().rev())
        .map(|(matchers, before)| Section {
            matchers,
            last_start: end.checked_sub(before + matchers.len()),
        })
        .collect();
    match_sections(file, head.len(), &sections, 0, !tail.is_empty()).unwrap_or(false)
}

/// What a glob has between two `**`.
struct Section<'a> {
    matchers: &'a [Matcher],
    last_start: Option<usize>,
}

/// `#matchGlobStarBodySections`, from this part of the file on. `None` says that no other try can match either.
fn match_sections(
    file: &[&str],
    from: usize,
    sections: &[Section],
    depth: usize,
    has_tail: bool,
) -> Option<bool> {
    let Some((section, rest)) = sections.split_first() else {
        // The original looks at the parts of the tail again. So `**/a/**/.env` finds nothing.
        let is_open = !file[from..].iter().any(|part| stops_globstar(part));
        return Some(is_open && (has_tail || from < file.len()));
    };
    for start in from..=section.last_start? {
        let end = start + section.matchers.len();
        if depth < MAX_GLOBSTAR_DEPTH && match_parts(&file[start..end], section.matchers) {
            let answer = match_sections(file, end, rest, depth + 1, has_tail);
            if answer != Some(false) {
                return answer;
            }
        }
        if stops_globstar(file[start]) {
            return Some(false);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Node matches without regard to case on Windows and macOS, where the recordings are made. The one with case is of
    /// minimatch with what Node gives it on Linux.
    #[test]
    fn answers_as_node_does() {
        for (name, ignore_case) in [
            ("matches-glob", true),
            ("random-globs", true),
            ("matches-glob-with-case", false),
        ] {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name) {
                let (glob, paths): (String, Vec<String>) = (case.argument(0), case.argument(1));
                let matched: Vec<String> = match Glob::new(&glob, ignore_case) {
                    Ok(glob) => {
                        let matched = paths.into_iter().filter(|path| glob.matches(path));
                        matched.collect()
                    }
                    Err(error) => vec![error.to_string()],
                };
                case.assert_returns(&matched);
            }
        }
    }

    #[test]
    fn makes_the_same_patterns() {
        for name in ["patterns", "random-patterns"] {
            for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name) {
                let glob: String = case.argument(0);
                case.assert_returns(&patterns_of(&glob).unwrap());
            }
        }
    }

    /// Many a slip in an expression changes what only few names show. Two spots are written another way for Rust: `&` and
    /// `~` in a class have a `\` before them, and a class of everything is no `[^]`.
    #[test]
    fn makes_the_same_expressions() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "expressions") {
            let part: String = case.argument(0);
            let made = match pattern_of(&part) {
                PartPattern::Text(text) => serde_json::json!(text),
                PartPattern::Expression { source, unicode } => {
                    let units: Vec<u16> = source
                        .chars()
                        .flat_map(
                            |character| match u32::from(character).checked_sub(0xF_0000) {
                                Some(unit) => vec![u16::try_from(unit).unwrap()],
                                None => character.encode_utf16(&mut [0; 2]).to_vec(),
                            },
                        )
                        .collect();
                    let source = String::from_utf16(&units).unwrap();
                    let source = source.replace(r"\&", "&").replace(r"\~", "~");
                    serde_json::json!([source.replace(r"[\s\S]", "[^]"), unicode])
                }
            };
            case.assert_returns(&made);
        }
    }

    /// Not a recording, because Node takes 40 seconds to hold so many patterns against each other. Node 24.15 says
    /// that each glob matches its `last` and not its `next`.
    #[test]
    fn makes_only_so_many_patterns_of_a_brace() {
        for (glob, last, next) in [
            ("{1..100001}", "100000", "100001"),
            ("{a,b}{1..60000}", "b40000", "b40001"),
        ] {
            let patterns = expand_braces(glob).unwrap();
            let has = |pattern: &str| patterns.iter().any(|known| known == pattern);
            assert!(has(last) && !has(next), "{glob}");
        }
    }

    #[test]
    fn minds_the_case_when_told_and_that_of_plain_text_always() {
        for ignore_case in [true, false] {
            let glob = Glob::new("src/*.JSON", ignore_case).unwrap();
            assert_eq!(glob.matches("src/a.json"), ignore_case);
            assert!(!glob.matches("SRC/a.JSON"));
        }
    }
}
