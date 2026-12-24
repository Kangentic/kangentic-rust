//! The languages monaco knows, and the grammar of each.
//!
//! Both come from monaco itself. `fixtures/tokens.ts` reads them out of the package, and `scripts/port-check.mjs`
//! fails when a file there is not what the package says.

use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

use serde::Deserialize;
use serde_json::Value;

use super::grammar::Grammar;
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
    static LANGUAGES: LazyLock<Vec<Language>> =
        LazyLock::new(|| recorded(include_str!("../../fixtures/languages.json")).unwrap_or_default());
    &LANGUAGES
}

/// What reads a language's text.
pub(super) enum Support {
    Json,
    Grammar(&'static Grammar),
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

    /// The language a grammar means by a name, a kind of file (`text/javascript`) or an id.
    pub(super) fn named(name: &str) -> Self {
        static NAMES: LazyLock<(HashMap<String, usize>, HashMap<String, usize>)> = LazyLock::new(|| {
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
        static GRAMMARS: LazyLock<Vec<OnceLock<Option<Grammar>>>> =
            LazyLock::new(|| languages().iter().map(|_| OnceLock::new()).collect());
        let language = self.language()?;
        if language.id == "json" {
            return Some(Support::Json);
        }
        let index = usize::from(self.0).checked_sub(1)?;
        GRAMMARS
            .get(index)?
            .get_or_init(|| Grammar::compile(&language.id, &recorded_for(&language.id)?["grammar"]).ok())
            .as_ref()
            .map(Support::Grammar)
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
        for language in languages()
            .iter()
            .filter(|language| !["json", "plaintext"].contains(&language.id.as_str()))
        {
            let recorded = recorded_for(&language.id).expect("a language with no recording");
            let grammar = Grammar::compile(&language.id, &recorded["grammar"]).expect("a grammar");
            assert_eq!(grammar.unreadable(), Vec::<String>::new(), "{}", language.id);
        }
    }
}
