//! The rows of a layer. One that is still in view keeps its element. A port of `viewLayer.js`.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::node::Node;
use crate::page::Error;
use crate::view::pane::ROW_HEIGHT;

/// What a row shows, and how far down.
#[derive(Clone)]
pub(in crate::page) struct RowContent {
    pub top: usize,
    pub html: Rc<str>,
    pub is_right_to_left: bool,
}

struct Shown {
    element: HtmlElement,
    content: RowContent,
}

pub(in crate::page) struct RowLayer {
    pub node: Node,
    /// The class of each row.
    class: &'static str,
    first: usize,
    rows: VecDeque<Shown>,
}

impl RowLayer {
    pub(in crate::page) fn new(node: Node, class: &'static str) -> Self {
        Self {
            node,
            class,
            first: 1,
            rows: VecDeque::new(),
        }
    }

    /// The element of a row in view.
    pub(in crate::page) fn element(&self, row: usize) -> Option<&HtmlElement> {
        let shown = self.rows.get(row.checked_sub(self.first)?)?;
        Some(&shown.element)
    }

    /// Which row an element is.
    pub(in crate::page) fn row_of(&self, element: &web_sys::Element) -> Option<usize> {
        let index = self
            .rows
            .iter()
            .position(|shown| *shown.element == *element)?;
        Some(self.first + index)
    }

    pub(in crate::page) fn show(
        &mut self,
        first: usize,
        contents: Vec<RowContent>,
    ) -> Result<(), Error> {
        let end = first + contents.len();
        if first >= self.first + self.rows.len() || end <= self.first || self.rows.is_empty() {
            self.first = first;
            self.node.element.set_inner_html(&self.html(&contents));
            self.rows = with_elements(self.node.element.first_element_child(), contents)?;
            return Ok(());
        }
        while self.first < first {
            if let Some(shown) = self.rows.pop_front() {
                shown.element.remove();
            }
            self.first += 1;
        }
        while self.first + self.rows.len() > end {
            if let Some(shown) = self.rows.pop_back() {
                shown.element.remove();
            }
        }
        let mut contents = VecDeque::from(contents);
        let before: Vec<RowContent> = contents.drain(..self.first - first).collect();
        let after: Vec<RowContent> = contents.drain(self.rows.len()..).collect();
        for (shown, content) in self.rows.iter_mut().zip(contents) {
            shown.change(content)?;
        }
        if !before.is_empty() {
            let html = self.html(&before);
            self.node
                .element
                .insert_adjacent_html("afterbegin", &html)?;
            let mut rows = with_elements(self.node.element.first_element_child(), before)?;
            rows.append(&mut self.rows);
            self.rows = rows;
            self.first = first;
        }
        if !after.is_empty() {
            let html = self.html(&after);
            let last = self.rows.back().map(|shown| shown.element.clone());
            self.node.element.insert_adjacent_html("beforeend", &html)?;
            let next = last.and_then(|last| last.next_element_sibling());
            self.rows.append(&mut with_elements(next, after)?);
        }
        Ok(())
    }

    fn html(&self, contents: &[RowContent]) -> String {
        let mut html = String::new();
        for RowContent {
            top,
            html: content,
            is_right_to_left,
        } in contents
        {
            let direction = if *is_right_to_left {
                "dir=\"ltr\" "
            } else {
                ""
            };
            // Writing to a text cannot fail.
            let _ = write!(
                html,
                "<div {direction}style=\"top:{top}px;height:{ROW_HEIGHT}px;line-height:{ROW_HEIGHT}px;\"{}>{content}</div>",
                self.class
            );
        }
        html
    }
}

impl Shown {
    fn change(&mut self, content: RowContent) -> Result<(), Error> {
        if self.content.html != content.html {
            self.element.set_inner_html(&content.html);
        }
        if self.content.is_right_to_left != content.is_right_to_left {
            if content.is_right_to_left {
                self.element.set_attribute("dir", "ltr")?;
            } else {
                self.element.remove_attribute("dir")?;
            }
        }
        if self.content.top != content.top {
            self.element
                .style()
                .set_property("top", &format!("{}px", content.top))?;
        }
        self.content = content;
        Ok(())
    }
}

/// Goes from one element to the next beside it.
fn with_elements(
    mut next: Option<web_sys::Element>,
    contents: Vec<RowContent>,
) -> Result<VecDeque<Shown>, Error> {
    let mut rows = VecDeque::with_capacity(contents.len());
    for content in contents {
        let element = next.ok_or(Error::Missing("row"))?;
        next = element.next_element_sibling();
        rows.push_back(Shown {
            element: element.unchecked_into(),
            content,
        });
    }
    Ok(rows)
}
