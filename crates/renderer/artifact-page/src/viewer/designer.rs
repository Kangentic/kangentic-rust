//! The sign in the accent while the Designer works: the dots of the canvas, and an edge around it.
//!
//! The app draws the edge where it can draw over this page. Where this page is a window over the app's, the app asks
//! for the edge here, and it then does what the dots do.

use kangentic_shared_content::artifacts::designer_sign::DESIGNER_FADE_OUT_MS;

use super::{Answer, Page, Timer, Viewer, json};
use crate::loose::Loose;

const WORKING: &str = "data-working";
const BREATHES: &str = "data-breathes";
/// The next change shows without a fade.
const AT_ONCE: &str = "data-at-once";
const HIDDEN: &str = "hidden";

impl<P: Page> Viewer<P> {
    fn mark(&self, node: &P::Node, name: &str, on: bool) {
        if on {
            self.page.set_attribute(node, name, "");
        } else {
            self.page.remove_attribute(node, name);
        }
    }

    fn mark_sign(&self, name: &str, on: bool) {
        self.mark(&self.designer_dots, name, on);
        if self.draws_edge {
            self.mark(&self.designer_edge, name, on);
        }
    }

    fn sign_is(&self, name: &str) -> bool {
        self.page.attribute(&self.designer_dots, name).is_some()
    }

    /// The first word after a load shows at once, because a page that a project switch loads again is no news. The
    /// sign breathes until it has faded out.
    pub(super) fn set_designer_working(&mut self, value: &Loose, motion_off: &Loose) {
        self.hear_motion(motion_off);
        let working = value.is_true();
        self.page.stop_timer(Timer::DesignerFade);
        self.mark_sign(AT_ONCE, self.reduce_motion || !self.heard_designer);
        let fades_out = self.heard_designer && !working && self.sign_is(BREATHES);
        self.heard_designer = true;
        self.mark_sign(WORKING, working);
        self.mark_sign(BREATHES, !self.reduce_motion && (working || fades_out));
        // Also with no breath, so that the style lands before a later call can ask for a fade.
        self.page.anchor_breath(&self.designer_dots);
        if self.draws_edge {
            self.page.anchor_breath(&self.designer_edge);
        }
        if fades_out {
            self.page
                .start_timer(Timer::DesignerFade, f64::from(DESIGNER_FADE_OUT_MS));
        }
    }

    pub(super) fn designer_faded_out(&self) {
        self.mark_sign(BREATHES, false);
    }

    /// Draws the edge as the dots are now, or takes it away. Answers once that is on the screen. With no sign there is
    /// nothing to wait for.
    pub(super) fn set_designer_edge(&mut self, value: &Loose, answer: Answer) {
        self.draws_edge = value.is_true();
        self.mark(&self.designer_edge, HIDDEN, !self.draws_edge);
        if self.draws_edge {
            for name in [AT_ONCE, WORKING, BREATHES] {
                self.mark(&self.designer_edge, name, self.sign_is(name));
            }
            self.page.anchor_breath(&self.designer_edge);
        }
        let shown = self.draws_edge;
        if self.sign_is(WORKING) || self.sign_is(BREATHES) {
            self.page
                .after_paint(Box::new(move || answer(json(&shown))));
        } else {
            answer(json(&shown));
        }
    }
}
