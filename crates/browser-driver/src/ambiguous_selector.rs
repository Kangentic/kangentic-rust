//! Strict selector matching, for the browser tools that act on one element.
//!
//! A selector used to resolve to its first match in document order, which could be a hidden duplicate
//! or a button in a form behind an open dialog. An agent clicked "Save" there, the click landed on the
//! backdrop, and nothing said the selector had matched twice. So a strict resolve counts the visible
//! matches and refuses to pick when there is more than one.
//!
//! "Visible" is the agent's word for a match a user could act on: connected, laid out with a box that
//! has a size, not `visibility: hidden`, and not inside an `inert` part of the page.

use serde::Serialize;
use serde_json::Value;

use crate::js;

/// How many matches a refusal describes. The total still counts them all.
pub const AMBIGUOUS_CANDIDATE_LIMIT: usize = 5;

/// The longest a described field may be. Every field comes from the page, and an `aria-label` of
/// megabytes would otherwise ride whole into the agent's error.
pub const CANDIDATE_FIELD_MAX_CHARS: usize = 200;

/// The longest selector a candidate may carry. A cut CSS path is invalid or names another element, so
/// a longer one drops the candidate and is never clipped.
pub const CANDIDATE_SELECTOR_MAX_CHARS: usize = 2000;

/// One visible match, described so the agent can tell them apart and pick.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectorCandidate {
    #[serde(serialize_with = "js::serialize")]
    pub index: f64,
    pub tag: String,
    /// Visible text or `aria-label`, whitespace collapsed and clipped.
    pub text: String,
    pub id: Option<String>,
    pub role: Option<String>,
    pub aria_label: Option<String>,
    pub name: Option<String>,
    /// Inside an open dialog.
    pub in_dialog: bool,
    /// Whether a click at its centre would hit this element. `false` means something covers it, and
    /// `None` that the centre is outside the viewport, so the page cannot say.
    pub topmost: Option<bool>,
    /// Viewport box in CSS pixels, rounded.
    #[serde(rename = "box")]
    pub bounds: CandidateBox,
    /// A CSS path unique in the document right now. Retry with it to pick this match.
    pub selector: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CandidateBox {
    #[serde(serialize_with = "js::serialize")]
    pub x: f64,
    #[serde(serialize_with = "js::serialize")]
    pub y: f64,
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
}

/// A string field, clipped, or `None` when it is not a string.
fn clipped(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .map(|text| js::clip(text, CANDIDATE_FIELD_MAX_CHARS))
}

fn number_or_zero(value: Option<&Value>) -> f64 {
    value.and_then(Value::as_f64).unwrap_or(0.0)
}

/// The candidates a page described, checked field by field.
///
/// The page runs our expression, but a script on it can patch what that expression calls, so the shape
/// is not trusted. An entry with no selector, or one past [`CANDIDATE_SELECTOR_MAX_CHARS`], cannot be
/// retried and is dropped. Any other field of the wrong type reads as empty.
#[must_use]
pub fn parse_selector_candidates(value: Option<&Value>) -> Vec<SelectorCandidate> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries
        .iter()
        .take(AMBIGUOUS_CANDIDATE_LIMIT)
        .filter_map(|entry| {
            let entry = entry.as_object()?;
            let selector = entry.get("selector")?.as_str()?;
            if js::length(selector) > CANDIDATE_SELECTOR_MAX_CHARS {
                return None;
            }
            let bounds = entry.get("box").and_then(Value::as_object);
            let side = |name: &str| number_or_zero(bounds.and_then(|bounds| bounds.get(name)));
            Some(SelectorCandidate {
                index: number_or_zero(entry.get("index")),
                tag: clipped(entry.get("tag")).unwrap_or_default(),
                text: clipped(entry.get("text")).unwrap_or_default(),
                id: clipped(entry.get("id")),
                role: clipped(entry.get("role")),
                aria_label: clipped(entry.get("ariaLabel")),
                name: clipped(entry.get("name")),
                in_dialog: entry.get("inDialog") == Some(&Value::Bool(true)),
                topmost: entry.get("topmost").and_then(Value::as_bool),
                bounds: CandidateBox {
                    x: side("x"),
                    y: side("y"),
                    width: side("width"),
                    height: side("height"),
                },
                selector: selector.to_owned(),
            })
        })
        .collect()
}

/// More than one element a user could act on matches, so nothing was done.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{} visible elements match the selector.", js::number_text(*.total))]
pub struct AmbiguousSelectorError {
    pub selector: String,
    /// A number of the page's, so it is kept as JavaScript has it.
    pub total: f64,
    pub candidates: Vec<SelectorCandidate>,
}

/// The agent's sentence for a refusal. With no candidates (every one was dropped as one it could not
/// retry with) it does not point at a candidate's selector.
#[must_use]
pub fn ambiguous_selector_detail(error: &AmbiguousSelectorError) -> String {
    const SCOPE_HINT: &str = "scope the selector to its container (for example [role=dialog] \
        button:has-text(\"Save\")), or pass strict: false to act on the first match.";
    let total = js::number_text(error.total);
    let selector = &error.selector;
    let refused = format!("{total} visible elements match {selector}, so nothing was done.");
    if error.candidates.is_empty() {
        return format!(
            "{refused} None of them could be described with a selector to retry, so {SCOPE_HINT}"
        );
    }
    format!(
        "{refused} Retry with one candidate's selector, or {SCOPE_HINT} \
         A candidate with topmost: false is covered by another element."
    )
}
