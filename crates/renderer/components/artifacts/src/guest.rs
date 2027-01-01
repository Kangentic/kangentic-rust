//! A page of another site or program inside this one: the original's `<webview>`. The browser pane's crate draws
//! it, and the views here hold it through [`Guest`].

use std::rc::Rc;

use dioxus::prelude::*;
use futures_util::future::LocalBoxFuture;
use kangentic_error_reporting::handled_error_copy::CaughtError;
use serde_json::Value;

/// What the loader of a page tells, by the names of Electron's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestEvent {
    /// `dom-ready`
    DomReady,
    /// `did-fail-load`. `is_main_frame` is `None` where the event does not say, here and below.
    LoadFailed {
        code: Option<i32>,
        is_main_frame: Option<bool>,
    },
    /// `did-navigate`
    Navigated,
    /// `did-navigate-in-page`
    NavigatedInPage { is_main_frame: Option<bool> },
    /// `did-frame-navigate`
    FrameNavigated { is_main_frame: Option<bool> },
    /// `did-stop-loading`
    StoppedLoading,
}

/// A page that is drawn. After it is gone each question fails, or gets the answer of a page with nothing in it.
pub trait Guest {
    /// The id the core knows the page by, or `None` before it has one.
    fn id(&self) -> Option<i64>;
    fn focus(&self);
    /// It is a window that lies over the app's page, so what the app draws over it is not seen.
    fn is_own_window(&self) -> bool;
    /// Runs a script in the page, and answers with what it gives.
    fn run(&self, script: String) -> LocalBoxFuture<'static, Result<Value, CaughtError>>;
    /// What the page shows, as a PNG data URL: `captureGuestFrame`.
    fn capture(&self) -> LocalBoxFuture<'static, Result<Option<String>, CaughtError>>;
    /// Where its top left corner is in the window.
    fn corner(&self) -> (f64, f64);
    fn can_go_back(&self) -> bool;
    fn can_go_forward(&self) -> bool;
    fn go_back(&self);
    fn go_forward(&self);
}

/// A guest page to draw. It fills the element it stands in.
#[derive(Clone, PartialEq)]
pub struct GuestPage {
    pub src: String,
    /// The profile that holds its cookies.
    pub partition: String,
    /// `PLUGINS_ATTRIBUTE`: it may show a PDF.
    pub plugins: bool,
    /// `ALLOW_POPUPS_ATTRIBUTE`: it may ask for a window of its own.
    pub popups: bool,
    /// Where it is a window over the app's page, the line of the Designer's sign shows through along its edge.
    pub shows_edge: bool,
    pub test_id: &'static str,
    /// It is drawn. This comes before any event.
    pub onguest: Callback<Rc<dyn Guest>>,
    pub onevent: Callback<GuestEvent>,
}
