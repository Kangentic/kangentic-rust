//! Draws an element inside another one of the page: React's `createPortal(element, host)`.
//!
//! `Portal` of `ui-common` is this for the end of the page.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_common::overlays::portal::{Draw, Moved};
use kangentic_ui_common::page::{self, ElementRef};

/// Draws one element at the end of `host`, which has to be on the page already. The caller puts the attributes it
/// is given on the element, last.
#[component]
pub(crate) fn PlacedIn(host: ElementRef, #[props(into)] draw: Draw) -> Element {
    let placed = use_hook(|| Rc::new(RefCell::new(None::<Moved>)));
    use_drop({
        let placed = Rc::clone(&placed);
        move || drop(placed.take())
    });
    let place = move |event: MountedEvent| {
        if placed.borrow().is_none()
            && let (Some(element), Some(host)) = (page::mounted(&event), host.get())
        {
            placed.replace(Moved::into_end_of(&host, &element));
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
