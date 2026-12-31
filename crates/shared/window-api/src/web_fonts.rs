//! [`LocalFonts`] in a window whose browser is Chromium, which is the one that can list fonts.

use std::cell::OnceCell;

use js_sys::futures::JsFuture;
use js_sys::{Array, Function, Promise, Reflect};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, window};

use super::local_fonts::{FontError, LocalFonts, MEASURE_FONT_SIZE_PX};
use super::web_crash::text_of;

#[derive(Default)]
pub struct WebFonts {
    context: OnceCell<CanvasRenderingContext2d>,
}

fn failed(error: JsValue) -> FontError {
    FontError(text_of(&error).unwrap_or_default())
}

fn canvas_context() -> Option<CanvasRenderingContext2d> {
    let canvas = window()?.document()?.create_element("canvas").ok()?;
    let context = canvas
        .dyn_into::<HtmlCanvasElement>()
        .ok()?
        .get_context("2d");
    context.ok()??.dyn_into().ok()
}

impl LocalFonts for WebFonts {
    async fn families(&self) -> Result<Vec<String>, FontError> {
        let window =
            window().ok_or_else(|| FontError("This window cannot list local fonts".to_owned()))?;
        let query = Reflect::get(&window, &"queryLocalFonts".into())
            .ok()
            .and_then(|query| query.dyn_into::<Function>().ok())
            .ok_or_else(|| FontError("This window cannot list local fonts".to_owned()))?;
        let asked = Promise::resolve(&query.call0(&window).map_err(failed)?);
        let faces = JsFuture::from(asked).await.map_err(failed)?;
        let faces: Array = faces.dyn_into().map_err(failed)?;
        let family = |face: JsValue| {
            let family = Reflect::get(&face, &"family".into()).map_err(failed)?;
            family
                .as_string()
                .ok_or_else(|| FontError("A font has no family".to_owned()))
        };
        faces.iter().map(family).collect()
    }

    fn text_width(&self, text: &str, font_family: &str) -> Result<f64, FontError> {
        let context = match self.context.get() {
            Some(context) => context,
            // One that is not there is not kept, so the next text tries again.
            None => {
                let context = canvas_context().ok_or_else(|| {
                    FontError("This window has no 2D canvas to measure text with".to_owned())
                })?;
                self.context.get_or_init(|| context)
            }
        };
        context.set_font(&format!("{MEASURE_FONT_SIZE_PX}px {font_family}"));
        Ok(context.measure_text(text).map_err(failed)?.width())
    }

    async fn pause(&self) {
        let timer = Promise::new(&mut |resolve, _| {
            if let Some(window) = window() {
                let _ = window.set_timeout_with_callback(&resolve);
            }
        });
        // This promise only resolves.
        let _ = JsFuture::from(timer).await;
    }

    fn now(&self) -> f64 {
        window()
            .and_then(|window| window.performance())
            .map_or(0.0, |performance| performance.now())
    }
}
