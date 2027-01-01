//! An element whose styles are only set when they change.

use std::fmt::Write as _;

use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::page::{Error, document};

pub(in crate::page) struct Node {
    pub element: HtmlElement,
    styles: Vec<(&'static str, String)>,
    class: String,
}

impl Node {
    pub(in crate::page) fn new(name: &str, class: &str) -> Result<Self, Error> {
        let element: HtmlElement = document()?
            .create_element(name)?
            .dyn_into()
            .map_err(|_| Error::Missing("element"))?;
        if !class.is_empty() {
            element.set_class_name(class);
        }
        Ok(Self {
            element,
            styles: Vec::new(),
            class: class.to_owned(),
        })
    }

    /// A `div` that only shows something and says nothing to a screen reader.
    pub(in crate::page) fn silent(class: &str) -> Result<Self, Error> {
        let node = Self::new("div", class)?;
        node.attribute("role", "presentation")?;
        node.attribute("aria-hidden", "true")?;
        Ok(node)
    }

    pub(in crate::page) fn attribute(&self, name: &str, value: &str) -> Result<(), Error> {
        Ok(self.element.set_attribute(name, value)?)
    }

    pub(in crate::page) fn add(&self, child: &Self) -> Result<(), Error> {
        self.element.append_child(&child.element)?;
        Ok(())
    }

    /// Before another child, or last.
    pub(in crate::page) fn add_before(
        &self,
        child: &Self,
        next: Option<&Self>,
    ) -> Result<(), Error> {
        let next = next.map(|next| -> &web_sys::Node { &next.element });
        self.element.insert_before(&child.element, next)?;
        Ok(())
    }

    pub(in crate::page) fn style(&mut self, name: &'static str, value: &str) {
        match self.styles.iter_mut().find(|(known, _)| *known == name) {
            Some((_, old)) if old == value => return,
            Some((_, old)) => value.clone_into(old),
            None => self.styles.push((name, value.to_owned())),
        }
        // A value the browser cannot read leaves the old one.
        self.element.style().set_property(name, value).ok();
    }

    pub(in crate::page) fn styles(&mut self, values: &[(&'static str, &str)]) {
        for (name, value) in values {
            self.style(name, value);
        }
    }

    pub(in crate::page) fn pixels(&mut self, name: &'static str, value: impl std::fmt::Display) {
        let mut text = String::new();
        // Writing to a text cannot fail.
        let _ = write!(text, "{value}px");
        self.style(name, &text);
    }

    pub(in crate::page) fn class(&mut self, class: &str) {
        if self.class != class {
            class.clone_into(&mut self.class);
            self.element.set_class_name(class);
        }
    }

    pub(in crate::page) fn show(&mut self, is_shown: bool) {
        self.style("display", if is_shown { "block" } else { "none" });
    }
}
