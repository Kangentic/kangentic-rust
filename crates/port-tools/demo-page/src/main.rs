//! The page of the web demo: the app's own root, in a browser with no window of the app around it.
//!
//! `npm run build:demo` builds it and puts the demo's scripts around it (`demo/README.md`). They answer in place of the
//! core, and this file only says what a window of the app says at its start. Nothing in the app knows of the demo.

#[cfg(any(test, target_family = "wasm"))]
mod replay;

#[cfg(target_family = "wasm")]
mod page {
    use dioxus::core::Runtime;
    use dioxus::prelude::*;
    use js_sys::{Array, Reflect};
    use kangentic_app::{COMPUTER_ARGUMENT_PREFIX, Root, WINDOW_ARGUMENTS, launch};
    use kangentic_i18n::{Locale, give_texts};
    use kangentic_shared_domain::i18n::LOCALE_ARGUMENT_PREFIX;
    use kangentic_ui_sidebar::i18n::activate_locale;
    use wasm_bindgen::JsValue;
    use wasm_bindgen::closure::Closure;

    use crate::replay;

    /// `demo/core.mts` writes them there: the language of the scene, and the computer that the sample install is on.
    const START: &str = "__demoStart";

    /// What `demo/core.mts` calls for another language than English. A page cannot start again, so it changes in place.
    const SHOW_LANGUAGE: &str = "__demoShowLanguage";

    /// What the demo's seed calls before it draws a recording into a terminal of another size.
    const LOAD_REPLAY: &str = "__demoLoadReplayEmulator";

    #[component]
    fn DemoRoot() -> Element {
        rsx! {
            Root {}
            LanguageSwitch {}
        }
    }

    #[component]
    fn LanguageSwitch() -> Element {
        use_hook(|| {
            let runtime = Runtime::current();
            let show = Closure::<dyn Fn(String, Option<String>) -> bool>::new(
                move |code: String, texts| {
                    let Some(locale) = show_language(&code, texts) else {
                        return false;
                    };
                    runtime.in_scope(ScopeId::ROOT, || activate_locale(locale));
                    let page = web_sys::window().and_then(|window| window.document());
                    let page = page.and_then(|page| page.document_element());
                    page.is_some_and(|page| page.set_attribute("lang", locale.code()).is_ok())
                },
            );
            put_on_window(SHOW_LANGUAGE, &show.into_js_value());
        });
        rsx! {}
    }

    /// The language with this code, once its texts are there. English comes with none.
    fn show_language(code: &str, texts: Option<String>) -> Option<Locale> {
        let locale = Locale::from_code(code)?;
        texts
            .is_none_or(|texts| give_texts(locale, texts))
            .then_some(locale)
    }

    /// A plain window takes any new name.
    fn put_on_window(name: &str, value: &JsValue) {
        if let Some(window) = web_sys::window() {
            let _ = Reflect::set(&window, &name.into(), value);
        }
    }

    fn told(name: &str) -> Option<String> {
        let start = Reflect::get(&web_sys::window()?.into(), &START.into()).ok()?;
        Reflect::get(&start, &name.into()).ok()?.as_string()
    }

    pub fn start() {
        kangentic_ui_kit::make_room_for_patches();
        let arguments: Array = [
            (LOCALE_ARGUMENT_PREFIX, "locale"),
            (COMPUTER_ARGUMENT_PREFIX, "computer"),
        ]
        .into_iter()
        .filter_map(|(prefix, name)| Some(JsValue::from(format!("{prefix}{}", told(name)?))))
        .collect();
        put_on_window(WINDOW_ARGUMENTS, &arguments);
        put_on_window(LOAD_REPLAY, &replay::loader());
        launch(DemoRoot);
    }
}

#[cfg(target_family = "wasm")]
fn main() {
    page::start();
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    println!("This is a page. Build it with: npm run build:demo");
}
