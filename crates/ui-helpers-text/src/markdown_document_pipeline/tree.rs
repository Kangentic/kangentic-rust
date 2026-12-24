//! The tree a markdown document becomes before it is drawn: hast, the shape remark and rehype use.

use indexmap::IndexMap;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

/// One node of a document.
///
/// Positions in the source and the root's `quirksMode` are left out. Nothing that draws a document
/// reads them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Node {
    Element(Element),
    Text {
        value: String,
    },
    Comment {
        value: String,
    },
    /// HTML as the document wrote it. The pipeline parses it, so none is left afterwards.
    Raw {
        value: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Element {
    pub tag_name: String,
    /// Keyed by property (`className`), not by attribute (`class`), in the order they were set.
    #[serde(default)]
    pub properties: Properties,
    #[serde(default)]
    pub children: Vec<Node>,
}

pub type Properties = IndexMap<String, PropertyValue>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PropertyValue {
    Flag(bool),
    Number(Number),
    Text(String),
    List(Vec<ListItem>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListItem {
    Number(Number),
    Text(String),
}

impl Node {
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text { value: value.into() }
    }

    #[must_use]
    pub const fn as_element(&self) -> Option<&Element> {
        match self {
            Self::Element(element) => Some(element),
            _ => None,
        }
    }

    /// Text that is only spaces.
    pub(super) fn is_blank_text(&self) -> bool {
        matches!(self, Self::Text { value } if crate::js::trim(value).is_empty())
    }
}

impl Element {
    /// The text of every descendant, in order: `hast-util-to-string`.
    #[must_use]
    pub fn text_content(&self) -> String {
        fn collect(children: &[Node], text: &mut String) {
            for child in children {
                match child {
                    Node::Text { value } => text.push_str(value),
                    Node::Element(element) => collect(&element.children, text),
                    Node::Comment { .. } | Node::Raw { .. } => {}
                }
            }
        }
        let mut text = String::new();
        collect(&self.children, &mut text);
        text
    }
}

impl From<&str> for PropertyValue {
    fn from(text: &str) -> Self {
        Self::Text(text.to_owned())
    }
}
