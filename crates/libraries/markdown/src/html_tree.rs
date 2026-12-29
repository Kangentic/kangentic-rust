//! The tree html5ever builds while it parses, for the markdown document and for pasted HTML.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use html5ever::interface::tree_builder::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, QualName, local_name, ns};

/// A node by its place in [`Sink::nodes`].
#[derive(Clone)]
pub(crate) struct Handle {
    pub(crate) id: usize,
    pub(crate) name: Rc<QualName>,
}

pub(crate) const DOCUMENT: usize = 0;

pub(crate) struct Slot {
    pub(crate) parent: Option<usize>,
    pub(crate) children: Vec<usize>,
    pub(crate) kind: Kind,
}

pub(crate) enum Kind {
    Document,
    Element {
        name: Rc<QualName>,
        attributes: Vec<Attribute>,
        /// Where a `template` keeps what is inside it.
        contents: Option<Handle>,
    },
    Text(String),
    Comment(String),
}

/// The tree while it is built. The nodes sit in one list, so a deep document is not freed by recursion.
#[derive(Default)]
pub(crate) struct Sink {
    pub(crate) nodes: RefCell<Vec<Slot>>,
    pub(crate) last_created: RefCell<Option<Handle>>,
    pub(crate) last_named: RefCell<Option<Handle>>,
    pub(crate) has_select: Cell<bool>,
}

impl Sink {
    /// With the document as its first node.
    pub(crate) fn new() -> Self {
        let sink = Self::default();
        sink.add(None, Kind::Document);
        sink
    }

    fn add(&self, name: Option<Rc<QualName>>, kind: Kind) -> Handle {
        let mut nodes = self.nodes.borrow_mut();
        nodes.push(Slot {
            parent: None,
            children: Vec::new(),
            kind,
        });
        Handle {
            id: nodes.len() - 1,
            name: name.unwrap_or_else(|| Rc::new(QualName::new(None, ns!(), local_name!("")))),
        }
    }

    /// Puts `child` into `parent` at `index`, or adds its text to the text just before that place.
    fn insert(&self, parent: usize, index: usize, child: NodeOrText<Handle>) {
        let id = match child {
            NodeOrText::AppendNode(node) => node.id,
            NodeOrText::AppendText(text) => {
                let mut nodes = self.nodes.borrow_mut();
                let before = index
                    .checked_sub(1)
                    .and_then(|before| nodes.get(parent)?.children.get(before).copied());
                if let Some(Slot {
                    kind: Kind::Text(existing),
                    ..
                }) = before.and_then(|before| nodes.get_mut(before))
                {
                    existing.push_str(&text);
                    return;
                }
                drop(nodes);
                self.add(None, Kind::Text(text.to_string())).id
            }
        };
        let mut nodes = self.nodes.borrow_mut();
        if let Some(node) = nodes.get_mut(id) {
            node.parent = Some(parent);
        }
        if let Some(parent) = nodes.get_mut(parent) {
            parent.children.insert(index.min(parent.children.len()), id);
        }
    }

    /// Whether the newest element is newer than the first `nodes` nodes, and is HTML.
    pub(crate) fn has_opened_html(&self, nodes: usize) -> bool {
        self.last_created
            .borrow()
            .as_ref()
            .is_some_and(|created| created.id >= nodes && created.name.ns == ns!(html))
    }

    fn parent_of(&self, id: usize) -> Option<usize> {
        self.nodes.borrow().get(id)?.parent
    }

    fn detach(&self, id: usize) {
        let mut nodes = self.nodes.borrow_mut();
        let parent = nodes.get_mut(id).and_then(|node| node.parent.take());
        if let Some(parent) = parent.and_then(|parent| nodes.get_mut(parent)) {
            parent.children.retain(|&child| child != id);
        }
    }

    /// Whether an SVG or MathML element is one HTML may start again in.
    pub(crate) fn takes_html(&self, element: &Handle) -> bool {
        let QualName { ns, local, .. } = &*element.name;
        if *ns == ns!(svg) {
            return matches!(&**local, "foreignObject" | "desc" | "title");
        }
        matches!(&**local, "mi" | "mo" | "mn" | "ms" | "mtext")
            || self.is_mathml_annotation_xml_integration_point(element)
    }
}

impl TreeSink for Sink {
    type Handle = Handle;
    type Output = Self;
    type ElemName<'a> = &'a QualName;

    fn finish(self) -> Self {
        self
    }

    fn parse_error(&self, _message: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        Handle {
            id: DOCUMENT,
            name: Rc::new(QualName::new(None, ns!(), local_name!(""))),
        }
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> &'a QualName {
        *self.last_named.borrow_mut() = Some(target.clone());
        &target.name
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        flags: ElementFlags,
    ) -> Handle {
        if name.ns == ns!(html) && name.local == local_name!("select") {
            self.has_select.set(true);
        }
        let name = Rc::new(name);
        let contents = flags.template.then(|| self.add(None, Kind::Document));
        let element = self.add(
            Some(Rc::clone(&name)),
            Kind::Element {
                name,
                attributes,
                contents,
            },
        );
        *self.last_created.borrow_mut() = Some(element.clone());
        element
    }

    fn create_comment(&self, text: StrTendril) -> Handle {
        self.add(None, Kind::Comment(text.to_string()))
    }

    /// Only XML has these.
    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> Handle {
        self.create_comment(data)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        let end = self
            .nodes
            .borrow()
            .get(parent.id)
            .map_or(0, |node| node.children.len());
        self.insert(parent.id, end, child);
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        previous: &Handle,
        child: NodeOrText<Handle>,
    ) {
        if self.parent_of(element.id).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(previous, child);
        }
    }

    fn append_doctype_to_document(
        &self,
        _name: StrTendril,
        _public_id: StrTendril,
        _system_id: StrTendril,
    ) {
    }

    fn get_template_contents(&self, target: &Handle) -> Handle {
        match self.nodes.borrow().get(target.id) {
            Some(Slot {
                kind:
                    Kind::Element {
                        contents: Some(contents),
                        ..
                    },
                ..
            }) => contents.clone(),
            _ => target.clone(),
        }
    }

    fn same_node(&self, first: &Handle, second: &Handle) -> bool {
        first.id == second.id
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, child: NodeOrText<Handle>) {
        if let NodeOrText::AppendNode(node) = &child {
            self.detach(node.id);
        }
        let Some(parent) = self.parent_of(sibling.id) else {
            return;
        };
        // `insert` puts it last when the place is past the end.
        let index = self
            .nodes
            .borrow()
            .get(parent)
            .and_then(|node| node.children.iter().position(|&child| child == sibling.id));
        self.insert(parent, index.unwrap_or(usize::MAX), child);
    }

    fn add_attrs_if_missing(&self, target: &Handle, added: Vec<Attribute>) {
        if let Some(Slot {
            kind: Kind::Element { attributes, .. },
            ..
        }) = self.nodes.borrow_mut().get_mut(target.id)
        {
            for attribute in added {
                if !attributes
                    .iter()
                    .any(|existing| existing.name == attribute.name)
                {
                    attributes.push(attribute);
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &Handle) {
        self.detach(target.id);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let mut nodes = self.nodes.borrow_mut();
        let moved = nodes
            .get_mut(node.id)
            .map(|node| std::mem::take(&mut node.children))
            .unwrap_or_default();
        for &child in &moved {
            if let Some(child) = nodes.get_mut(child) {
                child.parent = Some(new_parent.id);
            }
        }
        if let Some(parent) = nodes.get_mut(new_parent.id) {
            parent.children.extend(moved);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        let nodes = self.nodes.borrow();
        let Some(Slot {
            kind: Kind::Element {
                name, attributes, ..
            },
            ..
        }) = nodes.get(handle.id)
        else {
            return false;
        };
        name.ns == ns!(mathml)
            && name.local == local_name!("annotation-xml")
            && attributes.iter().any(|attribute| {
                attribute.name.local == local_name!("encoding")
                    && ["text/html", "application/xhtml+xml"]
                        .iter()
                        .any(|kind| attribute.value.eq_ignore_ascii_case(kind))
            })
    }

    fn allow_declarative_shadow_roots(&self, _intended_parent: &Handle) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "html_tree_tests.rs"]
mod tests;
