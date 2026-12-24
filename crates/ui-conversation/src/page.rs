//! What this crate asks of the browser by itself.

use kangentic_ui_common::page::window;
use wasm_bindgen_futures::JsFuture;

/// Puts a text in the clipboard: `navigator.clipboard.writeText(text)`. The call writes, not the first poll.
/// `false` when the browser refused, or with no page.
pub fn copy_text(text: &str) -> impl Future<Output = bool> + 'static {
    let written = window().map(|window| JsFuture::from(window.navigator().clipboard().write_text(text)));
    async move {
        match written {
            Some(written) => written.await.is_ok(),
            None => false,
        }
    }
}
