//! `window.__kangenticTestModules`, with the functions of the original's modules a spec calls by itself, and the
//! fonts the rig's mock says are installed.

use js_sys::{Array, Function, Object, Promise, Reflect};
use kangentic_ui_common::dialogs::image_compress::compress_image;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::File;

use super::{error, forever, put};

/// `compressImage(input, { longEdge, quality })` of `image-compress.ts`.
fn image_compress() -> Object {
    let compress = Closure::<dyn Fn(File, JsValue) -> Promise>::new(|input: File, options: JsValue| {
        future_to_promise(async move {
            let number = |name: &str| {
                let value = Reflect::get(&options, &name.into())?;
                value.as_f64().ok_or_else(|| error(&format!("rig: no {name}")))
            };
            let made = compress_image(&input, number("longEdge")?, number("quality")?).await?;
            Ok(made.into())
        })
    });
    let module = Object::new();
    put(&module, "compressImage", &forever(compress));
    module
}

/// What the mock's `electronAPI.font.getAvailable()` answers now. A spec may replace that function.
async fn mocked_fonts() -> Result<JsValue, JsValue> {
    let api = Reflect::get(&js_sys::global(), &"electronAPI".into())?;
    let font = Reflect::get(&api, &"font".into())?;
    let ask: Function = Reflect::get(&font, &"getAvailable".into())?.dyn_into()?;
    let names = JsFuture::from(Promise::resolve(&ask.call0(&font)?)).await?;
    let names: Array = names.dyn_into()?;
    let face = |name: JsValue| {
        let face = Object::new();
        put(&face, "family", &name);
        JsValue::from(face)
    };
    Ok(names.iter().map(face).collect::<Array>().into())
}

pub fn show(window: &Object) {
    let modules = Object::new();
    put(&modules, "imageCompress", &image_compress());
    put(window, "__kangenticTestModules", &modules);
    // The port asks the browser itself for its fonts, and would list the ones of this computer.
    let fonts = Closure::<dyn Fn() -> Promise>::new(|| future_to_promise(mocked_fonts()));
    put(window, "queryLocalFonts", &forever(fonts));
}
