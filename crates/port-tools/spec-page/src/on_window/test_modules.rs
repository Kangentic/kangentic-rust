//! `window.__kangenticTestModules`, with the functions of the original's modules a spec calls by itself, and the
//! fonts the rig's mock says are installed.

use std::rc::Rc;

use js_sys::{Array, Error, Function, JSON, Object, Promise, Reflect};
use kangentic_ui_app::app_window::AppStores;
use kangentic_ui_common::dialogs::image_compress::compress_image;
use kangentic_ui_utils_board::renderer_failure::{RendererFailure, RendererFailures};
use kangentic_ui_utils_text::terminal::terminal_webgl::{
    AttachWebglOptions, WEBGL_ATTACH_BUDGET, WebglAddon, WebglAttachments,
};
use serde::Serialize;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::File;

use super::{error, forever, put, sign_in};

/// `compressImage(input, { longEdge, quality })` of `image-compress.ts`.
fn image_compress() -> Object {
    let compress =
        Closure::<dyn Fn(File, JsValue) -> Promise>::new(|input: File, options: JsValue| {
            future_to_promise(async move {
                let number = |name: &str| {
                    let value = Reflect::get(&options, &name.into())?;
                    value
                        .as_f64()
                        .ok_or_else(|| error(&format!("rig: no {name}")))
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

/// A part of a report, as the sink of a spec reads it.
fn plain(part: &impl Serialize) -> JsValue {
    let text = serde_json::to_string(part).unwrap_or_default();
    JSON::parse(&text).unwrap_or(JsValue::NULL)
}

fn send_to(sink: &Function, failure: &RendererFailure) {
    let copy = Error::new(&failure.error.message);
    copy.set_name(&failure.error.name);
    put(&copy, "stack", &failure.error.stack.as_str().into());
    let given = Array::of4(
        &copy,
        &plain(&failure.tags),
        &plain(&failure.contexts),
        &plain(&failure.fingerprint),
    );
    if let Err(thrown) = sink.apply(&JsValue::NULL, &given) {
        web_sys::console::error_1(&thrown);
    }
}

/// The two functions of `renderer-failure.ts` that a spec calls, on the window's own reporter.
fn renderer_failure(failures: &Rc<RendererFailures>) -> Object {
    let reports = Rc::clone(failures);
    let set_sink = Closure::<dyn Fn(Option<Function>)>::new(move |sink: Option<Function>| {
        reports.set_sink(sink.map(|sink| {
            Rc::new(move |failure: RendererFailure| send_to(&sink, &failure))
                as Rc<dyn Fn(RendererFailure)>
        }));
    });
    let reports = Rc::clone(failures);
    let reset = Closure::<dyn Fn()>::new(move || reports.reset_renderer_failure_reports());
    let module = Object::new();
    put(&module, "setRendererFailureSink", &forever(set_sink));
    put(&module, "resetRendererFailureReports", &forever(reset));
    module
}

/// The renderer that a spec makes in the place of the browser's.
struct SpecAddon(JsValue);

impl SpecAddon {
    fn call(&self, name: &str) {
        let function = Reflect::get(&self.0, &name.into());
        if let Some(function) = function
            .ok()
            .and_then(|function| function.dyn_into::<Function>().ok())
            && let Err(thrown) = function.call0(&self.0)
        {
            web_sys::console::error_1(&thrown);
        }
    }
}

impl WebglAddon for SpecAddon {
    fn clear_texture_atlas(&self) {
        self.call("clearTextureAtlas");
    }

    fn dispose(&self) {
        self.call("dispose");
    }
}

/// `attachWebglRenderer(terminal, key, { createAddon })` of `terminal-webgl.ts`, on the page's own keeper of WebGL. The
/// terminal is the spec's stand-in, and nothing reads it.
pub fn attach_webgl_renderer(webgl: WebglAttachments) -> JsValue {
    let attach = move |_: JsValue, key: String, options: JsValue| -> Result<JsValue, JsValue> {
        let create: Function = Reflect::get(&options, &"createAddon".into())?.dyn_into()?;
        let attached = webgl.attach(
            &key,
            AttachWebglOptions {
                create_addon: Box::new(move |_| {
                    let addon = create.call0(&JsValue::UNDEFINED).ok()?;
                    Some(Rc::new(SpecAddon(addon)) as Rc<dyn WebglAddon>)
                }),
                retry_delays_ms: Vec::new(),
                attach_budget: WEBGL_ATTACH_BUDGET,
                on_renderer_change: None,
            },
        );
        Ok(Closure::once_into_js(move || drop(attached)))
    };
    forever(Closure::<
        dyn Fn(JsValue, String, JsValue) -> Result<JsValue, JsValue>,
    >::new(attach))
}

/// The original loads the code of this window late. The port has it in its program, so there is nothing to wait for.
fn loaded_pane() -> Object {
    let load = Closure::<dyn Fn() -> Promise>::new(|| Promise::resolve(&JsValue::UNDEFINED));
    let loader = Object::new();
    put(&loader, "load", &forever(load));
    loader
}

pub fn show(window: &Object, modules: &Object, stores: &AppStores) {
    let failures = &stores.window.parts.failures;
    put(modules, "imageCompress", &image_compress());
    put(modules, "rendererFailure", &renderer_failure(failures));
    put(modules, "afterSignInSaved", &sign_in::module(stores));
    put(modules, "changesFileDiffPaneLoader", &loaded_pane());
    put(window, "__kangenticTestModules", modules);
    // The port asks the browser itself for its fonts, and would list the ones of this computer.
    let fonts = Closure::<dyn Fn() -> Promise>::new(|| future_to_promise(mocked_fonts()));
    put(window, "queryLocalFonts", &forever(fonts));
}
