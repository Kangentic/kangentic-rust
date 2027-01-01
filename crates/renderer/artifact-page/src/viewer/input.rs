//! The pointer, the wheel and the keyboard.

use kangentic_shared_content::artifacts::marks::moved_past_slop;
use kangentic_shared_content::artifacts::view_zoom::{
    KEYBOARD_ZOOM_STEP, WheelTurn, wheel_pan, wheel_zoom,
};
use kangentic_shared_content::artifacts::viewer_protocol::{
    MOUSE_BACK_BUTTON, ViewerEvent, ViewerTool, ViewerViewKey,
};

use super::boards::{MountedBoard, number_of_index};
use super::mark_gestures::BoardClick;
use super::place::MovedBy;
use kangentic_shared_types::Is;

use super::{KeyEvent, Page, Pan, PointerEvent, Timer, Verdict, Viewer, WheelEvent};
use crate::loose::{Loose, number_of};
use crate::mark_math::{nearest_board, point_at};
use crate::view_math::view_at;

/// How long a click waits, in case it is the first of a double click.
const VIEW_CLICK_DELAY_MS: f64 = 300.0;

impl<P: Page> Viewer<P> {
    /// What someone does on a live board that its frame would keep to itself.
    pub(super) fn on_board_gesture(&mut self, entry: &MountedBoard<P::Node>, gesture: &Loose) {
        let number = |key: &str| gesture.get(key).as_finite();
        match gesture.get("kind").as_text() {
            Some("pan") => {
                if let (Some(x), Some(y)) = (number("dx"), number("dy")) {
                    self.pan_by(x, y);
                }
            }
            Some("zoom") => {
                let (Some(delta_y), Some(x), Some(y)) =
                    (number("deltaY"), number("x"), number("y"))
                else {
                    return;
                };
                let frame = self.page.bounds(&entry.page.frame_box);
                let canvas = self.page.bounds(&self.canvas);
                let zoom = self.view.zoom.get();
                let turn = WheelTurn {
                    delta_mode: 0,
                    delta_x: 0.0,
                    delta_y,
                    shift_key: false,
                };
                self.zoom_around(
                    wheel_zoom(&turn, self.viewport().height),
                    frame.left + x * zoom - canvas.left,
                    frame.top + y * zoom - canvas.top,
                );
            }
            // A key typed into the live board never comes here, so the board sends its Escape.
            Some("escape") => self.press_escape(true),
            Some("back") => self.emit(ViewerEvent::Back),
            _ => {}
        }
    }

    fn pan_by(&mut self, x: f64, y: f64) {
        let view = &self.view;
        let next = view_at(view.x.get() + x, view.y.get() + y, view.zoom.get());
        self.apply_view(&next, MovedBy::User);
    }

    /// A mouse button came up anywhere in the window.
    pub fn on_mouse_up(&mut self, button: i16) -> Verdict {
        if button != MOUSE_BACK_BUTTON {
            return Verdict::PASS;
        }
        self.emit(ViewerEvent::Back);
        Verdict::PREVENT
    }

    pub fn on_context_menu(&mut self, target: Option<&P::Node>, x: f64, y: f64) -> Verdict {
        if self.still.on || self.page_showing {
            return Verdict::PASS;
        }
        let hit = || {
            let target = target?;
            let mut boards = self.mounted.iter();
            let board = boards.position(|entry| self.page.contains(&entry.page.element, target))?;
            let point = self.board_point(self.mounted.get(board)?, x, y);
            Some((board, self.mark_at(board, &point)?))
        };
        if let Some((board, mark)) = hit() {
            self.board_menu_open = true;
            self.emit(ViewerEvent::BoardMenu {
                board: number_of_index(board),
                mark,
                x: x.into(),
                y: y.into(),
            });
        }
        Verdict::PREVENT
    }

    /// Any press or key in the window, before anything else hears it. It closes a mark's menu, and Escape
    /// does nothing more.
    pub fn on_any_press(&mut self, is_escape_key: bool) -> Verdict {
        if !self.board_menu_open {
            return Verdict::PASS;
        }
        self.board_menu_open = false;
        self.emit(ViewerEvent::BoardMenuDismiss);
        if is_escape_key {
            Verdict::TAKE
        } else {
            Verdict::PASS
        }
    }

    fn update_pan_cursor(&self) {
        let panning = match (&self.pan, self.space_held) {
            (Some(_), _) => "active",
            (None, true) => "ready",
            (None, false) => "",
        };
        self.page
            .set_attribute(&self.canvas, "data-panning", panning);
    }

    pub fn on_wheel(&mut self, event: &WheelEvent) -> Verdict {
        let height = self.viewport().height;
        if event.zooms {
            let bounds = self.page.bounds(&self.canvas);
            self.zoom_around(
                wheel_zoom(&event.turn, height),
                event.x - bounds.left,
                event.y - bounds.top,
            );
            return Verdict::PREVENT;
        }
        let scrolled = wheel_pan(&event.turn, height);
        let view = &self.view;
        let next = view_at(
            view.x.get() - scrolled.x.get(),
            view.y.get() - scrolled.y.get(),
            view.zoom.get(),
        );
        self.scroll_view(&next);
        Verdict::PREVENT
    }

    pub fn on_pointer_down(&mut self, event: &PointerEvent<P::Node>) -> Verdict {
        let target = &event.target;
        let is_left = event.button == 0;
        let live = self.live_board.and_then(|index| self.mounted.get(index));
        let on_live_frame =
            live.is_some_and(|entry| self.page.contains(&entry.page.frame_box, target));
        let on_live_board = on_live_frame && self.page.closest(target, "board-shield").is_none();
        let on_tab = self.page.closest(target, "board-actions").is_some();
        if is_left {
            self.tab_presses = [self.tab_presses[1], on_tab];
        }
        if is_left && on_tab {
            return Verdict::PASS;
        }
        // A press beside a field that was clicked in a live page takes the keyboard back from that page.
        let in_frame = |node: P::Node| self.page.is_frame(&node);
        if !on_live_board && self.page.focused().is_some_and(in_frame) {
            self.page.focus(&self.canvas);
        }
        if is_left && !self.space_held && !self.view_only {
            let badge = self.page.closest(target, "mark-badge");
            let sent = badge.filter(|badge| self.page.attribute(badge, "data-pending").is_none());
            if let Some(badge) = sent {
                let number = self.page.attribute(&badge, "data-number");
                self.emit(ViewerEvent::Mark {
                    number: number_of(&number.unwrap_or_default()).into(),
                });
                return Verdict::PREVENT;
            }
        }
        if self.view_only {
            self.cancel_view_click();
        }
        let clicks = self.view_only && is_left && !self.space_held && self.live_board.is_none();
        if is_left && self.live_board.is_some() && !on_live_frame {
            self.set_live(None);
        }
        let active = self.active_tool().filter(|_| is_left && !self.space_held);
        let on_beside = self.page.closest(target, "board-beside").is_some();
        let marks = matches!(active, Some(ViewerTool::Draw | ViewerTool::Select));
        if marks && !on_live_board && !on_beside {
            let under = self.board_under(target);
            let nearest = || nearest_board(&point_at(event.x, event.y), &self.board_rects());
            if let Some(board) = under.or_else(nearest) {
                self.page.capture_pointer(event.pointer);
                if active == Some(ViewerTool::Draw) {
                    self.start_mark_gesture(event, board, under.is_some());
                } else {
                    self.start_box_gesture(event, board, under.is_some());
                }
                return Verdict::PREVENT;
            }
        }
        let pans = event.button == 1 || (is_left && (self.space_held || !on_live_board));
        if !pans {
            return Verdict::PASS;
        }
        self.page.capture_pointer(event.pointer);
        let selecting = active == Some(ViewerTool::Select);
        let pick = if selecting && !on_beside {
            self.board_under(target)
        } else {
            None
        };
        self.pan = Some(Pan {
            pointer: event.pointer,
            start_x: event.x,
            start_y: event.y,
            view_x: self.view.x.get(),
            view_y: self.view.y.get(),
            clicks,
            pick,
            missed: selecting && pick.is_none(),
        });
        self.update_pan_cursor();
        Verdict::PREVENT
    }

    pub fn on_pointer_move(&mut self, event: &PointerEvent<P::Node>) {
        if self.move_gesture(event) {
            return;
        }
        let Some(mut pan) = self.pan.filter(|pan| pan.pointer == event.pointer) else {
            return;
        };
        if self.glide.is_some() {
            // The drag takes over from the glide where that has come to.
            pan = Pan {
                start_x: event.x,
                start_y: event.y,
                view_x: self.view.x.get(),
                view_y: self.view.y.get(),
                ..pan
            };
            self.pan = Some(pan);
        }
        let next = view_at(
            pan.view_x + event.x - pan.start_x,
            pan.view_y + event.y - pan.start_y,
            self.view.zoom.get(),
        );
        self.apply_view(&next, MovedBy::User);
    }

    pub fn on_double_click(&mut self, target: &P::Node, x: f64, y: f64) {
        self.cancel_view_click();
        if let Some(pick) = self.last_pick.take() {
            self.emit(ViewerEvent::PickWithdrawn {
                pick_id: pick.into(),
            });
        }
        // A live board that has not answered the first click yet would pick after this.
        self.drop_live_misses();
        // Fit moves the boards under a pointer that stands still, so a fast second press can land on a page.
        if self.page.closest(target, "mark-badge").is_some() || self.tab_presses.contains(&true) {
            return;
        }
        let under = self.mounted.iter().position(|entry| {
            let bounds = self.page.bounds(&entry.page.frame_box);
            x >= bounds.left && x <= bounds.right() && y >= bounds.top && y <= bounds.bottom()
        });
        if under.is_some() {
            self.set_live(under);
        }
    }

    pub fn on_pointer_up(&mut self, event: &PointerEvent<P::Node>) {
        if self.end_gesture(event, false) {
            return;
        }
        let Some(pan) = self.pan.filter(|pan| pan.pointer == event.pointer) else {
            return;
        };
        if !moved_past_slop(pan.start_x, pan.start_y, event.x, event.y) {
            if pan.clicks {
                self.page.start_timer(Timer::ViewClick, VIEW_CLICK_DELAY_MS);
            } else if let Some(board) = pan.pick {
                self.board_click = Some(BoardClick {
                    board,
                    x: event.x,
                    y: event.y,
                    picks: true,
                });
            } else if pan.missed {
                self.cancel_view_click();
                self.emit(ViewerEvent::PickMissed);
            }
        }
        self.end_pan();
    }

    fn end_pan(&mut self) {
        self.pan = None;
        self.update_pan_cursor();
    }

    /// `count` is which click of a row this is.
    pub fn on_click(&mut self, count: i32) {
        let clicked = self.board_click.take();
        let is_first = count < 2;
        if is_first {
            self.last_pick = None;
        }
        let Some(click) = clicked else { return };
        let Some(entry) = self.mounted.get(click.board).cloned() else {
            return;
        };
        let point = self.board_point(&entry, click.x, click.y);
        let picks = click.picks && is_first;
        if self.live_board == Some(click.board) {
            // Every click of a fast row reaches a live page, so a stepper there counts each.
            self.press_live_page(entry, click.board, &point, count.max(1), picks);
        } else if picks {
            self.send_pick(click.board, &point);
        }
    }

    pub fn on_pointer_cancel(&mut self, event: &PointerEvent<P::Node>) {
        if self.end_gesture(event, true) {
            return;
        }
        if self.pan.is_some_and(|pan| pan.pointer == event.pointer) {
            self.end_pan();
        }
    }

    /// The key the Timeline answers to, while the page is view only.
    fn view_key(&self, event: &KeyEvent) -> Option<ViewerViewKey> {
        let keys = &event.keys;
        if !self.view_only || keys.ctrl_key || keys.meta_key || keys.alt_key || keys.shift_key {
            return None;
        }
        match keys.key.as_str() {
            "ArrowLeft" => Some(ViewerViewKey::Left),
            "ArrowRight" => Some(ViewerViewKey::Right),
            "Enter" if !event.on_button => Some(ViewerViewKey::Enter),
            _ => None,
        }
    }

    /// Escape undoes one thing, the first of these there is: the drag under way, the Timeline, the live board. A lit
    /// tool and all else is for the app, which knows what was typed at a waiting mark. `from_board` marks a press
    /// that a board sent, because its page can make one up.
    fn press_escape(&mut self, from_board: bool) {
        // A click that the live board has not answered yet would pick after this.
        self.drop_live_misses();
        if self.drop_gesture() {
            return;
        }
        if self.view_only {
            self.emit(ViewerEvent::ViewKey {
                key: ViewerViewKey::Escape,
            });
        } else if self.escape_leaves_live() {
            self.set_live(None);
        } else {
            self.emit(ViewerEvent::Escape {
                from_board: from_board.then_some(Is),
            });
        }
    }

    pub fn on_key_down(&mut self, event: &KeyEvent) -> Verdict {
        let keys = &event.keys;
        let is_first = !event.repeat;
        if keys.key == " " && is_first && !event.on_button {
            self.space_held = true;
            self.update_pan_cursor();
            return Verdict::PREVENT;
        }
        if keys.key == "Escape" {
            // Held down it is one press, so it never goes on to the next thing.
            if is_first {
                self.press_escape(false);
            }
            return Verdict::PREVENT;
        }
        let pressed = if self.tool_keys.is_toggle_view(keys) {
            Some((ViewerEvent::ToggleView, is_first))
        } else if let Some(key) = self.view_key(event) {
            let repeats = matches!(key, ViewerViewKey::Left | ViewerViewKey::Right);
            Some((ViewerEvent::ViewKey { key }, is_first || repeats))
        } else if let Some(event) = self.shortcut(event) {
            Some((event, is_first))
        } else if keys.key == "Enter" && !keys.shift_key && !keys.alt_key && !event.on_button {
            Some((ViewerEvent::Send, is_first))
        } else {
            None
        };
        if let Some((event, sends)) = pressed {
            if sends {
                self.emit(event);
            }
            return Verdict::PREVENT;
        }
        if !(keys.ctrl_key || keys.meta_key) || self.page_showing {
            return Verdict::PASS;
        }
        match keys.key.as_str() {
            "0" => {
                self.reset_view();
            }
            "=" | "+" => self.zoom_around_center(KEYBOARD_ZOOM_STEP),
            "-" => self.zoom_around_center(1.0 / KEYBOARD_ZOOM_STEP),
            _ => return Verdict::PASS,
        }
        Verdict::PREVENT
    }

    /// The tool or the zoom a shortcut presses.
    fn shortcut(&self, event: &KeyEvent) -> Option<ViewerEvent> {
        if self.page_showing {
            return None;
        }
        let tool = self.tool_keys.tool(&event.keys);
        if let Some(tool) = tool.filter(|_| self.marking && !self.view_only) {
            return Some(ViewerEvent::Tool { tool });
        }
        let zoom = self.tool_keys.zoom(&event.keys)?;
        Some(ViewerEvent::ZoomKey { zoom })
    }

    pub fn on_key_up(&mut self, key: &str) {
        if key == " " {
            self.release_space();
        }
    }

    /// The window lost focus, so a held key's release is never heard.
    pub fn on_window_blur(&mut self) {
        self.release_space();
    }

    fn release_space(&mut self) {
        self.space_held = false;
        self.update_pan_cursor();
    }
}
