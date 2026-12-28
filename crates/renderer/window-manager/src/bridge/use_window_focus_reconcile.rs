//! Gives the keyboard to the window now in front when the one that had it closes.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::use_hook;
use kangentic_ui_common::page;
use kangentic_ui_hooks::reactive::{use_effect_with, use_store};

use crate::app::WindowsApp;
use crate::store::types::{ManagedWindow, WindowMap};

/// Remembers how many windows could be seen.
#[derive(Debug, Default)]
pub struct WindowFocusReconcile(Cell<usize>);

impl WindowFocusReconcile {
    /// The window in front when fewer can be seen than last time. A window that was hidden counts as closed.
    pub fn front_after_close(&self, windows: &WindowMap) -> Option<String> {
        let seen: Vec<&ManagedWindow> = windows
            .values()
            .map(|window| &**window)
            .filter(|window| !window.is_dormant())
            .collect();
        let before = self.0.replace(seen.len());
        let front = seen.iter().copied().reduce(|top, window| {
            if window.z_index > top.z_index {
                window
            } else {
                top
            }
        });
        front
            .filter(|_| seen.len() < before)
            .map(|window| window.id.clone())
    }
}

/// Whether nothing has the keyboard: the page gives it to its body when the element that had it goes away.
pub fn is_focus_lost<Element: PartialEq>(active: Option<&Element>, body: Option<&Element>) -> bool {
    active.is_none() || active == body
}

/// Finds the part of a window's terminal that takes the keyboard.
#[must_use]
pub fn terminal_selector(window_id: &str) -> String {
    format!(r#"[data-testid="window-frame-{window_id}"] .xterm-helper-textarea"#)
}

/// Focuses a window's terminal, unless something still has the keyboard.
fn focus_terminal_of(window_id: &str) {
    let Some(document) = page::document() else {
        return;
    };
    let (active, body) = (document.active_element(), document.body());
    if !is_focus_lost(active.as_ref(), body.as_deref()) {
        return;
    }
    if let Ok(Some(terminal)) = document.query_selector(&terminal_selector(window_id)) {
        page::focus(&terminal);
    }
}

pub fn use_window_focus_reconcile(app: &WindowsApp) {
    let windows = use_store(app.layers.board.store(), |state| state.windows.clone());
    let reconcile = use_hook(|| Rc::new(WindowFocusReconcile::default()));
    use_effect_with(windows, move |windows| {
        if let Some(front) = reconcile.front_after_close(windows) {
            focus_terminal_of(&front);
        }
        None
    });
}
