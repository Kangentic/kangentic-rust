//! Draws an element inside another one of the page: React's `createPortal(element, host)`.
//!
//! `Portal` of `ui-common` is this for the end of the page.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::page::{self, ElementRef};
use kangentic_ui_common::portal::Draw;
use web_sys::{Comment, Element as WebElement};

/// An element that was moved, and the mark in the place it came from.
struct Placed {
    element: WebElement,
    mark: Comment,
}

impl Placed {
    fn new(element: WebElement, host: &WebElement) -> Option<Self> {
        let mark = page::document()?.create_comment("placed");
        element.replace_with_with_node_1(&mark).ok()?;
        host.append_child(&element).ok()?;
        Some(Self { element, mark })
    }
}

impl Drop for Placed {
    /// Back to its place, so that it goes with the elements around it.
    fn drop(&mut self) {
        // Fails only for a place that is gone, and then the element went with it.
        let _ = self.mark.replace_with_with_node_1(&self.element);
    }
}

/// Draws one element at the end of `host`, which has to be on the page already. The caller puts the attributes it
/// is given on the element, last.
#[component]
pub(crate) fn PlacedIn(host: ElementRef, #[props(into)] draw: Draw) -> Element {
    let placed = use_hook(|| Rc::new(RefCell::new(None::<Placed>)));
    use_drop({
        let placed = Rc::clone(&placed);
        move || drop(placed.take())
    });
    let place = move |event: MountedEvent| {
        if placed.borrow().is_none()
            && let (Some(element), Some(host)) = (page::mounted(&event), host.get())
        {
            placed.replace(Placed::new(element, &host));
        }
    };
    let element = draw.with(vec![
        // An element with a listener has Dioxus' id. Without one, an event in here would seem to come from the
        // page's root.
        dioxus_elements::events::onclick(|_: MouseEvent| {}),
        dioxus_elements::events::onmounted(place),
    ]);
    // Dioxus puts what comes before or after a component beside its first and its last node. Those have to be nodes
    // that stay in their place.
    rsx! {
        {VNode::empty()}
        {element}
        {VNode::empty()}
    }
}
