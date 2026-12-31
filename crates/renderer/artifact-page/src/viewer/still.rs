//! The page as a picture is taken of it: one board that fills the window, and attributes on `<html>` that
//! say when it is ready.

use std::rc::Rc;

use kangentic_shared_content::artifacts::canvas_manifest::PAGE_ENTRY_FILE;
use kangentic_shared_content::artifacts::viewer_protocol::ViewerShowResult;

use super::boards::MountedBoard;
use super::{Page, Timer, Viewer, written};
use crate::view_math::Origin;

/// How long a loaded board gets to say its height.
const STILL_HEIGHT_WAIT_MS: f64 = 700.0;

impl<P: Page> Viewer<P> {
    pub(super) fn place_still(&self) {
        let Some(entry) = self.mounted.first() else {
            return;
        };
        let zoom = self.viewport().width / entry.page.width;
        let Origin { left, top } = entry.page_origin();
        self.page
            .set_attribute(&entry.page.element, "data-still-board", "");
        self.move_layer(-left * zoom, -top * zoom, zoom);
    }

    pub(super) fn report_still(&self, height_known: bool) {
        let Some(entry) = self.mounted.first() else {
            return;
        };
        let width = entry.page.width;
        let height = entry.page.sizing.get().height * self.viewport().width / width;
        self.page
            .set_attribute(&self.root, "data-still-height", &written(height));
        if entry.board.file != PAGE_ENTRY_FILE {
            self.page
                .set_attribute(&self.root, "data-still-width", &written(width));
        }
        if self.still.loaded && height_known {
            self.page.set_attribute(&self.root, "data-still", "ready");
        }
    }

    /// The still's version is shown, or could not be.
    pub(super) fn on_still_shown(&mut self, result: &ViewerShowResult) {
        let reason = match result {
            ViewerShowResult::Failed { reason, .. } => reason.as_str(),
            ViewerShowResult::Shown { .. } if self.mounted.is_empty() => "no_board",
            ViewerShowResult::Shown { .. } => {
                self.still_board = self.mounted.first().cloned();
                self.place_still();
                return;
            }
        };
        self.page
            .set_attribute(&self.root, "data-still-reason", reason);
        self.page.set_attribute(&self.root, "data-still", "failed");
    }

    pub(super) fn on_still_loaded(&mut self, frame: &P::Node) {
        let is_it = |board: &&Rc<MountedBoard<P::Node>>| board.page.frame == *frame;
        let Some(board) = self.still_board.as_ref().filter(is_it) else {
            return;
        };
        let heard = board.page.heard.get();
        self.still.loaded = true;
        self.report_still(heard);
        self.page
            .start_timer(Timer::StillHeight, STILL_HEIGHT_WAIT_MS);
    }
}
