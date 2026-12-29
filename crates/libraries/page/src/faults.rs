//! How a part we wrote ourselves says that something in it went wrong which should never happen.
//!
//! A part of `crates/libraries` knows nothing of the app. The app hands in what a fault does, once, above all
//! screens. Without that, as in a test or an example page, a fault goes nowhere.

use std::fmt;
use std::rc::Rc;

use dioxus::prelude::*;

type Tell = Rc<dyn Fn(&'static str, &'static str)>;

/// Where the parts tell their faults.
#[derive(Clone, Default)]
pub struct Faults(Option<Tell>);

impl fmt::Debug for Faults {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let is_heard = self.0.is_some();
        formatter.debug_tuple("Faults").field(&is_heard).finish()
    }
}

impl Faults {
    /// `tell` gets the name of the part and the word of the fault.
    #[must_use]
    pub fn new(tell: impl Fn(&'static str, &'static str) + 'static) -> Self {
        Self(Some(Rc::new(tell)))
    }

    /// The ones the app gave the screens. It is called in a component, or in a hook or an effect of one. Elsewhere it
    /// panics, so what starts from a timer or a queue is handed the faults.
    #[must_use]
    pub fn here() -> Self {
        try_consume_context().unwrap_or_default()
    }

    /// Both are fixed words, such as `drag` and `transform_unreadable`. They never hold what a user wrote. The
    /// same fault may be told at every frame: whoever hears it reports it once.
    pub fn tell(&self, part: &'static str, fault: &'static str) {
        if let Some(tell) = &self.0 {
            tell(part, fault);
        }
    }
}

/// Gives the parts in all components below this one a place to tell their faults.
pub fn provide_faults(faults: Faults) {
    use_context_provider(|| faults);
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn a_part_tells_what_the_app_handed_in_and_says_nothing_without_it() {
        #[component]
        fn Part() -> Element {
            Faults::here().tell("drag", "transform_unreadable");
            rsx! {}
        }

        #[component]
        fn App(told: Told) -> Element {
            provide_faults(Faults::new(move |part, fault| {
                told.0.borrow_mut().push((part, fault));
            }));
            rsx! {
                Part {}
            }
        }

        #[derive(Clone, Default)]
        struct Told(Rc<RefCell<Vec<(&'static str, &'static str)>>>);

        impl PartialEq for Told {
            fn eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }

        let told = Told::default();
        let props = AppProps { told: told.clone() };
        VirtualDom::new_with_props(App, props).rebuild_in_place();
        assert_eq!(*told.0.borrow(), [("drag", "transform_unreadable")]);

        VirtualDom::new(Part).rebuild_in_place();
        assert_eq!(told.0.borrow().len(), 1);
    }
}
