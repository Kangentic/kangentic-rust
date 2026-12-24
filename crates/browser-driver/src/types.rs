//! What a query for every element of a selector answers with, shared by the browser tools and the
//! inspection bridge.
//!
//! The page builds these values, and [`crate::PageDriver::query_all_elements`] hands them on as the
//! page wrote them. The types are for a caller that wants to read one.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::js;

/// An element's layout box from `getBoundingClientRect()`: CSS pixels, relative to the viewport. The
/// single bounding box differs, and holds the quads of the CSS box model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct QueryAllElementBox {
    #[serde(serialize_with = "js::serialize")]
    pub x: f64,
    #[serde(serialize_with = "js::serialize")]
    pub y: f64,
    #[serde(serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub height: f64,
    #[serde(serialize_with = "js::serialize")]
    pub top: f64,
    #[serde(serialize_with = "js::serialize")]
    pub right: f64,
    #[serde(serialize_with = "js::serialize")]
    pub bottom: f64,
    #[serde(serialize_with = "js::serialize")]
    pub left: f64,
}

/// One matched element. Attributes and HTML are there only when the caller asked for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryAllElement {
    pub index: u64,
    pub tag: String,
    #[serde(rename = "box")]
    pub bounds: QueryAllElementBox,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attributes: Option<IndexMap<String, String>>,
    #[serde(rename = "outerHTML", default, skip_serializing_if = "Option::is_none")]
    pub outer_html: Option<String>,
    /// Set when the HTML was clipped to the caller's limit.
    #[serde(
        rename = "outerHTMLTruncated",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub outer_html_truncated: Option<bool>,
}

/// Every matching element, measured in one evaluate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryAllResult {
    pub selector: String,
    /// How the selector was read: `css`, `text`, `text-contains` or `aria`.
    pub kind: String,
    /// Every match, past the limit too.
    pub total: u64,
    pub returned: u64,
    /// The limit left some out.
    pub truncated: bool,
    pub elements: Vec<QueryAllElement>,
}
