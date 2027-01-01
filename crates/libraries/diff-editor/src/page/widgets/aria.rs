//! What is told to a screen reader without being shown. A port of `aria.js`.

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::page::dom::node::Node;
use crate::page::{Error, document};

const LONGEST: usize = 20_000;

/// How soon it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::page) enum Urgency {
    /// At once, whatever is being read.
    Alert,
    /// After that.
    Status,
}

/// The page has one place for all viewers, and it stays when they go, as the original's does.
pub(in crate::page) fn install() -> Result<Element, Error> {
    let page = document()?;
    if let Some(known) = page
        .get_elements_by_class_name("monaco-aria-container")
        .item(0)
    {
        return Ok(known);
    }
    let container = Node::new("div", "monaco-aria-container")?;
    for (class, name, value) in [
        ("monaco-alert", "role", "alert"),
        ("monaco-alert", "role", "alert"),
        ("monaco-status", "aria-live", "polite"),
        ("monaco-status", "aria-live", "polite"),
    ] {
        let part = Node::new("div", class)?;
        part.attribute(name, value)?;
        part.attribute("aria-atomic", "true")?;
        container.add(&part)?;
    }
    let body = page.body().ok_or(Error::Missing("body"))?;
    body.append_child(&container.element)?;
    Ok(container.element.into())
}

/// Tells something. The same text twice goes to the other of two places, or the second would not be read.
pub(in crate::page) fn tell(urgency: Urgency, text: &str) -> Result<(), Error> {
    let parts = install()?.children();
    let first = if urgency == Urgency::Alert { 0 } else { 2 };
    let part = |index: u32| {
        let part = parts
            .item(index)
            .and_then(|part| part.dyn_into::<HtmlElement>().ok());
        part.ok_or(Error::Missing("place for a screen reader"))
    };
    let (mut told, mut empty) = (part(first)?, part(first + 1)?);
    if told.text_content().as_deref() == Some(text) {
        std::mem::swap(&mut told, &mut empty);
    }
    empty.set_text_content(None);
    told.set_text_content(None);
    let shown: String = text.chars().take(LONGEST).collect();
    told.set_text_content(Some(&shown));
    told.style().set_property("visibility", "hidden")?;
    told.style().set_property("visibility", "visible")?;
    Ok(())
}
