//! Mouse reports for a program that asked for them, and what a turn of the wheel is worth.
//!
//! Follows `common/services/MouseStateService.ts` and `browser/services/MouseService.ts` of xterm.js.
//! Copyright (c) 2019 The xterm.js authors. MIT License.

use super::Held;
use crate::model::{MouseEncoding, MouseProtocol};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    None,
    Wheel,
}

impl Button {
    /// From `MouseEvent.button`.
    pub(crate) const fn from_number(number: i16) -> Self {
        match number {
            ..=0 => Self::Left,
            1 => Self::Middle,
            2 => Self::Right,
            _ => Self::None,
        }
    }

    /// From `MouseEvent.buttons`, which has a bit for each button held.
    pub(crate) const fn from_held(buttons: u16) -> Self {
        if buttons & 1 != 0 {
            Self::Left
        } else if buttons & 4 != 0 {
            Self::Middle
        } else if buttons & 2 != 0 {
            Self::Right
        } else {
            Self::None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Up,
    Down,
    Move,
}

/// One thing the mouse did, at a cell counted from 1 and a pixel counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub column: i32,
    pub row: i32,
    pub x: i32,
    pub y: i32,
    pub button: Button,
    pub action: MouseAction,
    pub held: Held,
}

impl MouseProtocol {
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(self, Self::None)
    }

    pub(crate) const fn wants_up(self) -> bool {
        matches!(self, Self::Vt200 | Self::Drag | Self::Any)
    }

    pub(crate) const fn wants_wheel(self) -> bool {
        self.wants_up()
    }

    pub(crate) const fn wants_drag(self) -> bool {
        matches!(self, Self::Drag | Self::Any)
    }

    pub(crate) const fn wants_move(self) -> bool {
        matches!(self, Self::Any)
    }

    fn allows(self, report: &Report) -> bool {
        let is_move = report.action == MouseAction::Move;
        match self {
            Self::None => false,
            Self::X10 => report.button != Button::Wheel && report.action == MouseAction::Down,
            Self::Vt200 => !is_move,
            Self::Drag => !is_move || report.button != Button::None,
            Self::Any => true,
        }
    }
}

fn code(report: &Report, is_sgr: bool) -> i32 {
    let held = report.held;
    let modifiers = i32::from(held.shift) * 4 + i32::from(held.alt) * 8 + i32::from(held.ctrl) * 16;
    let button = match report.button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::Wheel => return modifiers | 64 | i32::from(report.action == MouseAction::Down),
    };
    modifiers
        | match report.action {
            MouseAction::Move => button | 32,
            // The old encoding does not say which button went up.
            MouseAction::Up if !is_sgr => 3,
            _ => button,
        }
}

/// A report as the program gets it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Encoded {
    Text(String),
    /// The oldest encoding is bytes, which need not be text.
    Bytes(Vec<u8>),
}

fn encode(report: &Report, encoding: MouseEncoding) -> Option<Encoded> {
    let place = match encoding {
        MouseEncoding::Default => {
            let bytes = [code(report, false), report.column, report.row]
                .map(|value| u8::try_from(value + 32));
            let [Ok(button), Ok(column), Ok(row)] = bytes else {
                // It cannot name a place past 223, so nothing is sent.
                return None;
            };
            return Some(Encoded::Bytes(vec![0x1b, b'[', b'M', button, column, row]));
        }
        MouseEncoding::Sgr => (report.column, report.row),
        MouseEncoding::SgrPixels => (report.x, report.y),
    };
    let is_release = report.action == MouseAction::Up && report.button != Button::Wheel;
    Some(Encoded::Text(format!(
        "\x1b[<{};{};{}{}",
        code(report, true),
        place.0,
        place.1,
        if is_release { 'm' } else { 'M' }
    )))
}

/// The last report, so the same move is not sent twice.
#[derive(Debug, Default)]
pub struct Reporter {
    last: Option<Report>,
}

impl Reporter {
    pub(crate) const fn reset(&mut self) {
        self.last = None;
    }

    /// The bytes for one thing the mouse did, or nothing when the program did not ask for it.
    pub(crate) fn report(
        &mut self,
        mut report: Report,
        protocol: MouseProtocol,
        encoding: MouseEncoding,
    ) -> Option<Encoded> {
        if report.button == Button::None && report.action != MouseAction::Move {
            return None;
        }
        report.held.meta = false;
        report.held.alt_graph = false;
        let is_repeat = report.action == MouseAction::Move
            && self.last.is_some_and(|last| {
                let mut same = last;
                if encoding == MouseEncoding::SgrPixels {
                    (same.column, same.row) = (report.column, report.row);
                } else {
                    (same.x, same.y) = (report.x, report.y);
                }
                same == report
            });
        if is_repeat || !protocol.allows(&report) {
            return None;
        }
        if protocol == MouseProtocol::X10 {
            report.held = Held::default();
        }
        self.last = Some(report);
        encode(&report, encoding)
    }
}

/// How far a wheel or a trackpad turned: `WheelEvent`'s numbers.
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub delta: f64,
    pub unit: WheelUnit,
    /// `wheelDeltaY`, which every browser the app runs in has. Up is positive, and 120 is one notch.
    pub notches: f64,
    /// `wheelDeltaX`, in the same measure.
    pub sideways: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelUnit {
    Pixels,
    Lines,
    Pages,
}

/// Below this many pixels a turn is taken for a trackpad's, which sends many small ones.
const TRACKPAD_PIXELS: f64 = 50.0;
const TRACKPAD_SHARE: f64 = 0.3;
pub(crate) const FAST_SCROLL: f64 = 5.0;

/// Gathers small turns of the wheel into whole lines, for a program that reads the wheel.
#[derive(Debug, Default)]
pub struct WheelLines {
    rest: f64,
}

impl WheelLines {
    pub(crate) const fn reset(&mut self) {
        self.rest = 0.0;
    }

    /// Whether the turn is worth a line yet. A turn with Shift held is sideways and never is.
    pub(crate) fn take(&mut self, wheel: &Wheel, held: Held, line_height: f64) -> bool {
        if wheel.delta == 0.0 || held.shift {
            return false;
        }
        if wheel.unit != WheelUnit::Pixels {
            return true;
        }
        let speed = if held.alt || held.ctrl {
            FAST_SCROLL
        } else {
            1.0
        };
        let mut lines = wheel.delta * speed / line_height;
        if wheel.delta.abs() < TRACKPAD_PIXELS {
            lines *= TRACKPAD_SHARE;
        }
        self.rest += lines;
        let is_line = self.rest.abs() >= 1.0;
        self.rest %= 1.0;
        is_line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_asked_for_nothing_gets_no_report() {
        let press = Report {
            column: 1,
            row: 1,
            x: 4,
            y: 5,
            button: Button::Left,
            action: MouseAction::Down,
            held: Held::default(),
        };
        let mut reporter = Reporter::default();
        let sgr = MouseEncoding::Sgr;
        assert_eq!(reporter.report(press, MouseProtocol::None, sgr), None);
        // It was not kept as the last one either.
        let sent = reporter.report(press, MouseProtocol::Any, sgr);
        assert_eq!(sent, Some(Encoded::Text("\x1b[<0;1;1M".to_owned())));
    }
}
