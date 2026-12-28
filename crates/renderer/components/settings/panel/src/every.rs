use kangentic_ui_common::page;
use kangentic_ui_kit::page_timers;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

/// Calls back every so many milliseconds until it is dropped: `setInterval`.
pub(crate) struct Every {
    id: f64,
    _call: Closure<dyn FnMut()>,
}

impl Every {
    /// `None` where there is no page.
    pub(crate) fn new(milliseconds: i32, call: impl FnMut() + 'static) -> Option<Self> {
        page::window()?;
        let call = Closure::<dyn FnMut()>::new(call);
        let id = page_timers::set_interval(call.as_ref().unchecked_ref(), milliseconds);
        Some(Self { id, _call: call })
    }
}

impl Drop for Every {
    fn drop(&mut self) {
        if page::window().is_some() {
            page_timers::clear_interval(self.id);
        }
    }
}
