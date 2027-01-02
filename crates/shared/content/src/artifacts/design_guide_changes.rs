//! `src/shared/artifacts/design-guide-changes.ts`: the owner's changes on top of the default design guide.
//!
//! Only the changes are stored, so a new default reaches every rule the owner left alone.

use std::collections::{HashMap, HashSet};

use kangentic_shared_types::DesignGuideChange;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::design_guide::{DEFAULT_DESIGN_GUIDE_RULES, DesignGuideRule, GUIDE_RULE_SEPARATOR};
use crate::js::{self, Pattern};

/// One rule with the owner's change on it.
#[derive(Debug, Clone)]
struct GuideRow {
    id: String,
    /// The default's text, or `None` for a rule the owner added.
    base: Option<String>,
    /// The text in effect, or `None` for a rule they dropped.
    text: Option<String>,
    /// When it was changed, for a row that is.
    change: Option<ChangedAt>,
}

type ChangedAt = Option<String>;

/// One change as the settings list it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesignGuideDiffEntry {
    pub id: String,
    pub at: Option<String>,
    /// The rule ahead of it that is in effect.
    pub context: Option<String>,
    pub removed: Option<String>,
    pub added: Option<String>,
}

/// The paragraphs of a guide written as one text.
#[must_use]
pub fn guide_paragraphs(text: &str) -> Vec<String> {
    static BLANK_LINE: Pattern = Pattern::new(r"\n[ \t]*\n");
    BLANK_LINE
        .split(&js::unix_lines(text))
        .into_iter()
        .map(js::trim)
        .filter(|paragraph| !paragraph.is_empty())
        .map(str::to_owned)
        .collect()
}

fn guide_rows(rules: &[DesignGuideRule], changes: &[DesignGuideChange]) -> Vec<GuideRow> {
    let by_id: HashMap<&str, &DesignGuideChange> = changes
        .iter()
        .map(|change| (change.id.as_str(), change))
        .collect();
    let mut rows: Vec<GuideRow> = rules
        .iter()
        .map(|rule| {
            let base = Some(rule.text.to_string());
            let change = by_id.get(&*rule.key).filter(|change| change.text != base);
            GuideRow {
                id: rule.key.to_string(),
                text: change.map_or_else(|| base.clone(), |change| change.text.clone()),
                base,
                change: change.map(|change| change.at.clone()),
            }
        })
        .collect();
    let default_keys: HashSet<&str> = rules.iter().map(|rule| &*rule.key).collect();
    let mut waiting: Vec<&DesignGuideChange> = changes
        .iter()
        .filter(|change| {
            !default_keys.contains(change.id.as_str())
                && change.text.is_some()
                && !rows
                    .iter()
                    .any(|row| row.base.is_some() && row.text == change.text)
        })
        .collect();
    let place = |rows: &mut Vec<GuideRow>, change: &DesignGuideChange, index: usize| {
        let row = GuideRow {
            id: change.id.clone(),
            base: None,
            text: change.text.clone(),
            change: Some(change.at.clone()),
        };
        rows.insert(index.min(rows.len()), row);
    };
    // Two rules added after the same one keep the order they are stored in.
    let mut placed_after: HashMap<Option<&str>, usize> = HashMap::new();
    while !waiting.is_empty() {
        let mut later = Vec::new();
        for change in &waiting {
            let after = change.after.as_deref();
            let start = match after {
                None => 0,
                Some(id) => match rows.iter().position(|row| row.id == id) {
                    Some(index) => index + 1,
                    None => {
                        later.push(*change);
                        continue;
                    }
                },
            };
            let earlier = placed_after.entry(after).or_default();
            place(&mut rows, change, start + *earlier);
            *earlier += 1;
        }
        if later.len() == waiting.len() {
            for change in later {
                let end = rows.len();
                place(&mut rows, change, end);
            }
            break;
        }
        waiting = later;
    }
    rows
}

fn changes_of_rows(rows: Vec<GuideRow>) -> Vec<DesignGuideChange> {
    let mut after = None;
    let mut changes = Vec::new();
    for row in rows {
        let ahead = after.replace(row.id.clone());
        if let Some(at) = row.change {
            changes.push(DesignGuideChange {
                id: row.id,
                at,
                text: row.text,
                after: ahead,
            });
        }
    }
    changes
}

fn next_added_id(taken: &HashSet<String>) -> String {
    let mut number = 1;
    loop {
        let id = format!("added-{number}");
        if !taken.contains(&id) {
            return id;
        }
        number += 1;
    }
}

fn words_of(text: &str) -> Vec<String> {
    static WORD: Pattern = Pattern::with_flags(r"[\p{L}\p{N}]+", "u");
    let lowered = text.to_lowercase();
    let found = WORD.regex().find_iter(&lowered);
    found.map(|word| lowered[word.range()].to_owned()).collect()
}

/// How much of two texts' wording is shared, 0 to 1. Case, order and punctuation do not count.
#[must_use]
pub fn shared_wording(left: &str, right: &str) -> f64 {
    similarity(&words_of(left), &words_of(right))
}

/// How much of two word lists is shared, from 0 to 1.
fn similarity(left: &[String], right: &[String]) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    let mut counts: HashMap<&String, u32> = HashMap::new();
    for word in left {
        *counts.entry(word).or_default() += 1;
    }
    let mut shared = 0_u32;
    for word in right {
        if let Some(remaining) = counts.get_mut(word).filter(|remaining| **remaining > 0) {
            *remaining -= 1;
            shared += 1;
        }
    }
    let total = u32::try_from(left.len() + right.len()).unwrap_or(u32::MAX);
    f64::from(2 * shared) / f64::from(total)
}

const SAME_TEXT_SCORE: f64 = 100.0;
/// A paragraph that shares less than this with a rule is a new one, not an edit of it.
const MIN_EDIT_SIMILARITY: f64 = 0.4;

/// A rule and the paragraph it became. A rule with none was taken out, and a paragraph with none is new.
enum AlignedPair {
    Kept(GuideRow, String),
    TakenOut(GuideRow),
    New(String),
}

/// Pairs the rules with the paragraphs in order, so that the pairs are as alike as they can be.
fn align_rows(rows: Vec<GuideRow>, paragraphs: Vec<String>) -> Vec<AlignedPair> {
    let row_words: Vec<_> = rows
        .iter()
        .map(|row| words_of(row.text.as_deref().unwrap_or_default()))
        .collect();
    let paragraph_words: Vec<_> = paragraphs
        .iter()
        .map(|paragraph| words_of(paragraph))
        .collect();
    let pair_score = |row_index: usize, paragraph_index: usize| {
        let (row, paragraph) = (&rows[row_index], &paragraphs[paragraph_index]);
        if row.text.as_ref() == Some(paragraph) || row.base.as_ref() == Some(paragraph) {
            return SAME_TEXT_SCORE;
        }
        let score = similarity(&row_words[row_index], &paragraph_words[paragraph_index]);
        if score >= MIN_EDIT_SIMILARITY {
            score
        } else {
            0.0
        }
    };
    let scores: Vec<Vec<f64>> = (0..rows.len())
        .map(|row| {
            (0..paragraphs.len())
                .map(|paragraph| pair_score(row, paragraph))
                .collect()
        })
        .collect();
    let mut best = vec![vec![0.0_f64; paragraphs.len() + 1]; rows.len() + 1];
    for row in (0..rows.len()).rev() {
        for paragraph in (0..paragraphs.len()).rev() {
            let score = scores[row][paragraph];
            let paired = if score > 0.0 {
                score + best[row + 1][paragraph + 1]
            } else {
                0.0
            };
            best[row][paragraph] = best[row + 1][paragraph]
                .max(best[row][paragraph + 1])
                .max(paired);
        }
    }
    let mut pairs = Vec::new();
    let mut rows_left = rows.into_iter().enumerate().peekable();
    let mut paragraphs_left = paragraphs.into_iter().enumerate().peekable();
    while let (Some((row, _)), Some((paragraph, _))) = (rows_left.peek(), paragraphs_left.peek()) {
        let (row, paragraph) = (*row, *paragraph);
        let score = scores[row][paragraph];
        #[expect(clippy::float_cmp, reason = "the same sum was made the same way above")]
        let is_pair = score > 0.0 && best[row][paragraph] == score + best[row + 1][paragraph + 1];
        #[expect(clippy::float_cmp, reason = "one of the two was copied from the other")]
        let is_taken_out = best[row][paragraph] == best[row + 1][paragraph];
        if is_pair {
            let both = rows_left.next().zip(paragraphs_left.next());
            pairs.extend(both.map(|((_, row), (_, text))| AlignedPair::Kept(row, text)));
        } else if is_taken_out {
            pairs.extend(rows_left.next().map(|(_, row)| AlignedPair::TakenOut(row)));
        } else {
            pairs.extend(
                paragraphs_left
                    .next()
                    .map(|(_, text)| AlignedPair::New(text)),
            );
        }
    }
    pairs.extend(rows_left.map(|(_, row)| AlignedPair::TakenOut(row)));
    pairs.extend(paragraphs_left.map(|(_, text)| AlignedPair::New(text)));
    pairs
}

/// The guide's text with the changes in it.
#[must_use]
pub fn apply_guide_changes(rules: &[DesignGuideRule], changes: &[DesignGuideChange]) -> String {
    let texts: Vec<String> = guide_rows(rules, changes)
        .into_iter()
        .filter_map(|row| row.text)
        .collect();
    texts.join(GUIDE_RULE_SEPARATOR)
}

/// The changes that make the guide say `text`. A paragraph that was not touched keeps the time of the change
/// it had. A blank text is the default guide.
#[must_use]
pub fn guide_changes_from_text(
    rules: &[DesignGuideRule],
    text: &str,
    previous: &[DesignGuideChange],
    at: Option<&str>,
) -> Vec<DesignGuideChange> {
    let paragraphs = guide_paragraphs(text);
    if paragraphs.is_empty() {
        return Vec::new();
    }
    let changed_at = || Some(at.map(str::to_owned));
    let mut taken: HashSet<String> = rules
        .iter()
        .map(|rule| rule.key.to_string())
        .chain(previous.iter().map(|change| change.id.clone()))
        .collect();
    let edited = align_rows(guide_rows(rules, previous), paragraphs)
        .into_iter()
        .filter_map(|pair| match pair {
            AlignedPair::New(paragraph) => {
                let id = next_added_id(&taken);
                taken.insert(id.clone());
                Some(GuideRow {
                    id,
                    base: None,
                    text: Some(paragraph),
                    change: changed_at(),
                })
            }
            AlignedPair::TakenOut(row) if row.text.is_none() => Some(row),
            AlignedPair::TakenOut(row) => row.base.is_some().then(|| GuideRow {
                text: None,
                change: changed_at(),
                ..row
            }),
            AlignedPair::Kept(row, paragraph) if row.text.as_ref() == Some(&paragraph) => Some(row),
            AlignedPair::Kept(row, paragraph) => Some(GuideRow {
                change: if row.base.as_ref() == Some(&paragraph) {
                    None
                } else {
                    changed_at()
                },
                text: Some(paragraph),
                ..row
            }),
        })
        .collect();
    changes_of_rows(edited)
}

/// The owner's edit of the text they opened, on top of what the guide says now: an agent may have changed it
/// while the dialog was open.
#[must_use]
pub fn merge_guide_edit(current_text: &str, opened_text: &str, edited_text: &str) -> String {
    if js::trim(edited_text).is_empty() || current_text == opened_text {
        return edited_text.to_owned();
    }
    let opened: Vec<DesignGuideRule> = guide_paragraphs(opened_text)
        .into_iter()
        .enumerate()
        .map(|(index, text)| DesignGuideRule {
            key: format!("opened-{index}").into(),
            text: text.into(),
        })
        .collect();
    let edits = guide_changes_from_text(&opened, edited_text, &[], None);
    let current: Vec<DesignGuideRule> =
        align_rows(guide_rows(&opened, &[]), guide_paragraphs(current_text))
            .into_iter()
            .enumerate()
            .filter_map(|(index, pair)| match pair {
                AlignedPair::Kept(row, text) => Some((row.id, text)),
                AlignedPair::New(text) => Some((format!("since-{index}"), text)),
                AlignedPair::TakenOut(_) => None,
            })
            .map(|(key, text)| DesignGuideRule {
                key: key.into(),
                text: text.into(),
            })
            .collect();
    apply_guide_changes(&current, &edits)
}

/// The changes with one of them taken back.
#[must_use]
pub fn without_guide_change(
    rules: &[DesignGuideRule],
    changes: &[DesignGuideChange],
    id: &str,
) -> Vec<DesignGuideChange> {
    let rows = guide_rows(rules, changes).into_iter().filter_map(|row| {
        if row.id != id {
            return Some(row);
        }
        row.base.is_some().then(|| GuideRow {
            text: row.base.clone(),
            change: None,
            ..row
        })
    });
    changes_of_rows(rows.collect())
}

/// Each change with the rule ahead of it, in the guide's order.
#[must_use]
pub fn guide_diff(
    rules: &[DesignGuideRule],
    changes: &[DesignGuideChange],
) -> Vec<DesignGuideDiffEntry> {
    let mut context = None;
    let mut entries = Vec::new();
    for row in guide_rows(rules, changes) {
        let ahead = context.clone();
        if row.text.is_some() {
            context.clone_from(&row.text);
        }
        if let Some(at) = row.change {
            entries.push(DesignGuideDiffEntry {
                id: row.id,
                at,
                context: ahead,
                removed: row.base,
                added: row.text,
            });
        }
    }
    entries
}

/// The changes that still change something, each placed after the rule it follows now.
#[must_use]
pub fn settled_guide_changes(
    rules: &[DesignGuideRule],
    changes: &[DesignGuideChange],
) -> Vec<DesignGuideChange> {
    changes_of_rows(guide_rows(rules, changes))
}

/// The changes after one more: `id` names the rule, or `None` adds one at the end. No text drops the rule.
#[must_use]
pub fn with_guide_rule(
    rules: &[DesignGuideRule],
    changes: &[DesignGuideChange],
    id: Option<&str>,
    text: Option<&str>,
    at: &str,
) -> Vec<DesignGuideChange> {
    let mut rows = guide_rows(rules, changes);
    let changed_at = || Some(Some(at.to_owned()));
    let text = text.map(str::to_owned);
    if let Some(id) = id {
        rows.retain(|row| row.id != id || text.is_some() || row.base.is_some());
        for row in rows.iter_mut().filter(|row| row.id == id) {
            row.change = if text == row.base { None } else { changed_at() };
            row.text.clone_from(&text);
        }
    } else if text.is_some() {
        let ids = rows.iter().map(|row| &row.id);
        let taken = ids
            .chain(changes.iter().map(|change| &change.id))
            .cloned()
            .collect();
        rows.push(GuideRow {
            id: next_added_id(&taken),
            base: None,
            text,
            change: changed_at(),
        });
    }
    changes_of_rows(rows)
}

/// The rules as they stand with the changes, each with its id.
#[must_use]
pub fn guide_rules_in_effect(
    rules: &[DesignGuideRule],
    changes: &[DesignGuideChange],
) -> Vec<DesignGuideRule> {
    let rows = guide_rows(rules, changes).into_iter();
    rows.filter_map(|row| {
        Some(DesignGuideRule {
            key: row.id.into(),
            text: row.text?.into(),
        })
    })
    .collect()
}

/// The changes in `artifacts.designGuideChanges` of a settings file, without an entry a hand edit broke.
/// Settings that were read into an `ArtifactsConfig` hold them already.
///
/// `isStoredGuideChange` has no counterpart: reading a [`DesignGuideChange`] answers it.
#[must_use]
pub fn stored_guide_changes(stored: Option<&Value>) -> Vec<DesignGuideChange> {
    let entries = stored.and_then(Value::as_array).into_iter().flatten();
    entries
        // Serde would read a list as the fields in their order.
        .filter(|entry| entry.is_object())
        .filter_map(|entry| DesignGuideChange::deserialize(entry).ok())
        .collect()
}

/// The text of the default guide with the owner's changes in it.
#[must_use]
pub fn design_guide_in_effect(changes: &[DesignGuideChange]) -> String {
    apply_guide_changes(&DEFAULT_DESIGN_GUIDE_RULES, changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::{Case, load};
    use proptest::prelude::*;
    use serde_json::json;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    fn rules_and_changes(case: &Case) -> (Vec<DesignGuideRule>, Vec<DesignGuideChange>) {
        (case.argument(0), case.argument(1))
    }

    #[test]
    fn splits_a_guide_into_paragraphs() {
        for case in load(CRATE, "guide-paragraphs") {
            case.assert_returns(&guide_paragraphs(&case.argument::<String>(0)));
        }
    }

    #[test]
    fn puts_changes_on_the_rules() {
        for case in load(CRATE, "guide-changes") {
            let (rules, changes) = rules_and_changes(&case);
            case.assert_returns(&json!({
                "text": apply_guide_changes(&rules, &changes),
                "diff": guide_diff(&rules, &changes),
                "settled": settled_guide_changes(&rules, &changes),
                "inEffect": guide_rules_in_effect(&rules, &changes),
            }));
        }
    }

    #[test]
    fn reads_changes_out_of_an_edited_text() {
        for case in load(CRATE, "guide-changes-from-text") {
            let rules: Vec<DesignGuideRule> = case.argument(0);
            let previous: Vec<DesignGuideChange> = case.argument(2);
            let at: Option<String> = case.argument(3);
            let text: String = case.argument(1);
            case.assert_returns(&guide_changes_from_text(
                &rules,
                &text,
                &previous,
                at.as_deref(),
            ));
        }
    }

    #[test]
    fn merges_an_edit_with_what_changed_since() {
        for case in load(CRATE, "merge-guide-edit") {
            let [current, opened, edited] = [0, 1, 2].map(|index| case.argument::<String>(index));
            case.assert_returns(&merge_guide_edit(&current, &opened, &edited));
        }
    }

    #[test]
    fn changes_one_rule() {
        for case in load(CRATE, "with-guide-rule") {
            let (rules, changes) = rules_and_changes(&case);
            let id: Option<String> = case.argument(2);
            let text: Option<String> = case.argument(3);
            let at: String = case.argument(4);
            case.assert_returns(&with_guide_rule(
                &rules,
                &changes,
                id.as_deref(),
                text.as_deref(),
                &at,
            ));
        }
        for case in load(CRATE, "without-guide-change") {
            let (rules, changes) = rules_and_changes(&case);
            case.assert_returns(&without_guide_change(
                &rules,
                &changes,
                &case.argument::<String>(2),
            ));
        }
    }

    #[test]
    fn leaves_out_a_broken_entry() {
        for case in load(CRATE, "stored-guide-changes") {
            let artifacts: Option<Value> = case.argument(0);
            let stored = artifacts
                .as_ref()
                .and_then(|artifacts| artifacts.get("designGuideChanges"));
            let changes = stored_guide_changes(stored);
            case.assert_returns(&(&changes, design_guide_in_effect(&changes)));
        }
    }

    proptest! {
        /// The changes an edit gives make the guide say what was typed.
        #[test]
        fn an_edit_reads_back(texts in prop::collection::vec("[a-d]( [a-d]){0,4}", 1..7)) {
            let rules = ["a b c", "b c d", "d d a"].map(|text| DesignGuideRule {
                key: text.to_owned().into(),
                text: text.to_owned().into(),
            });
            // An added paragraph that says the same as a rule is taken for that rule, as in the original.
            let distinct: HashSet<&String> = texts.iter().collect();
            prop_assume!(distinct.len() == texts.len());
            let text = texts.join(GUIDE_RULE_SEPARATOR);
            let changes = guide_changes_from_text(&rules, &text, &[], None);
            prop_assert_eq!(apply_guide_changes(&rules, &changes), text);
        }
    }
}
