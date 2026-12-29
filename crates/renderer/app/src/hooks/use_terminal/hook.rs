//! [`use_terminal`] itself: a pane for one component.

use kangentic_ui_stores_board::screen::use_effect_each_drawing;
use std::rc::Rc;

use dioxus::core::{use_drop, use_hook};
use kangentic_ui_common::page::ElementRef;
use kangentic_ui_hooks::use_keybinding::use_keybinding;
use kangentic_ui_stores_board::screen::Screens;
use kangentic_ui_utils_text::terminal_find::TerminalFind;
use kangentic_ui_utils_text::terminal_links::link_targets::TerminalLinkBrowser;
use wasm_bindgen::JsCast as _;
use web_sys::HtmlElement;

use super::page_terminal::PageTerminal;
use super::pty_echo::TerminalGrid;
use super::web::WebTerminal;
use super::{ReloadOptions, TerminalOptions, TerminalPane};
use crate::frame::use_frame;
use crate::terminal_page::use_terminal_page;

/// A component's terminal: the answer of `useTerminal`. A clone is the same one, and every call works from
/// anywhere in the page.
#[derive(Clone)]
pub struct TerminalHandle {
    /// For `onmounted` of the element the terminal goes into.
    pub element: ElementRef,
    pane: Rc<TerminalPane>,
    screens: Screens,
}

impl PartialEq for TerminalHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.pane, &other.pane)
    }
}

impl TerminalHandle {
    /// Puts the terminal into the element, once. It does nothing while the element is not on the page.
    pub fn init_terminal(&self) {
        let host = self.element.get();
        let Some(host) = host.and_then(|host| host.dyn_into::<HtmlElement>().ok()) else {
            return;
        };
        let _screens = self.screens.enter();
        self.pane.init(|open| {
            let terminal = WebTerminal::open(&host, open, self.pane.frame(), self.pane.page())?;
            Some(terminal as Rc<dyn PageTerminal>)
        });
    }

    /// Fits the terminal to its pane.
    pub fn fit(&self) {
        let _screens = self.screens.enter();
        self.pane.fit();
    }

    /// Sends a size that waits to the program now.
    pub fn flush_resize(&self) {
        let _screens = self.screens.enter();
        self.pane.flush_resize();
    }

    pub fn focus(&self) {
        let _screens = self.screens.enter();
        self.pane.focus();
    }

    /// Pastes the text, or says that there is no terminal to paste into.
    #[must_use]
    pub fn paste(&self, text: &str) -> bool {
        let _screens = self.screens.enter();
        self.pane.paste(text)
    }

    pub fn reload_scrollback(&self, options: ReloadOptions) {
        let _screens = self.screens.enter();
        self.pane.reload_scrollback(options);
    }

    /// Whether the terminal waits for what its session printed.
    #[must_use]
    pub fn is_scrollback_pending(&self) -> bool {
        self.pane.is_scrollback_pending()
    }

    /// Throws the session's output away while another pane shows it: `suppressDataRef`.
    pub fn set_suppressed(&self, is_suppressed: bool) {
        self.pane.set_suppressed(is_suppressed);
    }

    /// `getDimensions`
    #[must_use]
    pub fn dimensions(&self) -> Option<TerminalGrid> {
        self.pane.dimensions()
    }

    /// The terminal, for its find bar.
    #[must_use]
    pub fn find(&self) -> Rc<dyn TerminalFind> {
        Rc::clone(&self.pane) as _
    }
}

/// The browser beside a terminal, called from outside the screens.
struct BrowserOfScreens {
    browser: Rc<dyn TerminalLinkBrowser>,
    screens: Screens,
}

impl TerminalLinkBrowser for BrowserOfScreens {
    fn open(&self, url: &str) {
        let _screens = self.screens.enter();
        self.browser.open(url);
    }
}

/// The same options, whose calls can come from a timer, a frame or the core.
fn callable_from_anywhere(mut options: TerminalOptions, screens: &Screens) -> TerminalOptions {
    options.on_scrollback_settled = options.on_scrollback_settled.map(|settled| {
        let screens = screens.clone();
        Rc::new(move || {
            let _screens = screens.enter();
            settled();
        }) as Rc<dyn Fn()>
    });
    options.may_take_arrival_focus = options.may_take_arrival_focus.map(|may_take| {
        let screens = screens.clone();
        Rc::new(move |site, element: Option<&HtmlElement>| {
            let _screens = screens.enter();
            may_take(site, element)
        }) as super::MayTakeArrivalFocus
    });
    options.link_browser = options.link_browser.map(|browser| {
        let screens = screens.clone();
        Rc::new(BrowserOfScreens { browser, screens }) as Rc<dyn TerminalLinkBrowser>
    });
    options
}

/// A terminal for one component: `useTerminal`. The host gives the element with [`TerminalHandle::element`] and
/// decides when to call [`TerminalHandle::init_terminal`]. A component that shows another session has to be
/// another component: give it a key.
pub fn use_terminal(options: TerminalOptions) -> TerminalHandle {
    let (frame, page) = (use_frame(), use_terminal_page());
    let handle = use_hook(|| TerminalHandle {
        element: ElementRef::default(),
        pane: TerminalPane::new(frame, page),
        screens: Screens::here(),
    });
    let options = callable_from_anywhere(options, &handle.screens);
    let has_session = options
        .session_id
        .as_deref()
        .is_some_and(|id| !id.is_empty());
    let (pane, shown) = (Rc::clone(&handle.pane), options);
    use_effect_each_drawing(move || pane.update(shown));
    let (handler, mut shortcut) = handle.pane.reset_shortcut();
    // The pane has the session of the last drawing until the effect above runs.
    shortcut.enabled = has_session;
    use_keybinding("terminal.reset", move |event| handler(event), shortcut);
    let pane = Rc::clone(&handle.pane);
    use_drop(move || pane.unmount());
    handle
}
