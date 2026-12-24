//! How a window starts, and which root it draws.
//!
//! Whoever opens the window calls [`start_window`], and draws [`Root`] once that is done. The root of a
//! [`MainWindow`] comes from [`use_main_window_provider`].

use std::rc::Rc;

use dioxus::core::CapturedError;
use dioxus::prelude::*;
use js_sys::Reflect;
use kangentic_i18n::{Locale, language};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_content::error_reporting::reported_failure_marker::rejection_message;
use kangentic_shared_types::{
    PopOutDescriptor, PopOutKind, RendererErrorContext, RendererErrorContextBoundary,
};
use kangentic_ui_common::error_boundary::ErrorBoundary;
use kangentic_ui_common::messages::TrackRendererError;
use kangentic_ui_common::page::{self, Listener};
use kangentic_ui_helpers_board::page::Spawn;
use kangentic_ui_helpers_board::renderer_failure::RendererFailures;
use kangentic_ui_hooks::window::Answer;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::pop_out::page::PopOutPage;
use kangentic_ui_stores_board::pop_out::pop_out_surface_root::{PopOutSurfaceRoot, PopOutWarmShell};
use kangentic_ui_stores_board::pop_out::read_descriptor::{read_pop_out_descriptor, read_warm_pop_out_kind};
use kangentic_ui_stores_board::screen::ask;
use wasm_bindgen::JsCast as _;

use crate::app::App;
use crate::browser_page::thrown;
use crate::error_reporting::ErrorReporting;
use crate::main_window::MainWindow;

/// The document a window starts in.
pub trait IndexPage {
    /// Calls `listener` for each promise that fails with nobody waiting for it.
    fn on_unhandled_rejection(&self, listener: Box<dyn Fn(CaughtError)>) -> Subscription;
    /// Whether the document names an icon.
    fn has_icon(&self) -> bool;
    /// Gives the document the app's own icon.
    fn add_icon(&self);
    /// `document.documentElement.lang`, by which a browser picks the glyphs of Chinese, Japanese and Korean.
    fn set_language(&self, code: &str);
}

/// What a window starts with.
pub struct WindowParts<'a> {
    pub index: &'a dyn IndexPage,
    pub page: Rc<dyn PopOutPage>,
    pub core: Core,
    /// Runs work with no screen around it, as [`PageWork`](crate::browser_page::PageWork) does.
    pub spawn: Rc<dyn Spawn>,
    pub reporting: &'a ErrorReporting,
    pub failures: &'a RendererFailures,
    /// `activateLocale`, which `ui-sidebar` has.
    pub activate_locale: &'a dyn Fn(Locale) -> Answer<()>,
}

/// Everything before the first drawing. What comes back is kept for as long as the window is there.
pub async fn start_window(window: WindowParts<'_>) -> Subscription {
    // Before any listener or drawing, so that the service sees everything.
    window
        .reporting
        .init_renderer_error_reporting(Rc::clone(&window.page), window.failures);
    let (core, spawn) = (window.core, window.spawn);
    let listening = window.index.on_unhandled_rejection(Box::new(move |reason| {
        let told = TrackRendererError {
            message: rejection_message(&reason).to_owned(),
            context: Some(RendererErrorContext {
                boundary: RendererErrorContextBoundary::UnhandledRejection,
                panel: None,
            }),
        };
        drop(ask(&core, |rest| spawn.spawn(rest), told));
    }));
    if !window.index.has_icon() {
        window.index.add_icon();
    }
    let locale = window.page.window_start().locale;
    if let Err(error) = (window.activate_locale)(locale).await {
        tracing::error!(
            error = error.message,
            "[i18n] Could not load the {} catalog; rendering in English:",
            locale.code()
        );
    }
    window.index.set_language(language().code());
    listening
}

/// Which root a window draws.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowRoot {
    /// The whole app.
    Main,
    /// A window of its own for one thing.
    PopOut(Box<PopOutDescriptor>),
    /// A window built hidden for a kind, which an open takes later.
    Warm(PopOutKind),
}

impl WindowRoot {
    #[must_use]
    pub fn of(page: &dyn PopOutPage) -> Self {
        if let Some(descriptor) = read_pop_out_descriptor(page) {
            return Self::PopOut(Box::new(descriptor));
        }
        read_warm_pop_out_kind(page).map_or(Self::Main, Self::Warm)
    }
}

/// The root of any window. Its context holds an `Rc<dyn PopOutPage>`, and what the root it draws asks for.
#[component]
pub fn Root() -> Element {
    let page = use_context::<Rc<dyn PopOutPage>>();
    // An open that takes this window changes what the page says, and the warm shell shows that by itself.
    let root = use_hook(|| WindowRoot::of(&*page));
    rsx! {
        ErrorBoundary {
            match root {
                WindowRoot::Warm(kind) => rsx! { PopOutWarmShell { kind } },
                WindowRoot::PopOut(descriptor) => rsx! { PopOutSurfaceRoot { descriptor: *descriptor } },
                WindowRoot::Main => rsx! { App {} },
            }
        }
    }
}

/// `onCaughtError`: what `Outside::report_boundary_error` does with an error a boundary caught. The boundary has
/// logged it. `stack_here` is the stack at the call.
pub fn report_boundary_error(
    reporting: &ErrorReporting,
    error: &CapturedError,
    boundary: &RendererErrorContext,
    stack_here: &str,
) {
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: error.to_string(),
        ..CaughtError::default()
    };
    reporting.report_caught_render_error(&error, Some(boundary), None, stack_here);
}

static MAIN_WINDOW: GlobalSignal<Option<MainWindow>> = Signal::global(|| None);

/// Gives the main window to every component below. `make` runs once: a live update of the code keeps the window
/// it made, with every store in it.
pub fn use_main_window_provider(make: impl FnOnce() -> MainWindow) -> MainWindow {
    use_context_provider(|| {
        let kept = MAIN_WINDOW.peek().clone();
        kept.unwrap_or_else(|| {
            let made = make();
            *MAIN_WINDOW.write() = Some(made.clone());
            made
        })
    })
}

/// The document of a browser.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BrowserIndexPage;

impl IndexPage for BrowserIndexPage {
    fn on_unhandled_rejection(&self, listener: Box<dyn Fn(CaughtError)>) -> Subscription {
        let hears = page::window().map(|window| {
            Listener::bubble(&window, "unhandledrejection", move |event| {
                // Fails only for what is no object.
                if let Ok(reason) = Reflect::get(&event, &"reason".into()) {
                    listener(thrown(&reason));
                }
            })
        });
        Subscription::new(move || drop(hears))
    }

    fn has_icon(&self) -> bool {
        let found = page::document().map(|document| document.query_selector("link[rel=\"icon\"]"));
        matches!(found, Some(Ok(Some(_))))
    }

    fn add_icon(&self) {
        let Some(document) = page::document() else {
            return;
        };
        let link = document.create_element("link");
        if let (Ok(link), Some(head)) = (link, document.head()) {
            let link: web_sys::Element = link.unchecked_into();
            let href = asset!("/assets/brandmark-small.svg").to_string();
            for (name, value) in [("rel", "icon"), ("type", "image/svg+xml"), ("href", &href)] {
                // Every page knows these names.
                let _ = link.set_attribute(name, value);
            }
            let _ = head.append_child(&link);
        }
    }

    fn set_language(&self, code: &str) {
        if let Some(root) = page::document().and_then(|document| document.document_element()) {
            // Every page knows this name.
            let _ = root.set_attribute("lang", code);
        }
    }
}
