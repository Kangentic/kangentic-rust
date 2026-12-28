//! What a selector means, and the expressions that look for it inside the page.
//!
//! The expressions are JavaScript because the page runs them. Their text is the original's, byte for byte.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::js;

/// What a selector is matched against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SelectorKind {
    Css,
    /// The whole visible text: `text="Cancel"`.
    Text,
    /// A part of the visible text: `text*="Cancel"` or `:has-text("Cancel")`.
    TextContains,
    /// The accessible name: `aria="Cancel"`.
    Aria,
}

/// A selector the agent wrote, taken apart. Text that carries none of the prefixes above is CSS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectorSpec {
    pub kind: SelectorKind,
    pub value: String,
    /// The CSS written before a trailing `:has-text(...)`. The text is looked for among the elements it
    /// selects, so `[role=dialog] button:has-text("Save")` never matches a button outside the dialog.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
}

/// Which element an action takes when a selector matches several.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectorMatch {
    /// The first in document order, hidden ones included.
    #[default]
    First,
    /// The only one a user could act on, or an [`AmbiguousSelectorError`](crate::ambiguous_selector::AmbiguousSelectorError).
    Only,
}

#[expect(
    clippy::expect_used,
    reason = "the patterns are constants a test compiles"
)]
fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("a valid pattern")
}

/// `prefix` and a value: in double quotes, in single quotes, or bare to the end of the line.
fn prefixed(prefix: &str) -> Regex {
    pattern(&format!(
        r#"^{prefix}=(?:"([^"]*)"|'([^']*)'|([^\n\r\u{{2028}}\u{{2029}}]+))$"#
    ))
}

static TEXT: LazyLock<Regex> = LazyLock::new(|| prefixed("text"));
static TEXT_CONTAINS: LazyLock<Regex> = LazyLock::new(|| prefixed(r"text\*"));
static ARIA: LazyLock<Regex> = LazyLock::new(|| prefixed("aria"));
static HAS_TEXT: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#":has-text\((?:"([^"]*)"|'([^']*)')\)"#));

/// Reads a selector.
#[must_use]
pub fn parse_selector_spec(selector: &str) -> SelectorSpec {
    let trimmed = js::trim(selector);
    let spec = |kind, value: &str| SelectorSpec {
        kind,
        value: value.to_owned(),
        scope: None,
    };
    let prefixes = [
        (&TEXT, SelectorKind::Text),
        (&TEXT_CONTAINS, SelectorKind::TextContains),
        (&ARIA, SelectorKind::Aria),
    ];
    for (prefix, kind) in prefixes {
        if let Some(found) = prefix.captures(trimmed) {
            return spec(kind, captured_value(&found));
        }
    }
    let Some(found) = HAS_TEXT.captures(trimmed) else {
        return spec(SelectorKind::Css, trimmed);
    };
    // One in the middle (`div:has-text("x") > button`) is read as if nothing stood before it.
    let scope = found
        .get(0)
        .filter(|whole| whole.end() == trimmed.len())
        .and_then(|whole| has_text_scope(&trimmed[..whole.start()]));
    SelectorSpec {
        scope,
        ..spec(SelectorKind::TextContains, captured_value(&found))
    }
}

/// The first group that took part.
fn captured_value<'text>(found: &regex::Captures<'text>) -> &'text str {
    found
        .iter()
        .skip(1)
        .flatten()
        .next()
        .map_or("", |value| value.as_str())
}

/// The scope for the CSS before a trailing `:has-text(...)`. After a space or a combinator the `:has-text`
/// stands alone, as `*` does, so it means what is inside the scope and never the scope itself.
fn has_text_scope(prefix: &str) -> Option<String> {
    let scope = js::trim(prefix);
    if scope.is_empty() {
        return None;
    }
    let stands_alone =
        prefix.ends_with(|last: char| js::is_whitespace(last) || matches!(last, '>' | '+' | '~'));
    Some(if stands_alone {
        format!("{scope} *")
    } else {
        scope.to_owned()
    })
}

/// Text as a JavaScript literal.
fn literal(text: &str) -> String {
    Value::from(text).to_string()
}

/// What a text match walks when the selector names no scope. It leaves out plain wrappers, so a parent is
/// not matched for its child's text. A miss tells the agent "not found", which beats the wrong element.
const CANDIDATE_POOL: &str = r#"button, a, input, textarea, select, label, summary, [role], [aria-label], [aria-labelledby], [contenteditable="true"]"#;

/// The elements whose name is their own text, by the WAI-ARIA rules.
const ARIA_NAMED_BY_TEXT: &str = r#"button, a, [role="button"], [role="link"], [role="menuitem"], [role="tab"], h1, h2, h3, h4, h5, h6"#;

/// The `document.querySelectorAll(...)` a text match walks.
fn text_candidates(spec: &SelectorSpec) -> String {
    let pool = spec.scope.as_deref().unwrap_or(CANDIDATE_POOL);
    format!("document.querySelectorAll({})", literal(pool))
}

/// The test of one candidate, or `None` when the kind is not matched by text.
fn text_comparison(kind: SelectorKind) -> Option<&'static str> {
    match kind {
        SelectorKind::Text => Some("visibleText === target"),
        SelectorKind::TextContains => Some("visibleText.includes(target)"),
        SelectorKind::Css | SelectorKind::Aria => None,
    }
}

/// Answers with the first match, or `null`. For every kind but CSS, which the protocol looks up itself.
#[must_use]
pub fn selector_expression(spec: &SelectorSpec) -> String {
    let target = literal(&spec.value);
    if let Some(comparison) = text_comparison(spec.kind) {
        let candidates = text_candidates(spec);
        return format!(
            r"(() => {{
      const target = {target};
      for (const element of {candidates}) {{
        const ariaLabel = element.getAttribute('aria-label');
        const visibleText = (ariaLabel ?? element.innerText ?? element.textContent ?? '').trim();
        if ({comparison}) return element;
      }}
      return null;
    }})()"
        );
    }
    let named_by_text = literal(ARIA_NAMED_BY_TEXT);
    format!(
        r"(() => {{
    const target = {target};
    for (const element of document.querySelectorAll('[aria-label]')) {{
      if ((element.getAttribute('aria-label') ?? '').trim() === target) return element;
    }}
    for (const element of document.querySelectorAll({named_by_text})) {{
      const visibleText = (element.innerText ?? element.textContent ?? '').trim();
      if (visibleText === target) return element;
    }}
    return null;
  }})()"
    )
}

/// Collects every match as an array, in document order. The expression around it declares `target`.
fn collect_expression(spec: &SelectorSpec) -> String {
    if spec.kind == SelectorKind::Css {
        return "Array.from(document.querySelectorAll(target))".to_owned();
    }
    if let Some(comparison) = text_comparison(spec.kind) {
        let candidates = text_candidates(spec);
        return format!(
            r"Array.from({candidates}).filter((element) => {{
        const ariaLabel = element.getAttribute('aria-label');
        const visibleText = (ariaLabel ?? element.innerText ?? element.textContent ?? '').trim();
        return {comparison};
      }})"
        );
    }
    let named_by_text = literal(ARIA_NAMED_BY_TEXT);
    format!(
        r"(() => {{
        const matched = new Set();
        for (const element of document.querySelectorAll('[aria-label]')) {{
          if ((element.getAttribute('aria-label') ?? '').trim() === target) matched.add(element);
        }}
        for (const element of document.querySelectorAll({named_by_text})) {{
          const visibleText = (element.innerText ?? element.textContent ?? '').trim();
          if (visibleText === target) matched.add(element);
        }}
        return Array.from(matched);
      }})()"
    )
}

/// Drops a match that contains another match, in one walk up from each. A dialog whose text includes "Save"
/// would otherwise match beside its own Save button.
const INNERMOST_ONLY: &str = r"(() => {
      const ancestorsOfMatches = new Set();
      for (const element of actionable) {
        let ancestor = element.parentElement;
        while (ancestor && !ancestorsOfMatches.has(ancestor)) {
          ancestorsOfMatches.add(ancestor);
          ancestor = ancestor.parentElement;
        }
      }
      return actionable.filter((element) => !ancestorsOfMatches.has(element));
    })()";

const ACTIONABLE_FILTER: &str = r";
    const actionable = all.filter((element) => {
      if (!element.isConnected) return false;
      if (element.getClientRects().length === 0) return false;
      const rect = element.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return false;
      const style = window.getComputedStyle(element);
      if (style.visibility === 'hidden' || style.visibility === 'collapse') return false;
      if (element.closest('[inert]')) return false;
      return true;
    });
    const kept = ";

const ACTIONABLE_ANSWER: &str = r#";
    if (kept.length === 0) return all.length > 0 ? all[0] : null;
    if (kept.length === 1) return kept[0];
    const cssPath = (element) => {
      const segments = [];
      let node = element;
      while (node && node.nodeType === 1 && node !== document.documentElement) {
        if (node.id && document.querySelectorAll('#' + CSS.escape(node.id)).length === 1) {
          segments.unshift('#' + CSS.escape(node.id));
          return segments.join(' > ');
        }
        const parent = node.parentElement;
        const tag = node.tagName.toLowerCase();
        if (!parent) {
          segments.unshift(tag);
          return segments.join(' > ');
        }
        const sameTag = Array.from(parent.children).filter((child) => child.tagName === node.tagName);
        segments.unshift(sameTag.length > 1 ? tag + ':nth-of-type(' + (sameTag.indexOf(node) + 1) + ')' : tag);
        node = parent;
      }
      segments.unshift('html');
      return segments.join(' > ');
    };
    // A candidate the page cannot describe is null, never a throw: a form's
    // named controls shadow its own properties (<input name="tagName"> makes
    // form.tagName that input), and a throw here would read as an
    // unevaluable selector and fall back to the first match. The parser drops
    // a null entry, and a total of two or more still refuses.
    const candidates = kept.slice(0, "#;

const ACTIONABLE_DESCRIBE: &str = r##").map((element, index) => {
      try {
        return describeCandidate(element, index);
      } catch (error) {
        return null;
      }
    });
    return { total: kept.length, candidates };
    function describeCandidate(element, index) {
      const rect = element.getBoundingClientRect();
      const centerX = rect.left + rect.width / 2;
      const centerY = rect.top + rect.height / 2;
      let topmost = null;
      if (centerX >= 0 && centerY >= 0 && centerX < window.innerWidth && centerY < window.innerHeight) {
        const hit = document.elementFromPoint(centerX, centerY);
        topmost = !!hit && (hit === element || element.contains(hit));
      }
      const label = element.getAttribute('aria-label');
      const text = (label ?? element.innerText ?? element.textContent ?? '').replace(/\s+/g, ' ').trim();
      return {
        index,
        tag: element.tagName.toLowerCase(),
        text: text.length > 80 ? text.slice(0, 80) : text,
        id: element.id || null,
        role: element.getAttribute('role'),
        ariaLabel: label,
        name: element.getAttribute('name'),
        inDialog: !!element.closest('dialog[open], [role="dialog"], [role="alertdialog"], [aria-modal="true"]'),
        topmost,
        box: {
          x: Math.round(rect.x),
          y: Math.round(rect.y),
          width: Math.round(rect.width),
          height: Math.round(rect.height),
        },
        selector: cssPath(element),
      };
    }
  })()"##;

/// Keeps the matches a user could act on: laid out with a size, not hidden, and not `inert`. It answers with
///
/// - the one element, when one is left, so the action lands on the element that was counted,
/// - the first match of all, when none is left, or `null` when nothing matches,
/// - `{ total, candidates }` when several are left.
///
/// Two CSS matches inside each other both count, because the selector named both.
#[must_use]
pub fn actionable_matches_expression(spec: &SelectorSpec, candidate_limit: usize) -> String {
    let kept = match spec.kind {
        SelectorKind::Css => "actionable",
        _ => INNERMOST_ONLY,
    };
    [
        "(() => {\n    const target = ",
        &literal(&spec.value),
        ";\n    const all = ",
        &collect_expression(spec),
        ACTIONABLE_FILTER,
        kept,
        ACTIONABLE_ANSWER,
        &candidate_limit.to_string(),
        ACTIONABLE_DESCRIBE,
    ]
    .concat()
}

/// What [`PageDriver::query_all`](crate::PageDriver::query_all) reads of each match.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryAllFields {
    pub include_html: bool,
    pub include_attributes: bool,
    /// How many elements to measure. The total still counts them all.
    pub limit: u32,
    pub html_max_chars: u32,
}

/// Measures every match in one evaluate, so a hundred elements cost one trip to the page.
#[must_use]
pub fn selector_all_expression(spec: &SelectorSpec, fields: &QueryAllFields) -> String {
    let QueryAllFields {
        include_html,
        include_attributes,
        limit,
        html_max_chars,
    } = fields;
    let target = literal(&spec.value);
    let collect = collect_expression(spec);
    let kind = match spec.kind {
        SelectorKind::Css => "css",
        SelectorKind::Text => "text",
        SelectorKind::TextContains => "text-contains",
        SelectorKind::Aria => "aria",
    };
    format!(
        r#"(() => {{
    const target = {target};
    const LIMIT = {limit};
    const HTML_MAX = {html_max_chars};
    const INCLUDE_HTML = {include_html};
    const INCLUDE_ATTRS = {include_attributes};
    const all = {collect};
    const total = all.length;
    const elements = all.slice(0, LIMIT).map((element, index) => {{
      const rect = element.getBoundingClientRect();
      const entry = {{
        index,
        tag: element.tagName.toLowerCase(),
        box: {{
          x: rect.x, y: rect.y, width: rect.width, height: rect.height,
          top: rect.top, right: rect.right, bottom: rect.bottom, left: rect.left,
        }},
      }};
      if (INCLUDE_ATTRS) {{
        const attributes = {{}};
        for (const attribute of element.attributes) attributes[attribute.name] = attribute.value;
        entry.attributes = attributes;
      }}
      if (INCLUDE_HTML) {{
        const html = element.outerHTML ?? '';
        entry.outerHTML = html.length > HTML_MAX ? html.slice(0, HTML_MAX) : html;
        if (html.length > HTML_MAX) entry.outerHTMLTruncated = true;
      }}
      return entry;
    }});
    return {{
      selector: target,
      kind: "{kind}",
      total,
      returned: elements.length,
      truncated: total > elements.length,
      elements,
    }};
  }})()"#
    )
}
