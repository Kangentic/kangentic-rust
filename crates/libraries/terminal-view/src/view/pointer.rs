//! The mouse, the wheel, touch and the scrollbar.
//!
//! Follows `browser/services/MouseService.ts`, `browser/services/SelectionService.ts` and
//! `browser/Viewport.ts` of xterm.js.
//! Copyright (c) 2017, 2019, 2024 The xterm.js authors. MIT License.

use super::{Effect, Outcome, Timer, View};
use crate::input::mouse::{Button, Encoded, FAST_SCROLL, MouseAction, Report, Wheel};
use crate::input::touch::Touch;
use crate::input::{Held, Platform, move_cursor};
use crate::select::Point;
use kangentic_shared_domain::js::round;

/// A mouse event. `x` and `y` are CSS pixels from the top left cell. The rest is as in the browser's own.
#[derive(Clone, Copy, Debug)]
pub struct MouseEvent {
    pub x: f64,
    pub y: f64,
    pub button: i16,
    pub buttons: u16,
    /// `detail`: 2 for a double click.
    pub clicks: i32,
    pub held: Held,
    /// `timeStamp`, in milliseconds.
    pub time: f64,
}

const LEFT: i16 = 0;
const DRAG_SCROLL_EVERY: u32 = 50;
/// How far outside the terminal a drag scrolls fastest.
const DRAG_SCROLL_REACH: f64 = 50.0;
const DRAG_SCROLL_LINES: f64 = 15.0;
/// Longer than this and a click with Alt is not one that moves the cursor.
const QUICK_CLICK: f64 = 500.0;
/// `wheelDeltaY` of one notch, and how many pixels it scrolls.
const NOTCH: f64 = 120.0;
const NOTCH_PIXELS: f64 = 50.0;
/// Half the size the text box gets under the mouse.
const TEXT_BOX_REACH: f64 = 10.0;

impl View {
    /// The cell under the mouse, counted from 1. For a selection the right half of a cell counts as the
    /// next one, which can be one past the last.
    fn cell_at(&self, x: f64, y: f64, is_selection: bool) -> Point {
        let half = if is_selection {
            self.cell_width / 2.0
        } else {
            0.0
        };
        let columns = self.content().columns() as i32 + i32::from(is_selection);
        Point {
            x: (((x + half) / self.cell_width).ceil() as i32).clamp(1, columns),
            y: ((y / self.cell_height).ceil() as i32).clamp(1, self.last_row() + 1),
        }
    }

    pub(super) fn link_cell_at(&self, x: f64, y: f64) -> Point {
        let cell = self.cell_at(x, y, false);
        Point {
            x: cell.x,
            y: cell.y + self.content().buffer().display_top,
        }
    }

    fn selection_cell_at(&self, event: &MouseEvent) -> Point {
        let cell = self.cell_at(event.x, event.y, true);
        Point {
            x: cell.x - 1,
            y: cell.y - 1 + self.content().buffer().display_top,
        }
    }

    // Reports for the program

    fn report(&mut self, x: f64, y: f64, button: Button, action: MouseAction, held: Held) {
        let width = self.content().columns() as f64 * self.cell_width;
        let height = self.content().rows() as f64 * self.cell_height;
        let x = x.max(0.0).min(width - 1.0);
        let y = y.max(0.0).min(height - 1.0);
        let report = Report {
            column: (x / self.cell_width).floor() as i32 + 1,
            row: (y / self.cell_height).floor() as i32 + 1,
            x: x.floor() as i32,
            y: y.floor() as i32,
            button,
            action,
            held,
        };
        let (protocol, encoding) = self.content().mouse();
        match self.reporter.report(report, protocol, encoding) {
            Some(Encoded::Text(text)) => self.send(text),
            Some(Encoded::Bytes(bytes)) => self.effects.push(Effect::SendBytes(bytes)),
            None => {}
        }
    }

    fn report_mouse(&mut self, event: &MouseEvent, action: MouseAction) {
        let button = if action == MouseAction::Move {
            Button::from_held(event.buttons)
        } else {
            Button::from_number(event.button)
        };
        self.report(event.x, event.y, button, action, event.held);
    }

    /// Shift selects text while a program reads the mouse, but not on a Mac.
    fn forces_selection(&self, event: &MouseEvent) -> bool {
        self.platform != Platform::Mac && event.held.shift
    }

    // The mouse

    /// A button went down on the terminal.
    pub fn mouse_down(&mut self, event: &MouseEvent) -> Outcome {
        self.hover.pressed = self.hover.current.as_ref().map(|found| found.link.clone());
        let stop = self.start_selecting(event);
        self.effects.push(Effect::Focus);
        let (protocol, _) = self.content().mouse();
        if protocol.is_active() && !self.forces_selection(event) {
            self.report_mouse(event, MouseAction::Down);
            self.reports_up = protocol.wants_up();
            self.reports_drag = protocol.wants_drag();
        }
        Outcome {
            prevent: true,
            stop,
        }
    }

    /// Returns whether the press is not for the program that reads the mouse.
    fn start_selecting(&mut self, event: &MouseEvent) -> bool {
        self.pressed_at = event.time;
        if event.button != LEFT || !(self.can_select || self.forces_selection(event)) {
            return false;
        }
        self.drag_scroll = 0;
        let at = self.selection_cell_at(event);
        let content = self.terminal.content();
        if self.can_select && event.held.shift {
            self.selection.extend(at);
        } else {
            match event.clicks {
                1 => {
                    if self.selection.press(content, at, event.held.alt) {
                        self.effects.push(Effect::SelectionChanged);
                    }
                }
                2 => self.select_word(at, true),
                3 => self.selection.select_line(content, at.y),
                _ => {}
            }
        }
        self.is_selecting = true;
        self.effects.push(Effect::Start {
            timer: Timer::DragScroll,
            milliseconds: DRAG_SCROLL_EVERY,
            repeats: true,
        });
        self.selected_with_mouse();
        !self.can_select
    }

    /// Selects the link under the mouse, or else the word.
    fn select_word(&mut self, at: Point, is_double_click: bool) {
        let content = self.terminal.content();
        if let Some(found) = &self.hover.current {
            let start = Point {
                x: found.link.start.x - 1,
                y: found.link.start.y - 1,
            };
            let length = found.link.length(content.columns() as i32);
            self.selection.select_link(start, length, is_double_click);
        } else {
            self.selection
                .select_word(content, at, is_double_click, is_double_click);
        }
    }

    /// On Linux a middle click pastes what is selected, so the browser needs it in the text box.
    fn selected_with_mouse(&mut self) {
        self.redraw_marks();
        if self.platform != Platform::Linux {
            return;
        }
        let text = self.selected_text();
        if !text.is_empty() {
            self.effects
                .extend([Effect::SetText(text), Effect::Focus, Effect::SelectText]);
        }
    }

    /// The mouse moved. `is_inside` is false for a move outside the terminal, which the page passes on
    /// because a drag can go there.
    pub fn mouse_move(&mut self, event: &MouseEvent, is_inside: bool) -> Outcome {
        if is_inside {
            self.is_box_cursor = event.held.alt;
            self.hover_at(event.x, event.y);
            if event.buttons == 0 && self.content().mouse().0.wants_move() {
                self.report_mouse(event, MouseAction::Move);
            }
        }
        if self.is_selecting {
            self.drag_selection(event);
            return Outcome {
                prevent: false,
                stop: true,
            };
        }
        if self.reports_drag && event.buttons != 0 {
            self.report_mouse(event, MouseAction::Move);
        }
        Outcome::LEFT
    }

    /// The mouse moved beside the text but still on the terminal, with no button held.
    pub fn mouse_move_beside(&mut self, event: &MouseEvent) {
        if event.buttons == 0 && self.content().mouse().0.wants_move() {
            self.report_mouse(event, MouseAction::Move);
        }
    }

    fn drag_selection(&mut self, event: &MouseEvent) {
        if !self.selection.is_started() {
            return;
        }
        let at = self.selection_cell_at(event);
        self.drag_scroll = self.drag_scroll_at(event.y);
        if self
            .selection
            .drag(self.terminal.content(), at, self.drag_scroll)
        {
            self.selected_with_mouse();
        }
    }

    /// How many lines a drag scrolls at once: more the further outside the terminal it is.
    fn drag_scroll_at(&self, y: f64) -> i32 {
        let height = self.content().rows() as f64 * self.cell_height;
        let outside = if y < 0.0 {
            y
        } else if y > height {
            y - height
        } else {
            return 0;
        };
        let share = outside.clamp(-DRAG_SCROLL_REACH, DRAG_SCROLL_REACH) / DRAG_SCROLL_REACH;
        (share.signum() + round(share * (DRAG_SCROLL_LINES - 1.0))) as i32
    }

    pub(super) fn scroll_with_drag(&mut self) {
        if self.drag_scroll == 0 || !self.selection.is_dragging() {
            return;
        }
        self.scroll_lines(self.drag_scroll);
        self.selection
            .follow_scroll(self.terminal.content(), self.drag_scroll);
        self.redraw_marks();
    }

    /// A button went up. `is_inside` is false when that was outside the terminal.
    pub fn mouse_up(&mut self, event: &MouseEvent, is_inside: bool) {
        if is_inside {
            self.open_link_at(event.x, event.y);
        }
        if self.is_selecting {
            self.finish_selecting(event);
        }
        if self.reports_up {
            self.report_mouse(event, MouseAction::Up);
            if event.buttons == 0 {
                self.reports_up = false;
                self.reports_drag = false;
            }
        }
    }

    fn finish_selecting(&mut self, event: &MouseEvent) {
        self.stop_selecting();
        let is_click = event.held.alt && event.time - self.pressed_at < QUICK_CLICK;
        if !is_click || self.selected_text().encode_utf16().count() > 1 {
            self.tell_selection();
            return;
        }
        let buffer = self.content().buffer();
        if buffer.base == buffer.display_top {
            let cell = self.cell_at(event.x, event.y, false);
            let target = Point {
                x: cell.x - 1,
                y: cell.y - 1,
            };
            let keys = move_cursor::keys_to(self.content(), target);
            self.send(keys);
        }
    }

    /// The browser is about to open its menu, which acts on the text box.
    pub fn open_menu(&mut self, event: &MouseEvent) {
        self.place_text_box(event.x, event.y);
        if self.platform == Platform::Mac {
            let at = self.selection_cell_at(event);
            if !self.selection.contains(self.terminal.content(), at) {
                self.select_word(at, false);
                self.redraw_marks();
                self.tell_selection();
            }
        }
        self.effects
            .extend([Effect::SetText(self.selected_text()), Effect::SelectText]);
    }

    /// Puts the text box under the mouse. On Linux a middle click pastes into what is there.
    pub fn place_text_box(&mut self, x: f64, y: f64) {
        self.effects.extend([
            Effect::PlaceTextBox {
                left: x - TEXT_BOX_REACH,
                top: y - TEXT_BOX_REACH,
            },
            Effect::Focus,
        ]);
    }

    /// The mouse came onto the terminal.
    pub fn mouse_enter(&mut self) {
        self.bar.is_mouse_over = true;
        self.reveal_bar();
    }

    /// The mouse left the text, maybe for the scrollbar over it.
    pub fn leave_text(&mut self) {
        self.hover.is_inside = false;
        self.leave_link(None);
    }

    /// The mouse left the terminal, the scrollbar included.
    pub fn mouse_leave(&mut self) {
        self.leave_text();
        self.bar.is_mouse_over = false;
        self.hide_bar();
    }

    // The wheel and touch

    fn arrow_key(&self, is_up: bool) -> String {
        let start = if self.content().modes().application_cursor_keys {
            'O'
        } else {
            '['
        };
        format!("\x1b{start}{}", if is_up { 'A' } else { 'B' })
    }

    /// The wheel turned at a place on the terminal.
    pub fn wheel(&mut self, wheel: &Wheel, x: f64, y: f64, held: Held) -> Outcome {
        let is_up = wheel.delta < 0.0;
        if self.content().mouse().0.wants_wheel() {
            if self.wheel.take(wheel, held, self.cell_height) {
                let action = if is_up {
                    MouseAction::Up
                } else {
                    MouseAction::Down
                };
                self.report(x, y, Button::Wheel, action, held);
            }
            return Outcome::TAKEN;
        }
        if self.scroll_with_wheel(wheel, held) {
            return Outcome::TAKEN;
        }
        if self.content().buffer().has_scrollback() || wheel.delta == 0.0 {
            return Outcome::LEFT;
        }
        // A screen with no history: the program scrolls it, and the wheel is its arrow keys.
        if self.wheel.take(wheel, held, self.cell_height) {
            let key = self.arrow_key(is_up);
            self.send(key);
        }
        Outcome::TAKEN
    }

    fn scroll_with_wheel(&mut self, wheel: &Wheel, held: Held) -> bool {
        // Only the larger of the two directions counts, and there is nothing to scroll sideways.
        let is_sideways = (held.shift && self.platform != Platform::Mac)
            || wheel.sideways.abs() > wheel.notches.abs();
        if is_sideways || wheel.notches == 0.0 {
            return false;
        }
        let speed = if held.alt { FAST_SCROLL } else { 1.0 };
        let pixels = NOTCH_PIXELS * wheel.notches / NOTCH * speed;
        let whole = if pixels < 0.0 {
            pixels.floor()
        } else {
            pixels.ceil()
        };
        let before = self.position.top;
        let next = self.position.moved(before - whole).top;
        if next == before {
            return false;
        }
        self.move_to(next);
        true
    }

    /// Fingers went down together. `time` is in milliseconds, and the same clock for every call.
    pub fn touch_start(&mut self, touches: &[Touch], time: f64, is_on_text: bool) -> Outcome {
        self.touches.stop_glide();
        for touch in touches {
            self.touches.start(*touch, time, is_on_text);
        }
        if !is_on_text || touches.is_empty() {
            return Outcome::LEFT;
        }
        self.touch = 0.0;
        Outcome::TAKEN
    }

    pub fn touch_move(&mut self, touches: &[Touch], time: f64) -> Outcome {
        let mut outcome = Outcome::LEFT;
        for touch in touches {
            if let Some(distance) = self.touches.follow(*touch, time) {
                self.scroll_by_touch(distance, Some((touch.x, touch.y)));
                outcome = Outcome::TAKEN;
            }
        }
        outcome
    }

    /// Fingers went up together. After a flick the content glides on.
    pub fn touch_end(&mut self, ids: &[i32], time: f64) -> Outcome {
        let was_on_text = self.touches.end(ids, time);
        if self.touches.is_gliding() {
            self.effects.push(Effect::Glide);
        }
        if was_on_text {
            Outcome::TAKEN
        } else {
            Outcome::LEFT
        }
    }

    /// Moves the content on after a flick.
    pub fn glide(&mut self, time: f64) {
        if let Some(distance) = self.touches.glide(time) {
            self.scroll_by_touch(distance, None);
            if self.touches.is_gliding() {
                self.effects.push(Effect::Glide);
            }
        }
    }

    /// `at` is none in a glide. A program that reads the wheel then hears nothing, as in xterm.
    fn scroll_by_touch(&mut self, distance: f64, at: Option<(f64, f64)>) {
        let is_wheel = self.content().mouse().0.wants_wheel();
        if !is_wheel && self.content().buffer().has_scrollback() {
            self.move_to(self.position.top - distance);
            return;
        }
        if self.cell_height <= 0.0 {
            return;
        }
        self.touch -= distance;
        let lines = (self.touch / self.cell_height).trunc();
        self.touch -= lines * self.cell_height;
        let is_up = lines < 0.0;
        for _ in 0..lines.abs() as u32 {
            if !is_wheel {
                let key = self.arrow_key(is_up);
                self.send(key);
            } else if let Some((x, y)) = at {
                let action = if is_up {
                    MouseAction::Up
                } else {
                    MouseAction::Down
                };
                self.report(x, y, Button::Wheel, action, Held::default());
            }
        }
    }

    // The scrollbar

    /// A press on the scrollbar, in pixels from its top left corner.
    pub fn press_bar(&mut self, x: f64, y: f64, button: i16) -> Outcome {
        if let Some(top) = self.bar.jump_to(y) {
            self.move_to(top);
        }
        if button != LEFT {
            return Outcome::LEFT;
        }
        self.bar.start_drag(x, y);
        self.reveal_bar();
        Outcome {
            prevent: true,
            stop: false,
        }
    }

    pub fn drag_bar(&mut self, x: f64, y: f64) -> Outcome {
        let to = self.bar.drag_to(x, y, self.platform == Platform::Windows);
        if let Some(top) = to {
            self.move_to(top);
        }
        Outcome {
            prevent: to.is_some(),
            stop: false,
        }
    }

    pub fn release_bar(&mut self) {
        if self.bar.is_dragged() {
            self.bar.end_drag();
            self.hide_bar();
        }
    }

    /// Whether the slider is held, for its color.
    #[must_use]
    pub const fn is_bar_dragged(&self) -> bool {
        self.bar.is_dragged()
    }
}
