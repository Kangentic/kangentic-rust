//! A thing that can be dragged, dropped on, or both.

use std::rc::Rc;

use dioxus::prelude::*;
use wasm_bindgen::JsValue;
use web_sys::{Element as WebElement, KeyboardEvent as WebKeyboardEvent, PointerEvent as WebPointerEvent};

use super::area::{AreaContext, Drag, ListContext};
use super::collision::DragId;
use super::engine::Item;
use super::geometry::MoveStyle;

/// Set on a press that an inner item took, so the item around it leaves it alone.
const TAKEN: &str = "dragItemTook";

#[derive(Debug, Clone, PartialEq)]
pub struct DragItemOptions {
    pub id: DragId,
    /// Told to the screen with the id: a task, a column.
    pub kind: Option<&'static str>,
    pub can_drag: bool,
    pub can_drop: bool,
    pub move_style: MoveStyle,
    /// What a screen reader calls it.
    pub role_description: String,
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
            move_style: MoveStyle::default(),
            role_description: "sortable".to_owned(),
        }
    }

    /// Something to drop on that is not dragged itself.
    #[must_use]
    pub fn target(id: impl Into<DragId>) -> Self {
        Self {
            can_drag: false,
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
    is_dragging: bool,
    is_over: bool,
}

/// Makes the component an item of the drag area around it. In an overlay, or with no area, it is a
/// plain element.
pub fn use_drag_item(options: DragItemOptions) -> DragItem {
    let drag = use_hook(|| try_consume_context::<AreaContext>().and_then(|context| context.0));
    let list = use_hook(|| try_consume_context::<ListContext>().and_then(|context| context.0));
    let key = use_hook(|| {
        drag.as_ref()
            .map_or(0, |drag| drag.engine.borrow_mut().next_key())
    });
    // Memos, so an item is drawn again only when its own answer changes.
    let is = |signal: Option<Signal<Option<DragId>>>| {
        let id = options.id.clone();
        use_memo(use_reactive!(
            |(id,)| signal.is_some_and(|signal| signal.read().as_ref() == Some(&id))
        ))
    };
    let is_dragging = is(drag.as_ref().map(|drag| drag.active));
    let is_over = is(drag.as_ref().map(|drag| drag.over));

    if let Some(drag) = &drag {
        drag.engine
            .borrow_mut()
            .register(&options.id, Item::new(key, &options, list));
    }
    use_drop({
        let drag = drag.clone();
        move || {
            if let Some(drag) = &drag {
                drag.engine.borrow_mut().unregister(key);
            }
        }
    });
    DragItem {
        drag,
        key,
        is_dragging: is_dragging(),
        is_over: is_over(),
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
            .chain(self.resting_transform())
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
        attributes.extend(self.resting_transform());
        attributes
    }

    /// Written once. While something is held, the drag writes this style.
    fn resting_transform(&self) -> Option<Attribute> {
        let text = self.options.move_style.at_rest()?;
        Some(Attribute::new("transform", text, Some("style"), false))
    }

    fn mounted(&self, is_node: bool, is_handle: bool) -> Option<Attribute> {
        let (drag, key) = (self.drag.clone()?, self.key);
        Some(dioxus_elements::events::onmounted(move |event: MountedEvent| {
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
        }))
    }

    fn handle_attributes(&self, mounted: Option<Attribute>) -> Vec<Attribute> {
        let plain = |name: &'static str, value: &str| Attribute::new(name, value.to_owned(), None, false);
        let mut attributes = vec![
            plain("role", "button"),
            plain("tabindex", "0"),
            plain(
                "aria-disabled",
                if self.options.can_drag { "false" } else { "true" },
            ),
            plain("aria-roledescription", &self.options.role_description),
        ];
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
                if event.is_primary() && event.button() == 0 && !event.default_prevented() && take(event) {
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
