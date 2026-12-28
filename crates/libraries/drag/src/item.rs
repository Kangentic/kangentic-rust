//! A thing that can be dragged, dropped on, or both.

use std::rc::Rc;

use dioxus::prelude::*;
use wasm_bindgen::JsValue;
use web_sys::{
    Element as WebElement, KeyboardEvent as WebKeyboardEvent, PointerEvent as WebPointerEvent,
};

use super::DragHelp;
use super::area::{AreaContext, Drag, ListContext};
use super::collision::DragId;
use super::engine::Item;
use super::geometry::MoveStyle;

/// Set on a press that an inner item took, so the item around it leaves it alone.
const TAKEN: &str = "dragItemTook";

#[derive(Debug, Clone, PartialEq)]
pub struct DragItemOptions {
    pub id: DragId,
    /// Told to the caller with the id: what sort of thing the item is.
    pub kind: Option<&'static str>,
    pub can_drag: bool,
    pub can_drop: bool,
    /// One of the list around it. Such an item slides while something is held, and keeps no transition of its own then.
    pub is_sorted: bool,
    pub move_style: MoveStyle,
}

impl DragItemOptions {
    /// An item of the [`SortableList`](super::SortableList) around it.
    #[must_use]
    pub fn sortable(id: impl Into<DragId>) -> Self {
        Self {
            id: id.into(),
            kind: None,
            can_drag: true,
            can_drop: true,
            is_sorted: true,
            move_style: MoveStyle::default(),
        }
    }

    /// Something to drop on that is not dragged itself.
    #[must_use]
    pub fn target(id: impl Into<DragId>) -> Self {
        Self {
            can_drag: false,
            is_sorted: false,
            ..Self::sortable(id)
        }
    }
}

/// What [`use_drag_item`] gives a component to put on its elements.
#[derive(Clone)]
pub struct DragItem {
    drag: Option<Drag>,
    key: usize,
    options: DragItemOptions,
    /// What a screen reader calls it.
    role_description: Option<String>,
    is_dragging: bool,
    is_over: bool,
}

/// Makes the component an item of the drag area around it. In an overlay, or with no area, it is a
/// plain element.
pub fn use_drag_item(options: DragItemOptions) -> DragItem {
    let drag = use_hook(|| try_consume_context::<AreaContext>().and_then(|context| context.0));
    // Not the area's, which the copy in an overlay has none of.
    let help = use_hook(try_consume_context::<Rc<dyn DragHelp>>);
    let list = use_hook(|| try_consume_context::<ListContext>().and_then(|context| context.0));
    let key = use_hook(|| {
        drag.as_ref()
            .map_or(0, |drag| drag.engine.borrow_mut().next_key())
    });
    // The engine draws an item again when its own answer changes. A signal would ask every item.
    let redraw = use_hook(dioxus::core::schedule_update);
    let (mut is_dragging, mut is_over) = (false, false);
    if let Some(drag) = &drag {
        let mut engine = drag.engine.borrow_mut();
        let was_drawing = engine.is_drawing();
        let other_targets = engine.register(&options.id, Item::new(key, &options, list, redraw));
        is_dragging = engine.holds(&options.id);
        is_over = engine.is_over(&options.id);
        if engine.is_drawing() && !was_drawing {
            let engine = drag.engine.clone();
            dioxus::core::queue_effect(move || engine.borrow_mut().end_drawing());
        }
        if other_targets {
            drag.plan_refresh();
        }
    }
    use_drop({
        let drag = drag.clone();
        move || {
            if let Some(drag) = &drag {
                let was_target = drag.engine.borrow_mut().unregister(key);
                if was_target {
                    drag.plan_refresh();
                }
            }
        }
    });
    DragItem {
        drag,
        key,
        is_dragging,
        is_over,
        role_description: help.map(|help| help.role_description()),
        options,
    }
}

impl DragItem {
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.is_over
    }

    /// For the element that moves and is dropped on.
    #[must_use]
    pub fn node(&self) -> Vec<Attribute> {
        // Dioxus compares the attributes of two renders in the order of their names.
        self.mounted(true, false)
            .into_iter()
            .chain(self.resting_style())
            .collect()
    }

    /// For the element that is pressed to drag, inside the one with [`Self::node`].
    #[must_use]
    pub fn handle(&self) -> Vec<Attribute> {
        self.handle_attributes(self.mounted(false, true))
    }

    /// For an element that is both.
    #[must_use]
    pub fn whole(&self) -> Vec<Attribute> {
        let mut attributes = self.handle_attributes(self.mounted(true, true));
        attributes.extend(self.resting_style());
        attributes
    }

    /// Written once. While something is held, the drag writes these styles.
    fn resting_style(&self) -> impl Iterator<Item = Attribute> {
        let style = self.options.move_style;
        let transform = style.at_rest().map(|text| ("transform", text));
        let transition = style
            .transition_at_rest()
            .map(|text| ("transition", text.to_owned()));
        let styles = transform.into_iter().chain(transition);
        styles.map(|(name, text)| Attribute::new(name, text, Some("style"), false))
    }

    fn mounted(&self, is_node: bool, is_handle: bool) -> Option<Attribute> {
        let (drag, key) = (self.drag.clone()?, self.key);
        Some(dioxus_elements::events::onmounted(
            move |event: MountedEvent| {
                let Some(element) = event.downcast::<WebElement>() else {
                    return;
                };
                if let Some(item) = drag.engine.borrow_mut().item_of(key) {
                    if is_node {
                        item.node = Some(element.clone());
                    }
                    if is_handle {
                        item.handle = Some(element.clone());
                    }
                }
            },
        ))
    }

    fn handle_attributes(&self, mounted: Option<Attribute>) -> Vec<Attribute> {
        let plain =
            |name: &'static str, value: &str| Attribute::new(name, value.to_owned(), None, false);
        let mut attributes = vec![
            plain("role", "button"),
            plain("tabindex", "0"),
            plain(
                "aria-disabled",
                if self.options.can_drag {
                    "false"
                } else {
                    "true"
                },
            ),
        ];
        if let Some(role_description) = &self.role_description {
            attributes.push(plain("aria-roledescription", role_description));
        }
        if self.is_dragging {
            attributes.push(plain("aria-pressed", "true"));
        }
        attributes.extend(mounted);
        if let Some(drag) = &self.drag {
            if drag.help.is_some() {
                attributes.push(plain("aria-describedby", &drag.instructions_id()));
            }
            if self.options.can_drag {
                attributes.extend(self.listeners(drag));
            }
        }
        // Dioxus compares the attributes of two renders in the order of their names.
        attributes.sort_by_key(|attribute| attribute.name);
        attributes
    }

    fn listeners(&self, drag: &Drag) -> [Attribute; 2] {
        let id: Rc<str> = self.options.id.clone();
        let pressed = {
            let (drag, id) = (drag.clone(), id.clone());
            move |event: PointerEvent| {
                let Some(event) = event.downcast::<WebPointerEvent>() else {
                    return;
                };
                if event.is_primary()
                    && event.button() == 0
                    && !event.default_prevented()
                    && take(event)
                {
                    drag.press(&id, event);
                }
            }
        };
        let key_pressed = {
            let (drag, key) = (drag.clone(), self.key);
            move |event: KeyboardEvent| {
                let Some(event) = event.downcast::<WebKeyboardEvent>() else {
                    return;
                };
                let handle = drag
                    .engine
                    .borrow_mut()
                    .item_of(key)
                    .and_then(|item| item.handle.clone());
                if let Some(handle) = handle.filter(|_| !event.default_prevented()) {
                    drag.key_pressed(&id, event, &handle);
                }
            }
        };
        [
            dioxus_elements::events::onpointerdown(pressed),
            dioxus_elements::events::onkeydown(key_pressed),
        ]
    }
}

/// False when an inner item has this press already.
fn take(event: &WebPointerEvent) -> bool {
    let (event, name): (&JsValue, JsValue) = (event.as_ref(), TAKEN.into());
    let taken = js_sys::Reflect::get(event, &name).is_ok_and(|taken| taken.is_truthy());
    // Fails only on a frozen object, which an event is not.
    let _ = js_sys::Reflect::set(event, &name, &JsValue::TRUE);
    !taken
}
