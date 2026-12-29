//! The languages monaco knows, and the grammar of each.
//!
//! Both come from monaco itself. `fixtures/tokens.ts` reads them out of the package, and `scripts/port-check.mjs`
//! fails when a file there is not what the package says.

use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

use serde::Deserialize;
use serde_json::Value;

use super::brackets::BracketKinds;
use super::grammar::Grammar;
use super::js_regex::JsRegex;
use super::theme::recorded;

/// A language as `monaco.languages.getLanguages()` lists it.
#[derive(Debug, Deserialize)]
pub struct Language {
    pub id: String,
    pub aliases: Option<Vec<String>>,
    pub extensions: Option<Vec<String>>,
    mimetypes: Option<Vec<String>>,
}

/// A language by its number. The default is a language monaco does not know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct LanguageId(u8);

/// Every language, in monaco's order.
#[must_use]
pub fn languages() -> &'static [Language] {
    static LANGUAGES: LazyLock<Vec<Language>> = LazyLock::new(|| {
        recorded(include_str!("../../fixtures/languages.json")).unwrap_or_default()
    });
    &LANGUAGES
}

/// What reads a language's text.
pub(super) enum Support {
    Json,
    Grammar(&'static Grammar),
}

/// What monaco is told of a language besides its grammar.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Configuration {
    brackets: Vec<(String, String)>,
    colorized_bracket_pairs: Option<Vec<(String, String)>>,
    /// As JavaScript writes a pattern: `/source/g`.
    word_pattern: Option<String>,
    off_side: bool,
    markers: Option<MarkerSources>,
}

#[derive(Deserialize)]
struct MarkerSources {
    start: String,
    end: String,
}

/// What starts and ends a part of a text that has a name, such as `#region`.
pub(crate) struct Markers {
    pub(crate) start: JsRegex,
    pub(crate) end: JsRegex,
}

impl Configuration {
    /// What the language calls a word. None of them has a flag that changes what is found.
    fn word(&self) -> Option<JsRegex> {
        let (source, _) = self
            .word_pattern
            .as_deref()?
            .strip_prefix('/')?
            .rsplit_once('/')?;
        JsRegex::new(source, false)
    }
}

/// What the viewer has to know of a language besides its colors.
#[derive(Default)]
pub(crate) struct Settings {
    pub(crate) brackets: BracketKinds,
    /// Whether a block ends with its last line of text, as in Python. The blank lines after it are not part of it.
    pub(crate) off_side: bool,
    /// What it calls a word, when that is not what the others do.
    pub(crate) word: Option<JsRegex>,
    pub(crate) markers: Option<Markers>,
}

/// One place for each language, filled when it is first asked for.
fn one_each<T>() -> Vec<OnceLock<T>> {
    languages().iter().map(|_| OnceLock::new()).collect()
}

impl LanguageId {
    fn at(index: usize) -> Self {
        Self(u8::try_from(index + 1).unwrap_or(0))
    }

    fn language(self) -> Option<&'static Language> {
        languages().get(usize::from(self.0).checked_sub(1)?)
    }

    /// The language with this id.
    #[must_use]
    pub fn new(id: &str) -> Self {
        languages()
            .iter()
            .position(|language| language.id == id)
            .map_or_else(Self::default, Self::at)
    }

    /// The name monaco has for it, or an empty text for a language it does not know.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.language().map_or("", |language| language.id.as_str())
    }

    /// Whether its blocks end by indentation alone, which decides how far an indent guide goes.
    #[must_use]
    pub fn off_side(self) -> bool {
        self.settings().off_side
    }

    /// The language a grammar means by a name, a kind of file (`text/javascript`) or an id.
    pub(super) fn named(name: &str) -> Self {
        static NAMES: LazyLock<(HashMap<String, usize>, HashMap<String, usize>)> =
            LazyLock::new(|| {
                let (mut names, mut mimetypes) = (HashMap::new(), HashMap::new());
                // A later language takes a name from an earlier one.
                for (index, language) in languages().iter().enumerate() {
                    names.insert(language.id.to_lowercase(), index);
                    for alias in language.aliases.iter().flatten() {
                        names.insert(alias.to_lowercase(), index);
                    }
                    let own = language.mimetypes.clone().unwrap_or_default();
                    if own.is_empty() {
                        mimetypes.insert(format!("text/x-{}", language.id), index);
                    }
                    mimetypes.extend(own.into_iter().map(|name| (name, index)));
                }
                (names, mimetypes)
            });
        let (names, mimetypes) = &*NAMES;
        names
            .get(&name.to_lowercase())
            .or_else(|| mimetypes.get(name))
            .map_or_else(Self::default, |index| Self::at(*index))
    }

    /// What reads this language, or nothing for one that has no colors.
    pub(super) fn support(self) -> Option<Support> {
        static GRAMMARS: LazyLock<Vec<OnceLock<Option<Grammar>>>> = LazyLock::new(one_each);
        let language = self.language()?;
        if language.id == "json" {
            return Some(Support::Json);
        }
        let index = usize::from(self.0).checked_sub(1)?;
        GRAMMARS
            .get(index)?
            .get_or_init(|| {
                Grammar::compile(&language.id, &recorded_for(&language.id)?["grammar"]).ok()
            })
            .as_ref()
            .map(Support::Grammar)
    }

    /// What monaco is told of this language besides its grammar.
    pub(crate) fn settings(self) -> &'static Settings {
        static SETTINGS: LazyLock<Vec<OnceLock<Settings>>> = LazyLock::new(one_each);
        static UNKNOWN: LazyLock<Settings> = LazyLock::new(Settings::default);
        let place = usize::from(self.0)
            .checked_sub(1)
            .and_then(|index| SETTINGS.get(index));
        let (Some(place), Some(language)) = (place, self.language()) else {
            return &UNKNOWN;
        };
        place.get_or_init(|| {
            let read =
                |mut recorded: Value| serde_json::from_value(recorded["configuration"].take()).ok();
            let configuration: Configuration = recorded_for(&language.id)
                .and_then(read)
                .unwrap_or_default();
            Settings {
                brackets: BracketKinds::new(
                    &configuration.brackets,
                    configuration.colorized_bracket_pairs.as_deref(),
                ),
                off_side: configuration.off_side,
                word: configuration.word(),
                markers: configuration.markers.and_then(|markers| {
                    Some(Markers {
                        start: JsRegex::new(&markers.start, false)?,
                        end: JsRegex::new(&markers.end, false)?,
                    })
                }),
            }
        })
    }
}

/// What monaco says of one language. Only its own line is read, because all of them together are half a megabyte.
fn recorded_for(id: &str) -> Option<Value> {
    #[derive(Deserialize)]
    struct Case {
        output: Value,
    }
    let start = format!("{{\"input\":[\"{id}\"],");
    let line = include_str!("../../fixtures/grammars.json")
        .lines()
        .map(str::trim_start)
        .find(|line| line.starts_with(&start))?;
    let case: Case = serde_json::from_str(line.trim_end_matches(',')).ok()?;
    Some(case.output)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pattern Rust cannot read would never match, and say nothing.
    #[test]
    fn every_grammar_and_every_pattern_in_it_can_be_read() {
        let id_of = |language: &'static Language| language.id.as_str();
        let ids = languages().iter().map(id_of);
        // Unoptimized, all of them one after the other take twelve seconds.
        std::thread::scope(|scope| {
            for id in ids.filter(|id| !["json", "plaintext"].contains(id)) {
                scope.spawn(move || can_be_read(id));
            }
        });
    }

    fn can_be_read(id: &str) {
        let recorded = recorded_for(id).expect("a language with no recording");
        let grammar = Grammar::compile(id, &recorded["grammar"]).expect("a grammar");
        assert_eq!(grammar.unreadable(), Vec::<String>::new(), "{id}");
        let has_word = recorded["configuration"]["wordPattern"].is_string();
        let settings = LanguageId::new(id).settings();
        assert_eq!(settings.word.is_some(), has_word, "{id}");
        let has_markers = recorded["configuration"]["markers"].is_object();
        assert_eq!(settings.markers.is_some(), has_markers, "{id}");
    }
}
