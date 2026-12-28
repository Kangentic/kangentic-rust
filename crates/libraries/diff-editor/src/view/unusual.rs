//! Characters that look like others or cannot be seen. A port of `unicodeTextModelHighlighter.js`, of `getWordAtText`, and
//! of what `unicodeHighlighter.js` tells of each.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::LazyLock;

use serde::Deserialize;

use super::banner::Many;
use super::characters::{is_basic_ascii, is_high_surrogate, is_space};
use super::coloring::Coloring;
use super::text::Text;
use super::told::{Message, Word};
use super::words::is_separator;
use kangentic_shared_domain::js::decode_uri_component;

use crate::ranges::{Position, Range};
use crate::tokens::TokenType;

/// What a text has of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    All(Vec<Range>),
    /// Too many to show any.
    Many(Many),
}

/// With more than these none is shown.
const MOST: usize = 1000;
/// How much of a long line is looked at for a word.
const LONGEST: usize = 1000;
/// The name of what can be done about one, and the title of the list of it.
pub const SETTINGS: &str = "Configure Unicode Highlight Options";
const COMMAND: &str = "command:editor.action.unicodeHighlight.showExcludeOptions";

#[derive(Deserialize)]
struct Recorded {
    cases: [Case; 1],
}

#[derive(Deserialize)]
struct Case {
    output: Characters,
}

/// The table of monaco, which has it from <https://github.com/hediet/vscode-unicode-data>.
#[derive(Deserialize)]
struct Characters {
    /// By language: a character, then the one it looks like, one after the other.
    alike: BTreeMap<String, Vec<u32>>,
    invisible: HashSet<u32>,
}

static CHARACTERS: LazyLock<Option<Characters>> = LazyLock::new(|| {
    let text = include_str!("../../fixtures/unusual-characters.json");
    let recorded: Recorded = serde_json::from_str(text).ok()?;
    let [Case { output }] = recorded.cases;
    Some(output)
});

impl Characters {
    /// What each character is taken for by readers of all of these languages.
    fn alike(&self, languages: &[&str]) -> HashMap<u32, u32> {
        let pairs = |name: &str| {
            let list = self.alike.get(name).map_or(&[][..], Vec::as_slice);
            list.chunks_exact(2).map(|pair| (pair[0], pair[1]))
        };
        let mut known = languages
            .iter()
            .copied()
            .filter(|name| !name.starts_with('_') && self.alike.contains_key(*name));
        let mut own: HashMap<u32, u32> = pairs(known.next().unwrap_or("_default")).collect();
        for name in known {
            let other: HashSet<u32> = pairs(name).map(|(character, _)| character).collect();
            own.retain(|character, _| other.contains(character));
        }
        let mut all: HashMap<u32, u32> = pairs("_common").collect();
        all.extend(own);
        all
    }
}

/// Why a character is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reason {
    Invisible,
    /// It looks like this one.
    Like(u32),
}

/// Finds them, for the language of the reader.
#[derive(Clone, Debug)]
pub struct Unusual {
    language: String,
    alike: HashMap<u32, u32>,
}

impl Unusual {
    #[must_use]
    pub fn new(language: &str) -> Self {
        let characters = CHARACTERS.as_ref();
        Self {
            language: language.to_owned(),
            alike: characters.map_or_else(HashMap::new, |characters| characters.alike(&[language])),
        }
    }

    /// Where they are. One of two units is there twice, as in the original, unless its line ends with it.
    #[must_use]
    pub fn find(&self, text: &Text) -> Found {
        let mut found = Vec::new();
        let mut invisible = 0;
        for (index, line) in text.lines().iter().enumerate() {
            for at in (0..line.len()).filter(|at| !is_basic_ascii(&line[*at..=*at])) {
                let start = at - usize::from(at > 0 && is_high_surrogate(line[at - 1]));
                let end = at + 1 + usize::from(at + 2 < line.len() && is_high_surrogate(line[at]));
                let Some(reason) = self.reason(first_of(&line[start..end])) else {
                    continue;
                };
                if self.is_usual_in(word_at(line, start)) {
                    continue;
                }
                invisible += usize::from(reason == Reason::Invisible);
                if found.len() == MOST {
                    // The one that is too many counts.
                    let has_more_alike = MOST + 1 - invisible >= invisible;
                    return Found::Many(if has_more_alike {
                        Many::Alike
                    } else {
                        Many::Invisible
                    });
                }
                let place = |offset| Position::new(index + 1, offset + 1);
                found.push(Range::new(place(start), place(end)));
            }
        }
        Found::All(found)
    }

    fn reason(&self, character: u32) -> Option<Reason> {
        if is_invisible(character) {
            return Some(Reason::Invisible);
        }
        self.alike.get(&character).map(|other| Reason::Like(*other))
    }

    /// Whether a word is in another script as a whole.
    fn is_usual_in(&self, word: &[u16]) -> bool {
        let mut has_other = false;
        for character in char::decode_utf16(word.iter().copied()) {
            let character =
                character.map_or_else(|lone| u32::from(lone.unpaired_surrogate()), u32::from);
            if is_ascii(character) {
                return false;
            }
            has_other |= self.reason(character).is_none();
        }
        has_other
    }

    /// What is told of one that was found.
    #[must_use]
    pub fn message(&self, text: &Text, coloring: &Coloring, range: Range) -> Option<Message> {
        let line = text.line(range.start.line);
        let character = first_of(line.get(range.start.column - 1..range.end.column - 1)?);
        let reason = self.reason(character)?;
        let mut told = Told::default();
        told.say("The character ");
        told.name(character);
        let why = match reason {
            Reason::Invisible => {
                told.say(" is invisible.");
                "{\"kind\":1}".to_owned()
            }
            Reason::Like(other) => {
                let kind = if is_ascii(other) {
                    "ASCII character"
                } else {
                    "character"
                };
                told.say(&format!(" could be confused with the {kind} "));
                told.name(other);
                told.say(", which is more common in source code.");
                let other = char::from_u32(other).unwrap_or_default().to_string();
                format!(
                    "{{\"kind\":0,\"confusableWith\":{},\"notAmbiguousInLocales\":{}}}",
                    serde_json::Value::from(other),
                    serde_json::Value::from(self.languages_with(character)),
                )
            }
        };
        let asked = format!(
            "[{{\"codePoint\":{character},\"reason\":{why},\"inComment\":false,\"inString\":{}}}]",
            is_all(TokenType::String, text, coloring, range)
        );
        Some(told.with_settings(range, &asked))
    }

    /// The languages in which it is not taken for another.
    fn languages_with(&self, character: u32) -> Vec<String> {
        let characters = CHARACTERS.as_ref().into_iter();
        let names = characters.flat_map(|characters| {
            let names = characters
                .alike
                .keys()
                .filter(|name| !name.starts_with('_'));
            names.filter(|name| {
                let alike = characters.alike(&[self.language.as_str(), name.as_str()]);
                !alike.contains_key(&character)
            })
        });
        names.cloned().collect()
    }
}

/// Whether it is worth looking for them: `mightContainNonBasicASCII`.
#[must_use]
pub fn may_have_unusual(text: &Text) -> bool {
    text.lines().iter().any(|line| !is_basic_ascii(line))
}

/// Whether it is not shown, which is in a comment.
#[must_use]
pub fn is_in_comment(text: &Text, coloring: &Coloring, range: Range) -> bool {
    is_all(TokenType::Comment, text, coloring, range)
}

/// `testTokensInRange`. The token that starts where the range ends counts too.
fn is_all(kind: TokenType, text: &Text, coloring: &Coloring, range: Range) -> bool {
    let (start, end) = (range.start.column - 1, range.end.column - 1);
    let mut from = 0;
    let tokens = coloring.tokens(text, range.start.line);
    let mut around = tokens.into_iter().filter(|(to, _)| {
        let is_around = from <= end && *to > start;
        from = *to;
        is_around
    });
    around.all(|(_, style)| style.token_type == kind)
}

/// The words of a message, and the Markdown they come from, which is what is copied.
#[derive(Default)]
struct Told {
    words: Vec<Word>,
    markdown: String,
}

impl Told {
    fn say(&mut self, text: &str) {
        self.words.push(Word::Plain(text.to_owned()));
        self.markdown.push_str(text);
    }

    fn code(&mut self, code: &str) {
        self.words.push(Word::Code(code.to_owned()));
        let is_tick = code == "`";
        self.markdown.push_str(&if is_tick {
            "`` ` ``".to_owned()
        } else {
            format!("`{code}`")
        });
    }

    /// `formatCodePointMarkdown`
    fn name(&mut self, character: u32) {
        self.code(&format!("U+{character:04x}"));
        if !is_invisible(character) {
            self.say(" \"");
            self.code(&char::from_u32(character).unwrap_or_default().to_string());
            self.say("\"");
        }
    }

    fn with_settings(mut self, range: Range, asked: &str) -> Message {
        let (text, title) = ("Adjust settings", SETTINGS);
        let url = format!("{COMMAND}?{}", encoded_twice(asked));
        let link = format!("&nbsp;[{text}]({url} \"{title}\")");
        self.markdown.push_str(&link);
        self.words.push(Word::Plain("\u{A0}".to_owned()));
        self.words.push(Word::Link {
            text,
            title: title.to_owned(),
            url,
            href: String::new(),
        });
        Message {
            range,
            words: self.words,
            copied: Some(self.markdown),
            is_wider: true,
        }
    }
}

/// What `Adjust settings` in a message asks about.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Character {
    code_point: u32,
    reason: Marked,
    in_comment: bool,
    in_string: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Marked {
    /// 0 for one that looks like another, 1 for one that cannot be seen, and 2 for any other that is not ASCII.
    kind: u8,
    #[serde(default)]
    not_ambiguous_in_locales: Vec<String>,
}

impl Character {
    /// Reads it from the address of the link, or nothing from any other link.
    #[must_use]
    pub fn from_url(url: &str) -> Option<Self> {
        let asked = url.strip_prefix(COMMAND)?.strip_prefix('?')?;
        let [character]: [Self; 1] =
            serde_json::from_str(&decode_uri_component(&decode_uri_component(asked)?)?).ok()?;
        Some(character)
    }

    /// What can be done about it: `ShowExcludeOptions`. In the original each writes a setting that no editor of the app
    /// reads, so none does anything. Kept.
    #[must_use]
    pub fn choices(&self) -> Vec<String> {
        let languages = self
            .reason
            .not_ambiguous_in_locales
            .iter()
            .filter(|_| self.reason.kind == 0);
        let mut choices: Vec<String> = languages
            .map(|name| {
                format!("Allow unicode characters that are more common in the language \"{name}\".")
            })
            .collect();
        let name = if is_invisible(self.code_point) {
            "(invisible character)".to_owned()
        } else {
            format!(
                "\"{}\"",
                char::from_u32(self.code_point).unwrap_or_default()
            )
        };
        choices.push(format!(
            "Exclude U+{:04x} {name} from being highlighted",
            self.code_point
        ));
        if self.in_comment || self.in_string {
            let place = if self.in_comment {
                "comments"
            } else {
                "strings"
            };
            choices.push(format!("Disable highlighting of characters in {place}"));
        }
        let kind = match self.reason.kind {
            0 => "ambiguous",
            1 => "invisible",
            _ => "non basic ASCII",
        };
        choices.push(format!("Disable highlighting of {kind} characters"));
        choices
    }
}

/// `encodeURIComponent`, and then what `URI.toString` does to that.
fn encoded_twice(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        let kept = byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte);
        // Writing into a text cannot fail.
        let _ = if kept {
            write!(encoded, "{}", char::from(byte))
        } else if b"!'()*".contains(&byte) {
            write!(encoded, "%{byte:02X}")
        } else {
            write!(encoded, "%25{byte:02X}")
        };
    }
    encoded
}

fn is_invisible(character: u32) -> bool {
    let characters = CHARACTERS.as_ref();
    characters.is_some_and(|characters| characters.invisible.contains(&character))
}

fn is_ascii(character: u32) -> bool {
    u16::try_from(character).is_ok_and(|unit| is_basic_ascii(&[unit]))
}

/// `codePointAt(0)`
fn first_of(units: &[u16]) -> u32 {
    let first = char::decode_utf16(units.iter().copied()).next();
    first.map_or(0, |first| {
        first.map_or_else(|lone| u32::from(lone.unpaired_surrogate()), u32::from)
    })
}

/// The word around a character, or nothing where it is in none.
fn word_at(line: &[u16], at: usize) -> &[u16] {
    // The original counts its middle from the column, which is one more.
    let from = if line.len() > LONGEST {
        (at + 1).saturating_sub(LONGEST / 2)
    } else {
        0
    };
    let to = if line.len() > LONGEST {
        line.len().min(at + 1 + LONGEST / 2)
    } else {
        line.len()
    };
    let line = &line[from..to];
    let at = at - from;
    let belongs = |unit: &u16| !is_separator(*unit) && !is_space(*unit);
    if !belongs(&line[at]) {
        return &[];
    }
    let mut start = line[..at]
        .iter()
        .rposition(|unit| !belongs(unit))
        .map_or(0, |before| before + 1);
    let end = line[at..]
        .iter()
        .position(|unit| !belongs(unit))
        .map_or(line.len(), |after| at + after);
    let is = |index: usize, test: fn(&u8) -> bool| {
        u8::try_from(line[index]).is_ok_and(|byte| test(&byte))
    };
    // A number with a point is a word of its own, up to where its letters and digits end.
    if start > 0 && line[start - 1] == u16::from(b'.') && is(start, u8::is_ascii_digit) {
        while is(start, |byte| byte.is_ascii_alphanumeric() || *byte == b'_') {
            start += 1;
        }
        if start == at {
            return &[];
        }
    }
    &line[start..end]
}
