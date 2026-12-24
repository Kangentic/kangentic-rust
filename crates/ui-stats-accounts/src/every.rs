use kangentic_ui_common::page;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::closure::Closure;

/// Calls back every so many milliseconds until it is dropped: `setInterval`.
pub(crate) struct Every {
    id: i32,
    _call: Closure<dyn FnMut()>,
}

impl Every {
    /// `None` where there is no page.
    pub(crate) fn new(milliseconds: i32, call: impl FnMut() + 'static) -> Option<Self> {
        let window = page::window()?;
        let call = Closure::<dyn FnMut()>::new(call);
        let started = window.set_interval_with_callback_and_timeout_and_arguments_0(
            call.as_ref().unchecked_ref(),
            milliseconds,
        );
        Some(Self {
            id: started.ok()?,
            _call: call,
        })
    }
}

impl Drop for Every {
    fn drop(&mut self) {
        if let Some(window) = page::window() {
            window.clear_interval_with_handle(self.id);
        }
    }
}
