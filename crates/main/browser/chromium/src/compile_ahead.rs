//! Which of Chromium's processes compiles the functions of its page ahead.
//!
//! The app's page is one large program of wasm. V8 compiles each function of it at its first call, and a start calls thousands
//! before the board shows. The page names them in a note (`crates/port-tools/symbols/src/first.rs`). With this switch V8 reads
//! it, and compiles them on all its threads while the page loads.
//!
//! V8 calls the note an experiment. So only the renderer of the app's first page gets the switch, and never one that can hold a
//! page of somebody else: Chromium gives a page of another site or another profile a process of its own.

use std::sync::atomic::{AtomicU8, Ordering};

/// Chromium hands its value to V8.
const SWITCH: (&str, &str) = ("js-flags", "--wasm-compilation-hints");

const NO_PAGE: u8 = 0;
const FOR_THE_APP: u8 = 1;
const GONE: u8 = 2;

/// Whether the first renderer is still to come, and whose page it is for.
pub(crate) struct FirstRenderer(AtomicU8);

impl FirstRenderer {
    pub(crate) const fn new() -> Self {
        Self(AtomicU8::new(NO_PAGE))
    }

    /// Chromium is about to make a page. The first one decides, and a page of somebody else ends it in any case: the app's
    /// own may have failed before it had a process.
    pub(crate) fn page_begins(&self, is_own: bool) {
        if is_own {
            self.turn(NO_PAGE, FOR_THE_APP);
        } else {
            self.0.store(GONE, Ordering::Relaxed);
        }
    }

    /// The switch and its value for a new renderer. Only one ever gets it.
    pub(crate) fn switch(&self) -> Option<(&'static str, &'static str)> {
        self.turn(FOR_THE_APP, GONE).then_some(SWITCH)
    }

    fn turn(&self, from: u8, to: u8) -> bool {
        let turned = self
            .0
            .compare_exchange(from, to, Ordering::Relaxed, Ordering::Relaxed);
        turned.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::FirstRenderer;

    #[test]
    fn only_the_first_renderer_of_the_app_compiles_ahead() {
        let first = FirstRenderer::new();
        assert_eq!(first.switch(), None, "nobody asked for a page yet");
        first.page_begins(true);
        let switch = Some(("js-flags", "--wasm-compilation-hints"));
        assert_eq!(first.switch(), switch);
        assert_eq!(first.switch(), None, "one for a page that crashed");
        first.page_begins(true);
        assert_eq!(first.switch(), None, "a second window");
    }

    #[test]
    fn a_page_of_somebody_else_never_does() {
        let first = FirstRenderer::new();
        first.page_begins(false);
        first.page_begins(true);
        assert_eq!(first.switch(), None);

        let first = FirstRenderer::new();
        first.page_begins(true);
        first.page_begins(false);
        assert_eq!(first.switch(), None, "the app's own was never made");
    }
}
