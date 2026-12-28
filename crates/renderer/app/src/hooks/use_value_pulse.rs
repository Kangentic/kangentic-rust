//! Lights a value up for a moment when it changes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::core::use_hook;
use dioxus::prelude::{MountedEvent, use_drop};
use kangentic_ui_common::page::mounted;
use kangentic_ui_hooks::reactive::use_effect_with;
use kangentic_ui_stores_board::Subscription;

use crate::frame::{Frame, use_frame};

/// The element that shows the value.
pub trait PulsedElement: Clone + 'static {
    fn add_class(&self, name: &str);
    fn remove_class(&self, name: &str);
}

impl PulsedElement for web_sys::Element {
    fn add_class(&self, name: &str) {
        // It fails only for a name with a space or no name.
        let _ = self.class_list().add_1(name);
    }

    fn remove_class(&self, name: &str) {
        let _ = self.class_list().remove_1(name);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PulseLook {
    pub class_name: &'static str,
    pub duration_ms: u32,
}

impl Default for PulseLook {
    fn default() -> Self {
        Self {
            class_name: "animate-value-update",
            duration_ms: 350,
        }
    }
}

/// What a component keeps of its pulse.
pub struct ValuePulse<T, Key, Element> {
    element: RefCell<Option<Element>>,
    /// The last value and reset key. `None` before the first drawing.
    before: RefCell<Option<(T, Key)>>,
    frame: RefCell<Option<Subscription>>,
    timer: Rc<Cell<Option<Subscription>>>,
}

impl<T, Key, Element> Default for ValuePulse<T, Key, Element> {
    fn default() -> Self {
        Self {
            element: RefCell::default(),
            before: RefCell::default(),
            frame: RefCell::default(),
            timer: Rc::default(),
        }
    }
}

impl<T: PartialEq, Key: PartialEq, Element: PulsedElement> ValuePulse<T, Key, Element> {
    pub fn set_element(&self, element: Option<Element>) {
        self.element.replace(element);
    }

    /// Takes in what was drawn. The first value, and one that comes with another key, light nothing up.
    pub fn show(&self, frame: &Frame, value: T, reset_key: Key, look: PulseLook) {
        let before = self.before.take();
        let (is_reset, is_new) = match &before {
            Some((known, key)) => (*key != reset_key, *known != value),
            None => (false, false),
        };
        self.before.replace(Some((value, reset_key)));
        let Some(element) = self.element.borrow().clone() else {
            if is_reset {
                self.end();
            }
            return;
        };
        if is_reset {
            self.end();
            element.remove_class(look.class_name);
        } else if is_new {
            self.end();
            element.remove_class(look.class_name);
            let (timer, later) = (Rc::clone(&self.timer), frame.clone());
            // The class comes back on the next frame, so that the animation starts again.
            let next = frame.next_frame(move || {
                element.add_class(look.class_name);
                let ends = later.later(f64::from(look.duration_ms), move || {
                    element.remove_class(look.class_name);
                });
                timer.set(Some(ends));
            });
            self.frame.replace(Some(next));
        }
    }

    pub fn end(&self) {
        drop(self.frame.take());
        drop(self.timer.take());
    }
}

/// Gives what the element's `onmounted` calls. The element then lights up each time `value` is another one, and
/// does not when `reset_key` is another one too, as for the value of another task.
#[must_use = "the element has to be given to it"]
pub fn use_value_pulse<T, Key>(
    value: T,
    reset_key: Key,
    look: PulseLook,
) -> impl Fn(MountedEvent) + Clone + use<T, Key>
where
    T: Clone + PartialEq + 'static,
    Key: Clone + PartialEq + 'static,
{
    let frame = use_frame();
    let pulse = use_hook(|| Rc::new(ValuePulse::<T, Key, web_sys::Element>::default()));
    let shows = Rc::clone(&pulse);
    use_effect_with((value, reset_key, look), move |(value, reset_key, look)| {
        shows.show(&frame, value.clone(), reset_key.clone(), *look);
        None
    });
    let ends = Rc::clone(&pulse);
    use_drop(move || ends.end());
    move |event| pulse.set_element(mounted(&event))
}
