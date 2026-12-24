use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_i18n::t;
use kangentic_ui_board::context_menu_placement::{MenuSize, Pointer, place_context_menu};
use kangentic_ui_common::page::{self, Listener, use_element_ref};
use kangentic_ui_common::portal::Portal;
use kangentic_ui_kit::Icon;
use kangentic_ui_kit::icon::COPY;
use kangentic_ui_stores_board::screen::use_effect_on;
use wasm_bindgen::JsCast;

use super::use_artifact_picture_menu::ArtifactPictureMenuState;

/// The menu of a right click on a picture: Copy image.
#[component]
pub fn ArtifactPictureMenu(
    menu: ArtifactPictureMenuState,
    oncopy: EventHandler<()>,
    onclose: EventHandler<()>,
) -> Element {
    let element = use_element_ref();
    let pointer = Pointer { x: menu.x, y: menu.y };
    let mut corner = use_signal(|| (pointer.x, pointer.y));
    let place = use_callback({
        let element = element.clone();
        move |pointer: Pointer| {
            let menu = element
                .get()
                .and_then(|element| element.dyn_into::<web_sys::HtmlElement>().ok());
            if let Some(menu) = menu {
                let size = MenuSize {
                    width: menu.offset_width().into(),
                    height: menu.offset_height().into(),
                };
                let (width, height) = page::window_size();
                // The original leaves out the height a menu taller than the window would get.
                let placement = place_context_menu(pointer, size, MenuSize { width, height });
                corner.set((placement.left, placement.top));
            }
        }
    });
    use_effect_on(pointer, move |pointer| {
        place.call(*pointer);
        None::<()>
    });
    page::use_outside_press(true, [&element], move || onclose.call(()));
    page::use_escape(true, move |event| {
        event.prevent_default();
        event.stop_immediate_propagation();
        onclose.call(());
    });
    let blurred = use_hook(|| Rc::new(RefCell::new(None::<Listener>)));
    use_effect(move || {
        let window = page::window();
        *blurred.borrow_mut() =
            window.map(|window| Listener::bubble(&window, "blur", move |_| onclose.call(())));
    });
    let (left, top) = corner();
    rsx! {
        Portal {
            onplaced: move |placed| {
                element.set(Some(placed));
                place.call(pointer);
            },
            draw: move |portal: Vec<Attribute>| rsx! {
                div {
                    class: "fixed z-[2147483646] min-w-[160px] rounded-lg border border-edge bg-surface-raised py-1 shadow-xl overlay-popover-in",
                    style: "left:{left}px;top:{top}px;transform-origin:top left",
                    oncontextmenu: move |event| event.prevent_default(),
                    "data-dismissable-layer": "true",
                    "data-testid": "artifact-picture-menu",
                    ..portal,
                    button {
                        r#type: "button",
                        onclick: move |_| oncopy.call(()),
                        class: "flex w-full items-center gap-2 px-3 py-1.5 text-left text-sm text-fg-secondary hover:bg-surface-hover/40",
                        "data-testid": "artifact-picture-menu-copy",
                        Icon { icon: COPY, size: 14.0, class: "text-fg-faint" }
                        {t!("Copy image")}
                    }
                }
            },
        }
    }
}
