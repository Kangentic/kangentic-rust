use std::cell::{Cell, RefCell};
use std::rc::Rc;

use js_sys::Function;
use kangentic_ui_common::page;
use kangentic_ui_stores_board::screen::Screens;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// Calls back before every frame, from the next one on, until it is dropped.
pub struct FrameLoop {
    next: Rc<Cell<Option<i32>>>,
    _call: Closure<dyn FnMut()>,
}

/// The browser's number for the frame that was asked for.
fn ask(call: &Function) -> Option<i32> {
    page::window()?.request_animation_frame(call).ok()
}

impl FrameLoop {
    /// `None` where there is no window.
    pub fn new(mut each: impl FnMut() + 'static) -> Option<Self> {
        page::window()?;
        let screens = Screens::here();
        let next = Rc::new(Cell::new(None));
        // The closure asks for itself again.
        let itself = Rc::new(RefCell::new(None::<Function>));
        let call = {
            let (next, itself) = (next.clone(), itself.clone());
            Closure::<dyn FnMut()>::new(move || {
                {
                    let _screens = screens.enter();
                    each();
                }
                next.set(itself.borrow().as_ref().and_then(ask));
            })
        };
        let function: &Function = call.as_ref().unchecked_ref();
        next.set(ask(function));
        itself.replace(Some(function.clone()));
        Some(Self { next, _call: call })
    }
}

impl Drop for FrameLoop {
    fn drop(&mut self) {
        if let (Some(window), Some(next)) = (page::window(), self.next.take()) {
            // Fails only for a frame that never was.
            let _ = window.cancel_animation_frame(next);
        }
    }
}
