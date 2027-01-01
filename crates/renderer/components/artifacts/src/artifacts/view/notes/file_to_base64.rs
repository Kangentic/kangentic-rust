//! A dropped file for the import.

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use js_sys::Uint8Array;
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;

/// The file's bytes as base64. The core checks its size and its type.
///
/// # Errors
/// When the browser cannot read the file any more.
pub async fn file_to_base64(file: &web_sys::Blob) -> Result<String, JsValue> {
    let bytes = JsFuture::from(file.array_buffer()).await?;
    Ok(BASE64_STANDARD.encode(Uint8Array::new(&bytes).to_vec()))
}
