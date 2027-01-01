//! What one line may not show.

use std::collections::{HashMap, HashSet};

use regex::Regex;
use thiserror::Error;

use crate::patterns::{given_looking, looking, pattern};

/// Names that stand for anybody in a home folder.
const STAND_INS: [&str; 26] = [
    "dev",
    "developer",
    "user",
    "username",
    "users",
    "name",
    "you",
    "me",
    "someone",
    "somebody",
    "test",
    "tester",
    "runner",
    "runneradmin",
    "builder",
    "public",
    "default",
    "shared",
    "linuxbrew",
    "root",
    "ubuntu",
    "node",
    "alice",
    "bob",
    "example",
    "x",
];

const KEYS: [&str; 13] = [
    r"(?-u:\b)gh[pousr]_[A-Za-z0-9]{36}",
    r"(?-u:\b)github_pat_[A-Za-z0-9_]{60,}",
    r"(?-u:\b)glpat-[A-Za-z0-9_-]{20}",
    r"(?-u:\b)sk-(?:ant|proj|or)-[A-Za-z0-9_-]{24,}",
    r"(?-u:\b)AKIA[0-9A-Z]{16}(?-u:\b)",
    r"(?-u:\b)xox[abeoprs]-[A-Za-z0-9_-]{20,}",
    r"(?-u:\b)AIza[A-Za-z0-9_-]{35}(?-u:\b)",
    r"(?-u:\b)lin_(?:api|oauth)_[A-Za-z0-9_]{32,}",
    r"(?-u:\b)npm_[A-Za-z0-9]{36}(?-u:\b)",
    r"(?-u:\b)ATATT3x[A-Za-z0-9_=-]{40,}",
    r"(?-u:\b)cio[A-Za-z0-9]{32}(?-u:\b)",
    r"(?-u:\b)eyJ[A-Za-z0-9_-]{16,}\.eyJ[A-Za-z0-9_-]{16,}\.[A-Za-z0-9_-]{24,}",
    r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?:\\r|\\n|\s)*[A-Za-z0-9+/=]{60}",
];

/// What each of them begins with. As one `RegexSet` they took ten times as long, because their long repeats
/// make a table that does not fit, and it is made again and again.
const KEY_STARTS: [&str; 13] = [
    "gh",
    "github_pat_",
    "glpat-",
    "sk-",
    "AKIA",
    "xox",
    "AIza",
    "lin_",
    "npm_",
    "ATATT3x",
    "cio",
    "eyJ",
    "-----BEGIN ",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Home,
    Address,
    Key,
    Name,
    Notes,
    NotesFile,
    Owner,
    WeakSpot,
}

impl Kind {
    pub fn says(self) -> &'static str {
        match self {
            Self::Home => "a home folder",
            Self::Address => "an email address",
            Self::Key => "what looks like a key or a token",
            Self::Name => "the name of another project",
            Self::Owner => "\"the owner\". Give the reason itself",
            Self::Notes => "a path in the private notes",
            Self::NotesFile => "a file of the private notes",
            Self::WeakSpot => "words that tell of a weak spot",
        }
    }

    /// What only gets a word in a history that is not cleaned yet.
    pub fn is_for_later(self) -> bool {
        matches!(self, Self::Owner | Self::Notes)
    }
}

/// The file outside the repo. Its patterns are JSON strings in the dialect of `as_ascii`.
#[derive(Clone, Debug, Default)]
pub struct List {
    pub names: Vec<String>,
    pub weak_spots: Vec<String>,
}

/// Words of the list. `regex` is fast, and knows no look around, which a pattern of the list may use.
enum Told {
    Plain(Regex),
    Looking(fancy_regex::Regex),
}

impl Told {
    fn new(words: &str) -> Result<Self, NoPattern> {
        let plain = as_ascii(words, r"(?-u:\b)", r"(?-u:\B)");
        match Regex::new(&format!("(?i){plain}")) {
            Ok(plain) => Ok(Self::Plain(plain)),
            Err(_) => {
                let looking = as_ascii(words, LOOKING_EDGE, LOOKING_INSIDE);
                given_looking(&format!("(?i){looking}"))
                    .map(Self::Looking)
                    .ok_or(NoPattern)
            }
        }
    }

    fn is_in(&self, line: &str) -> bool {
        match self {
            Self::Plain(words) => words.is_match(line),
            Self::Looking(words) => is_found(words, line),
        }
    }
}

const LOOKING_EDGE: &str =
    r"(?:(?<=[A-Za-z0-9_])(?![A-Za-z0-9_])|(?<![A-Za-z0-9_])(?=[A-Za-z0-9_]))";
const LOOKING_INSIDE: &str =
    r"(?:(?<=[A-Za-z0-9_])(?=[A-Za-z0-9_])|(?<![A-Za-z0-9_])(?![A-Za-z0-9_]))";

/// Finds the kinds in one line.
pub struct LineReader {
    user_name: String,
    stand_ins: HashSet<&'static str>,
    made_up: Regex,
    home_folder: fancy_regex::Regex,
    dashed_home: fancy_regex::Regex,
    address: fancy_regex::Regex,
    no_person: Regex,
    each_key: Vec<Regex>,
    named_key: Regex,
    pub(super) in_order: Regex,
    notes: fancy_regex::Regex,
    owner: Regex,
    weak_spot: Regex,
    names_authors: Regex,
    named: Option<Regex>,
    told: Vec<Told>,
    /// What each pattern that looks behind needs at least. `regex` finds it at once, and the slow one
    /// sees only those lines. Without that a range of 40 commits took three times as long.
    maybe_home: Regex,
    maybe_address: Regex,
    maybe_notes: Regex,
}

#[derive(Debug, Error)]
#[error("it is no JSON, or a weak spot in it is no regular expression")]
pub struct NoPattern;

/// How evenly a text uses its characters, in bits. Words stay below 3.5 and random text of this length is above it.
fn randomness(text: &str) -> f64 {
    let mut counts = HashMap::new();
    for character in text.chars() {
        *counts.entry(character).or_insert(0u32) += 1;
    }
    let length = text.chars().count() as f64;
    counts
        .values()
        .map(|&count| f64::from(count) / length)
        .map(|share| -share * share.log2())
        .sum()
}

/// In the list `\b`, `\w`, `\d` and their opposites know the letters of ASCII alone, and `\<` is only that character.
fn as_ascii(words: &str, edge: &str, inside: &str) -> String {
    let mut text = String::new();
    let mut rest = words.chars();
    while let Some(one) = rest.next() {
        match (one, if one == '\\' { rest.next() } else { None }) {
            (_, Some('b')) => text += edge,
            (_, Some('B')) => text += inside,
            (_, Some('w')) => text += "[A-Za-z0-9_]",
            (_, Some('W')) => text += "[^A-Za-z0-9_]",
            (_, Some('d')) => text += "[0-9]",
            (_, Some('D')) => text += "[^0-9]",
            (_, Some(other @ ('<' | '>'))) => text.push(other),
            (_, Some(other)) => text.extend(['\\', other]),
            (_, None) => text.push(one),
        }
    }
    text
}

/// A pattern that gave up on a line did not look at all of it, so that counts as found.
fn is_found(pattern: &fancy_regex::Regex, line: &str) -> bool {
    pattern.is_match(line).unwrap_or(true)
}

/// Whether the first group found such a thing, at any place of the line.
fn has_group(pattern: &fancy_regex::Regex, line: &str, is_one: impl Fn(&str) -> bool) -> bool {
    pattern.captures_iter(line).any(|found| match found {
        Ok(found) => found.get(1).is_some_and(|group| is_one(group.as_str())),
        Err(_) => true,
    })
}

impl LineReader {
    /// `user_name` is whose computer this is.
    pub fn new(list: &List, user_name: &str) -> Result<Self, NoPattern> {
        let names: Vec<String> = list
            .names
            .iter()
            .map(|name| {
                name.chars()
                    .map(|one| {
                        if "-_ ".contains(one) {
                            "[-_ ]?".to_owned()
                        } else {
                            regex::escape(&one.to_string())
                        }
                    })
                    .collect()
            })
            .collect();
        let any = names.join("|");
        Ok(Self {
            user_name: user_name.to_lowercase(),
            stand_ins: STAND_INS.into_iter().chain(["u"]).collect(),
            made_up: pattern(
                r"(?:^|/)(?:fixtures|tests|examples|record)/|[._-]tests?\.[A-Za-z0-9_]+$|/tests?\.rs$",
            ),
            home_folder: looking(
                r"(?:[\\/]+Users|[A-Za-z]:[\\/]+users|(?<![A-Za-z0-9_.~}\])-])/(?:home|c/users))[\\/]+([\p{L}\p{N}_][\p{L}\p{N}_.-]*)",
            ),
            dashed_home: looking(r"(?<![A-Za-z0-9_-])(?:[A-Za-z]-)?-Users-([\p{L}\p{N}_]+)"),
            address: looking(
                r"(?i)(?:(?<![A-Za-z0-9_.+/@\\:-])|(?<=mailto:)|(?<=\\[nrt]))(?!git@)[a-z0-9][A-Za-z0-9_.+-]*@((?:[a-z0-9-]+\.)+[a-z]{2,})(?![A-Za-z0-9_-])",
            ),
            no_person: pattern(
                r"(?i)(?:^|\.)(?:example|test|invalid|localhost|local|internal|lan)$|(?:^|\.)example\.[a-z.]+$|^[a-z]\.[a-z]+$|(?:^|\.)visualstudio\.com$|^users\.noreply\.github\.com$|^(?:github|gitlab|bitbucket|anthropic|kangentic)\.(?:com|org)$|^(?:ssh\.)?dev\.azure\.com$|\.(?:png|jpe?g|gif|svg|webp|ico|icns)$",
            ),
            each_key: KEYS.iter().map(|key| pattern(key)).collect(),
            named_key: pattern(
                r#"(?i-u)(?:api[_-]?key|secret|token|passw(?:or)?d|passphrase)["']?(?u:[\s\u{FEFF}])*[:=](?u:[\s\u{FEFF}])*["']([A-Za-z0-9_+/=-]{24,})["']"#,
            ),
            in_order: pattern(r"(?i-u)0123456789|123456789[0a]|abcdefgh|A{16}|x{8}"),
            notes: looking(
                r#"(?<![A-Za-z0-9_-])(?<!refs/)port/(?:results|tasks|trials|e2e|inventory|public|[A-Za-z0-9_-]+\.(?:md|json))(?![A-Za-z0-9_])|['"]port['"], ?['"](?:results|tasks|trials|e2e|inventory)"#,
            ),
            owner: pattern(r"(?i-u)(?-u:\b)the owner(?-u:\b)"),
            weak_spot: pattern(
                r"(?i-u)(?-u:\b)(?:vulnerabilit(?:y|ies)|exploit(?:s|ed|able)?|security (?:hole|flaw|bug)s?|weak spots?|attackers? (?:can|could|may))(?-u:\b)",
            ),
            maybe_home: pattern(r"-Users-|(?:[\\/]Users|:[\\/]+users|/home|/c/users)[\\/]"),
            maybe_address: pattern(r"(?i)@(?:[a-z0-9-]+\.)+[a-z]{2,}"),
            maybe_notes: pattern(
                r#"port/(?:results|tasks|trials|e2e|inventory|public|[A-Za-z0-9_-]+\.(?:md|json))|['"]port['"], ?['"]"#,
            ),
            names_authors: pattern(
                r"(?i)(?:^|/)(?:(?:LICENSE|NOTICE|COPYING)(?:[.-][A-Za-z0-9_.-]+)?|THIRD_PARTY_NOTICES|notices/[^/]+)$",
            ),
            named: (!names.is_empty())
                .then(|| {
                    Regex::new(&format!(
                        "(?i)(?:^|(?-i:[^A-Za-z0-9]))(?:{any})(?:$|(?-i:[^A-Za-z0-9]))"
                    ))
                })
                .transpose()
                .map_err(|_| NoPattern)?,
            told: list
                .weak_spots
                .iter()
                .map(|words| Told::new(words))
                .collect::<Result<_, _>>()?,
        })
    }

    fn is_person(&self, found: &str, file: Option<&str>) -> bool {
        let name = found.trim_end_matches(['.', '-']).to_lowercase();
        name == self.user_name
            || (!self.stand_ins.contains(name.as_str())
                && !file.is_some_and(|file| self.made_up.is_match(file)))
    }

    fn has_key(&self, line: &str) -> bool {
        // The shortest key has 20 characters.
        if line.len() < 20 {
            return false;
        }
        let is_key = |key: &Regex| {
            key.find_iter(line)
                .any(|key| !self.in_order.is_match(key.as_str()))
        };
        KEY_STARTS
            .iter()
            .zip(&self.each_key)
            .any(|(start, key)| line.contains(start) && is_key(key))
            || line.contains(['"', '\''])
                && self.named_key.captures_iter(line).any(|found| {
                    let value = &found[1];
                    value.bytes().any(|one| one.is_ascii_digit())
                        && value.bytes().any(|one| one.is_ascii_alphabetic())
                        && !self.in_order.is_match(value)
                        && randomness(value) > 4.0
                })
    }

    /// `file` is none for the text of a commit.
    pub fn read(&self, line: &str, file: Option<&str>) -> Vec<Kind> {
        let mut kinds = Vec::new();
        // A pattern that looks around is slow, so a plain word is looked for first.
        let has_home = self.maybe_home.is_match(line)
            && [&self.dashed_home, &self.home_folder]
                .iter()
                .any(|home| has_group(home, line, |name| self.is_person(name, file)));
        if has_home {
            kinds.push(Kind::Home);
        }
        if self.maybe_address.is_match(line)
            && has_group(&self.address, line, |domain| {
                !self.no_person.is_match(domain)
            })
            && !file.is_some_and(|file| self.names_authors.is_match(file))
        {
            kinds.push(Kind::Address);
        }
        if self.has_key(line) {
            kinds.push(Kind::Key);
        }
        if self
            .named
            .as_ref()
            .is_some_and(|names| names.is_match(line))
        {
            kinds.push(Kind::Name);
        }
        if self.maybe_notes.is_match(line) && is_found(&self.notes, line) {
            kinds.push(Kind::Notes);
        }
        if file.is_none() && self.owner.is_match(line) {
            kinds.push(Kind::Owner);
        }
        if self.told.iter().any(|words| words.is_in(line))
            || (file.is_none() && self.weak_spot.is_match(line))
        {
            kinds.push(Kind::WeakSpot);
        }
        kinds
    }
}
