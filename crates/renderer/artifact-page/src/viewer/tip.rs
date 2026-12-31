//! Play's tip, which the viewer draws itself because no component of the app reaches into this page.

use super::{ButtonEvent, Page, Timer, Verdict, Viewer, px};
use crate::js;

const TIP_DWELL_MS: f64 = 400.0;
const TIP_OFFSET: f64 = 8.0;
/// How near the tip comes to the edge of the view.
const TIP_EDGE: f64 = 8.0;

impl<P: Page> Viewer<P> {
    pub(super) fn hide_play_tip(&mut self) {
        self.page.stop_timer(Timer::PlayTip);
        if let Some(tip) = self.tip.take() {
            self.page.remove(&tip);
        }
        self.tip_for = None;
    }

    /// The pointer has rested on Play.
    pub(super) fn show_waiting_tip(&mut self) {
        if let Some(action) = self.tip_for.clone() {
            self.show_play_tip(&action);
        }
    }

    fn show_play_tip(&mut self, action: &P::Node) {
        self.hide_play_tip();
        let is_live = || {
            let board = self.page.closest(action, "board")?;
            Some(self.page.attribute(&board, "data-live")? == "true")
        };
        if self.still.on || !self.page.is_connected(action) || is_live() == Some(true) {
            return;
        }
        let tip = self.page.create("div");
        self.page.set_attribute(&tip, "class", "viewer-tip");
        self.page.set_attribute(&tip, "role", "tooltip");
        self.page.append_text(&tip, &self.labels.play_tip);
        self.page.append(&self.body, &tip);

        let anchor = self.page.bounds(action);
        let size = self.page.offset_size(&tip);
        let viewport = self.viewport();
        let centered = anchor.left + anchor.width / 2.0 - size.width / 2.0;
        let left = js::max(
            TIP_EDGE,
            js::min(centered, viewport.width - size.width - TIP_EDGE),
        );
        let highest = js::max(TIP_EDGE, self.insets.top.get());
        let lowest = viewport.height - js::max(TIP_EDGE, self.insets.bottom.get()) - size.height;
        let above = anchor.top - TIP_OFFSET - size.height;
        let top = if above >= highest {
            above
        } else {
            js::max(highest, js::min(anchor.bottom() + TIP_OFFSET, lowest))
        };
        let place = format!("translate({}, {})", px(js::round(left)), px(js::round(top)));
        self.page.set_style(&tip, "transform", &place);
        self.tip = Some(tip);
        self.tip_for = Some(action.clone());
    }

    /// What happens to a board's Play button, but for a click. Copy has no tip.
    pub(super) fn on_action_tip(&mut self, action: &P::Node, event: ButtonEvent) -> Verdict {
        if !self.is_play_button(action) {
            return Verdict::PASS;
        }
        let is_shown_for = self.tip_for.as_ref() == Some(action);
        match event {
            ButtonEvent::Click => {}
            ButtonEvent::PointerEnter => {
                self.hide_play_tip();
                self.tip_for = Some(action.clone());
                self.page.start_timer(Timer::PlayTip, TIP_DWELL_MS);
            }
            ButtonEvent::PointerDown => self.hide_play_tip(),
            ButtonEvent::PointerLeave | ButtonEvent::Blur => {
                if is_shown_for {
                    self.hide_play_tip();
                }
            }
            ButtonEvent::Focus => {
                if self.page.is_focus_visible(action) {
                    self.show_play_tip(action);
                }
            }
            ButtonEvent::KeyDown { is_escape } => {
                if is_escape && self.tip.is_some() {
                    self.hide_play_tip();
                    return Verdict::TAKE;
                }
            }
        }
        Verdict::PASS
    }
}
