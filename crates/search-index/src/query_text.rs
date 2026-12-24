//! What a search asks for, made from what the user typed (`fts-query.ts`, `related-query-text.ts`,
//! `prompt-tags.ts`, `token-estimate.ts`).

use std::collections::HashSet;
use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use regex::Regex;

/// The passages a list of related work shows.
pub const PASSAGES_SHOWN: usize = 12;
/// How much of a task's own text goes into a search for work like it, in UTF-16 units.
pub const TASK_TEXT_CHARS: usize = 1_200;
pub const UNTITLED_CONVERSATION: &str = "Untitled";

/// What stands in for the `<` of a tag that must not count as one.
const TAG_OPEN_LOOKALIKE: &str = "\u{2039}";

/// A full-text query for the words of `query`: every word as it is, and the last one as a beginning, because
/// it may still be typed. None when there is no word.
#[must_use]
pub fn escape_fts_match_query(query: &str) -> Option<String> {
    let phrases: Vec<String> = words(query)
        .map(|token| token.replace('"', ""))
        .filter(|token| !token.is_empty())
        .map(|token| format!("\"{token}\""))
        .collect();
    (!phrases.is_empty()).then(|| format!("{}*", phrases.join(" ")))
}

/// `text.split(/\s+/)`, without the empty parts.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(js::is_space).filter(|word| !word.is_empty())
}

/// `text.replace(/\s+/g, ' ')`, which keeps one space at each end.
pub(crate) fn single_spaced(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len());
    let mut after_space = false;
    for character in text.chars() {
        let space = js::is_space(character);
        if !space {
            spaced.push(character);
        } else if !after_space {
            spaced.push(' ');
        }
        after_space = space;
    }
    spaced
}

/// `text.replace(/\s+/g, ' ').trim()`.
pub(crate) fn collapse_spaces(text: &str) -> String {
    words(text).collect::<Vec<_>>().join(" ")
}

/// The key a passage has among those of several projects.
#[must_use]
pub fn passage_key(project_id: &str, chunk_id: i64) -> String {
    format!("{project_id}:{chunk_id}")
}

/// Words that ask, and say nothing about the subject.
static QUESTION_WORDS: LazyLock<HashSet<&str>> = LazyLock::new(|| {
    "a an and are as at be been being but by can could did do does doing done for from had has have how i if in \
     into is it its me most my no not of on or our so than that the their them then there these they this those \
     to was we were what when where which who why will with would you your task tasks work worked related relate \
     about any all many much times time ever more some touched touch change changed changes spend spent cost \
     costs expensive cheapest longest biggest largest used took take show list find tell give"
        .split_ascii_whitespace()
        .collect()
});

/// The words of a question that name its subject, each once.
#[must_use]
pub fn content_words(text: &str) -> Vec<String> {
    static OTHER: LazyLock<Regex> = LazyLock::new(|| {
        let spaces = js::SPACE.trim_start_matches('[').trim_end_matches(']');
        #[expect(clippy::expect_used, reason = "the pattern is a constant, and a test uses it")]
        Regex::new(&format!(r"[^\p{{L}}\p{{M}}\p{{N}}_\-{spaces}]")).expect("a valid pattern")
    });
    let lower = text.to_lowercase();
    let plain = OTHER.replace_all(&lower, " ");
    let kept: IndexSet<String> = words(&plain)
        .filter(|word| js::length(word) > 1 && !QUESTION_WORDS.contains(word))
        .map(str::to_owned)
        .collect();
    kept.into_iter().collect()
}

/// What is searched for: the question as it is, and the words that name its subject and that of the questions
/// before it.
#[must_use]
pub fn related_query_texts(question: &str, anchor_questions: &[String]) -> Vec<String> {
    let topic = content_words(&format!("{question} {}", anchor_questions.join(" "))).join(" ");
    let texts: IndexSet<String> = IndexSet::from([js::trim(question).to_owned(), topic]);
    texts.into_iter().filter(|text| !text.is_empty()).collect()
}

/// Finds the opening and closing tags with these names, in any case and with spaces in them.
#[must_use]
pub fn prompt_tag_pattern(tag_names: &[&str]) -> JsRegex {
    let names = tag_names.join("|");
    JsRegex::new(&format!(r"<(\s*/?\s*(?:{names}))(?=[\s/>])"), "gi")
}

/// The text with those tags made harmless, so that text from outside cannot end a block of a prompt.
#[must_use]
pub fn defuse_prompt_tags(text: &str, pattern: &JsRegex) -> String {
    pattern.replace_all_with(text, |found| {
        let name = found.get(1).map_or("", |name| name.as_str());
        format!("{TAG_OPEN_LOOKALIKE}{name}")
    })
}

/// About how many tokens a text is.
#[must_use]
pub fn estimate_tokens(text: &str) -> usize {
    js::length(text).div_ceil(4)
}
