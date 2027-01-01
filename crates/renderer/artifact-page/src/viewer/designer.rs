//! The dots of the canvas in the accent, while the Designer works. The app draws the edge around this page.

use kangentic_shared_content::artifacts::designer_sign::DESIGNER_FADE_OUT_MS;

use super::{Page, Timer, Viewer};
use crate::loose::Loose;

const WORKING: &str = "data-working";
const BREATHES: &str = "data-breathes";
/// The next change shows without a fade.
const AT_ONCE: &str = "data-at-once";

impl<P: Page> Viewer<P> {
    fn mark_dots(&self, name: &str, on: bool) {
        if on {
            self.page.set_attribute(&self.designer_dots, name, "");
        } else {
            self.page.remove_attribute(&self.designer_dots, name);
        }
    }

    /// The first word after a load shows at once, because a page that a project switch loads again is no news. The
    /// dots breathe until they have faded out.
    pub(super) fn set_designer_working(&mut self, value: &Loose, motion_off: &Loose) {
        self.hear_motion(motion_off);
        let working = value.is_true();
        self.page.stop_timer(Timer::DesignerFade);
        self.mark_dots(AT_ONCE, self.reduce_motion || !self.heard_designer);
        let breathed = self.page.attribute(&self.designer_dots, BREATHES).is_some();
        let fades_out = self.heard_designer && !working && breathed;
        self.heard_designer = true;
        self.mark_dots(WORKING, working);
        self.mark_dots(BREATHES, !self.reduce_motion && (working || fades_out));
        // Also with no breath, so that the style lands before a later call can ask for a fade.
        self.page.anchor_breath(&self.designer_dots);
        if fades_out {
            self.page
                .start_timer(Timer::DesignerFade, f64::from(DESIGNER_FADE_OUT_MS));
        }
    }

    pub(super) fn designer_faded_out(&self) {
        self.mark_dots(BREATHES, false);
    }
}
