//! What a page needs so that a logic edit can be patched into it.

#[cfg(all(target_family = "wasm", debug_assertions))]
use js_sys::{Function, Reflect};
#[cfg(all(target_family = "wasm", debug_assertions))]
use wasm_bindgen::prelude::*;

/// Call it first in `main` of a page. A release page has no patches, and it does nothing there.
///
/// `dx` 0.7.10 makes room for one function per name, and a patch can hold two of one name: an
/// `#[inline(always)]` function that two crates point at, as each `tracing` macro does. The page then
/// refuses the patch and stops, with `table index is out of bounds`. So this gives each patch more room.
#[cfg_attr(
    not(all(target_family = "wasm", debug_assertions)),
    expect(clippy::missing_const_for_fn, reason = "in a live page it is not one")
)]
pub fn make_room_for_patches() {
    #[cfg(all(target_family = "wasm", debug_assertions))]
    {
        let table = wasm_bindgen::function_table();
        let name = JsValue::from_str("grow");
        let Some(grow) = Reflect::get(&table, &name)
            .ok()
            .and_then(|grow| grow.dyn_into::<Function>().ok())
        else {
            return;
        };
        let this = table.clone();
        let with_room = Closure::<dyn Fn(f64) -> Result<JsValue, JsValue>>::new(move |by: f64| {
            grow.call1(&this, &JsValue::from_f64(by * 2.0 + 1000.0))
        });
        // On this one table, in place of the method every table has.
        if Reflect::set(&table, &name, with_room.as_ref()).is_ok() {
            with_room.forget();
        }
    }
}
