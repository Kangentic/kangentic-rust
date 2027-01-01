//! The tip of a button on a board's tab. The viewer draws it itself, because no component of the app reaches into
//! this page.

use super::{ButtonEvent, Page, Timer, Verdict, Viewer, px};
use crate::js;

const TIP_DWELL_MS: f64 = 400.0;
const TIP_OFFSET: f64 = 8.0;
/// How near the tip comes to the edge of the view.
const TIP_EDGE: f64 = 8.0;

pub(super) struct TipText {
    pub text: String,
    /// The key that does the same, drawn as a chip.
    pub key: Option<&'static str>,
}

impl<P: Page> Viewer<P> {
    pub(super) fn hide_tip(&mut self) {
        self.page.stop_timer(Timer::Tip);
        if let Some(tip) = self.tip.take() {
            self.page.remove(&tip);
        }
        self.tip_for = None;
    }

    /// The pointer has rested on a button.
    pub(super) fn show_waiting_tip(&mut self) {
        if let Some(action) = self.tip_for.clone() {
            self.show_tip(&action);
        }
    }

    fn show_tip(&mut self, action: &P::Node) {
        self.hide_tip();
        let Some(content) = self.tip_of(action) else {
            return;
        };
        if self.still.on || !self.page.is_connected(action) {
            return;
        }
        let tip = self.page.create("div");
        self.page.set_attribute(&tip, "class", "viewer-tip");
        self.page.set_attribute(&tip, "role", "tooltip");
        self.page.append_text(&tip, &content.text);
        if let Some(key) = content.key {
            let chip = self.page.create("kbd");
            self.page.append_text(&chip, key);
            self.page.append(&tip, &chip);
        }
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

    /// Writes the shown tip again, because what it says may have changed.
    pub(super) fn refresh_tip(&mut self) {
        if self.tip.is_some() {
            self.show_waiting_tip();
        }
    }

    /// What happens to a button of a board's tab, but for a click.
    pub(super) fn on_tip_event(&mut self, action: &P::Node, event: ButtonEvent) -> Verdict {
        let is_shown_for = self.tip_for.as_ref() == Some(action);
        match event {
            ButtonEvent::Click => {}
            ButtonEvent::PointerEnter => {
                self.hide_tip();
                self.tip_for = Some(action.clone());
                self.page.start_timer(Timer::Tip, TIP_DWELL_MS);
            }
            ButtonEvent::PointerDown => self.hide_tip(),
            ButtonEvent::PointerLeave | ButtonEvent::Blur => {
                if is_shown_for {
                    self.hide_tip();
                }
            }
            ButtonEvent::Focus => {
                if self.page.is_focus_visible(action) {
                    self.show_tip(action);
                }
            }
            ButtonEvent::KeyDown { is_escape } => {
                if is_escape && self.tip.is_some() {
                    self.hide_tip();
                    // One press undoes one thing. Where the tip says that Esc leaves the board, it does that too.
                    return if self.escape_leaves_live() {
                        Verdict::PASS
                    } else {
                        Verdict::TAKE
                    };
                }
            }
        }
        Verdict::PASS
    }
}
