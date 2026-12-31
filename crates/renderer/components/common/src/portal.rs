//! Drawing an element at the end of the page, outside everything that would clip it: React's
//! `createPortal(element, document.body)`.
//!
//! The element is moved there after it was drawn in its place. In Dioxus it stays where it was written, so
//! it is taken away with its component, its events bubble to the elements it was written in, and it sees
//! their context. All of that is as in React.
//!
//! It goes to the end of Dioxus' own root, because Dioxus listens there. The app draws in `body` itself (`launch` in
//! `crates/app/src/page/root.rs`), so there that is the end of `body`, as in the original.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use web_sys::{Comment, Element as WebElement};

use crate::page;

/// What the caller draws, given the attributes a component has for its outer element.
///
/// React hands a component its child, and the component adds to the child's props. Dioxus cannot, so the
/// caller takes the attributes and puts them on the element, last: `..tip`.
///
/// It is also a function the caller hands over that has to be asked again whenever the caller is drawn.
/// Then `Given` and `Shown` are what it takes and gives.
pub struct Draw<Given = Vec<Attribute>, Shown = Element>(Rc<dyn Fn(Given) -> Shown>);

impl<Given, Shown> Clone for Draw<Given, Shown> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Given, Shown> PartialEq for Draw<Given, Shown> {
    /// It holds what the caller knew when it was drawn, so a new one always counts as different.
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

impl<Given, Shown, Function: Fn(Given) -> Shown + 'static> From<Function> for Draw<Given, Shown> {
    fn from(draw: Function) -> Self {
        Self(Rc::new(draw))
    }
}

impl<Given, Shown> Draw<Given, Shown> {
    pub fn with(&self, given: Given) -> Shown {
        (self.0)(given)
    }
}

/// An element that was moved to the end of another one, and the mark in the place it came from. Both leave the page
/// with this.
///
/// It takes them away itself, because Dioxus only takes away the outermost element of what goes. Never put the element
/// back at its mark for that: WebKit's page crashes when a menu with buttons comes back into a form that closes.
pub struct Moved {
    element: WebElement,
    mark: Comment,
}

impl Moved {
    pub fn into_end_of(host: &WebElement, element: &WebElement) -> Option<Self> {
        let mark = page::document()?.create_comment("portal");
        element.replace_with_with_node_1(&mark).ok()?;
        host.append_child(element).ok()?;
        Some(Self {
            element: element.clone(),
            mark,
        })
    }
}

impl Drop for Moved {
    fn drop(&mut self) {
        self.element.remove();
        self.mark.remove();
    }
}

/// Draws one element at the end of the page.
///
/// ```ignore
/// Portal { draw: move |portal: Vec<Attribute>| rsx! { div { class: "fixed", ..portal } } }
/// ```
#[component]
pub fn Portal(
    #[props(into)] draw: Draw,
    /// Hears of the element once it is in its new place, before the browser paints. Measure it here.
    onplaced: Option<EventHandler<WebElement>>,
) -> Element {
    let moved = use_hook(|| Rc::new(RefCell::new(None::<Moved>)));
    use_drop({
        let moved = Rc::clone(&moved);
        move || drop(moved.take())
    });
    let place = move |event: MountedEvent| {
        let Some(element) = page::mounted(&event) else {
            return;
        };
        if moved.borrow().is_none() {
            *moved.borrow_mut() = move_to_end(&element);
        }
        if let Some(onplaced) = onplaced {
            onplaced.call(element);
        }
    };
    let element = draw.with(vec![
        // An element with a listener has Dioxus' id. Without one, an event in here would seem to come
        // from the page's root.
        dioxus_elements::events::onclick(|_: MouseEvent| {}),
        dioxus_elements::events::onmounted(place),
    ]);
    // Dioxus puts what comes before or after a component beside its first and its last node. Those have to
    // be nodes that stay in their place.
    rsx! {
        {VNode::empty()}
        {element}
        {VNode::empty()}
    }
}

fn move_to_end(element: &WebElement) -> Option<Moved> {
    let root = page::document()?
        .query_selector("[data-dioxus-id='0']")
        .ok()??;
    Moved::into_end_of(&root, element)
}
