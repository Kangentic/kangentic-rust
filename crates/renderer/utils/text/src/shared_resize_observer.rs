//! One resize observer for the whole page, since each one costs the page a pass of its own.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::Hash;
use std::rc::Rc;

use crate::registration::{Listeners, Registration};

/// The page's observer. It hands every change to [`SharedResizeObserver::resized`].
pub trait ResizeObserver<Element> {
    fn observe(&self, element: &Element);
    fn unobserve(&self, element: &Element);
}

type ByElement<Element, Entry> = RefCell<HashMap<Element, Listeners<Entry>>>;

/// Who wants to know of which element. `Entry` is what the page says of a change.
pub struct SharedResizeObserver<Element, Entry: 'static> {
    observer: Rc<dyn ResizeObserver<Element>>,
    by_element: Rc<ByElement<Element, Entry>>,
}

impl<Element: Clone + Eq + Hash + 'static, Entry> SharedResizeObserver<Element, Entry> {
    /// The page has one of these.
    #[must_use]
    pub fn new(observer: Rc<dyn ResizeObserver<Element>>) -> Self {
        Self {
            observer,
            by_element: Rc::default(),
        }
    }

    /// Calls `listener` when the element's size changes, and once soon after this.
    pub fn observe_resize(
        &self,
        element: &Element,
        listener: impl Fn(&Entry) + 'static,
    ) -> Registration {
        let known = self.by_element.borrow().get(element).cloned();
        let listeners = known.unwrap_or_else(|| {
            let listeners = Listeners::default();
            self.by_element
                .borrow_mut()
                .insert(element.clone(), listeners.clone());
            self.observer.observe(element);
            listeners
        });
        let place = listeners.add_with(listener);
        let (by_element, observer, element) = (
            Rc::clone(&self.by_element),
            Rc::clone(&self.observer),
            element.clone(),
        );
        Registration::new(move || {
            drop(place);
            if listeners.is_empty() {
                by_element.borrow_mut().remove(&element);
                observer.unobserve(&element);
            }
        })
    }

    /// Hands on what the page's observer saw, in its order.
    pub fn resized<'entries>(
        &self,
        entries: impl IntoIterator<Item = (&'entries Element, &'entries Entry)>,
    ) where
        Element: 'entries,
    {
        for (element, entry) in entries {
            let listeners = self.by_element.borrow().get(element).cloned();
            if let Some(listeners) = listeners {
                listeners.call_live_with(entry);
            }
        }
    }
}
