//! Colors for the code in a document's preview: `markdown-preview-highlight.ts`.

use kangentic_diff_editor::tokens::{Known, Language, LanguageId, Theme, languages};
use kangentic_diff_editor::view::draw::colorize::colorize;

/// The language a code block names, by its id, then by another name of it, then by an extension without its dot.
#[must_use]
pub fn language_for_fence<'a>(languages: &'a [Language], fence: &str) -> Option<&'a str> {
    let wanted = kangentic_shared_domain::js::trim(fence).to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let extension = format!(".{wanted}");
    let has = |names: &Option<Vec<String>>, wanted: &str| {
        names
            .iter()
            .flatten()
            .any(|name| name.to_lowercase() == wanted)
    };
    let by_id = |language: &&Language| language.id.to_lowercase() == wanted;
    let by_alias = |language: &&Language| has(&language.aliases, &wanted);
    let by_extension = |language: &&Language| has(&language.extensions, &extension);
    languages
        .iter()
        .find(by_id)
        .or_else(|| languages.iter().find(by_alias))
        .or_else(|| languages.iter().find(by_extension))
        .map(|language| language.id.as_str())
}

/// The block as markup. Nothing for a language nobody knows, and for a text its grammar gives up on, where the
/// original's promise fails and its caller shows the plain text. `known` is what this window has loaded: a JSON block has
/// no colors before a JSON file was opened.
#[must_use]
pub fn colorize_fenced_code(known: Known, code: &str, fence: &str, theme: Theme) -> Option<String> {
    let language = language_for_fence(languages(), fence)?;
    colorize(known, theme, LanguageId::new(language), code).ok()
}
