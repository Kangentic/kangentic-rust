//! Decides which presses on a terminal link open it, and keeps that click from the program in the terminal.
//!
//! A program that opens links itself sees the same press, so one of the two sides has to give way, and this
//! one decides at the press. While a press is claimed the terminal holds back its press and release reports.
//!
//! - A drag still selects: a plain press is let go once the pointer moves a few pixels, and the terminal
//!   then sends the report it held.
//! - A click that only brings the terminal forward opens nothing: a plain press counts only on a terminal
//!   that held the keyboard already.
//!
//! The caller passes the page's events on. It listens in the capture phase, so that a press arrives before
//! the terminal reports it or takes the focus: `mousedown` on the terminal's element, and `mousemove` and
//! `mouseup` on the window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::LazyLock;

use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use regex::Regex;

use super::link_tip::{LinkHover, LinkTip, TerminalLinkKind};
use crate::js::pattern;
use crate::links::link_open::{is_link_open_gesture, is_plain_click};
use crate::page::Timers;

/// Whether a press on a link of this kind is one that opens it.
pub type LinkOpenPredicate = Box<dyn Fn(&ClickModifiers, TerminalLinkKind) -> bool>;

/// A plain press that moves further than this is a drag, not a click.
pub const LINK_CLICK_DRAG_THRESHOLD_PX: f64 = 4.0;

/// A complete SGR mouse report: `CSI < button ; x ; y` and `M` (press) or `m` (release).
static SGR_MOUSE_REPORT: LazyLock<Regex> =
    LazyLock::new(|| pattern("^\x1b\\[<([0-9]+);[0-9]+;[0-9]+[Mm]$"));
/// A report's button code has this bit for motion.
const MOUSE_MOTION_BIT: u16 = 32;
/// And this one for the wheel.
const MOUSE_WHEEL_BIT: u16 = 64;
/// Real button codes stay below 256.
const MAX_BUTTON_CODE: u16 = 255;

/// Whether `data` is exactly one mouse report of a press or a release, which a click on a link holds back.
///
/// It leans toward holding. Any SGR release counts, since a dropped one would leave a button stuck, and so
/// does a code past 255, which no real mouse gives.
#[must_use]
pub fn is_button_report(data: &str) -> bool {
    let button_code = if let Some(report) = SGR_MOUSE_REPORT.captures(data) {
        if data.ends_with('m') {
            return true;
        }
        // Digits only, so a code that does not fit is one past 255.
        report[1].parse().unwrap_or(u16::MAX)
    } else {
        // The older form: `CSI M` and three characters, each a value plus 32.
        let Some(values) = data.strip_prefix("\x1b[M") else {
            return false;
        };
        let values: Vec<u16> = values.encode_utf16().collect();
        let [button, _, _] = values[..] else {
            return false;
        };
        match button.checked_sub(32) {
            Some(code) => code,
            // JavaScript reads the bits of a negative number, which are all set above it.
            None => return is_wheel_as_motion(i32::from(button) - 32),
        }
    };
    button_code > MAX_BUTTON_CODE || is_wheel_as_motion(i32::from(button_code))
}

/// Neither a wheel tick nor a motion, or a code that says both, which none of them is.
fn is_wheel_as_motion(button_code: i32) -> bool {
    let has = |bit: u16| button_code & i32::from(bit) != 0;
    has(MOUSE_WHEEL_BIT) == has(MOUSE_MOTION_BIT)
}

/// What a terminal holds back after one more button report arrives during a click on a link. `held` is what
/// it held so far.
///
/// An SGR release says so and holds nothing. The older form does not say, so the report after a held press
/// is its release.
#[must_use]
pub fn held_press_after_report<'report>(
    report: &'report str,
    held: Option<&str>,
) -> Option<&'report str> {
    let is_sgr_release = report.starts_with("\x1b[<") && report.ends_with('m');
    (!is_sgr_release && held.is_none()).then_some(report)
}

/// A press on the terminal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinkPress {
    /// 0 is the left button, as in the page's event.
    pub button: i16,
    pub modifiers: ClickModifiers,
    pub client_x: f64,
    pub client_y: f64,
    /// Whether the focus was in the terminal's element before the press.
    pub held_keyboard: bool,
}

/// A claimed plain press that is still down.
#[derive(Clone, Copy)]
struct PlainPress {
    x: f64,
    y: f64,
    dragged: bool,
}

/// One for each terminal.
pub struct TerminalLinkGesture {
    timers: Rc<dyn Timers>,
    opens_link: Option<LinkOpenPredicate>,
    is_mac: bool,
    is_hovering: Cell<bool>,
    hovered_kind: Cell<Option<TerminalLinkKind>>,
    is_clicking: Cell<bool>,
    plain_press: Cell<Option<PlainPress>>,
    awaits_release: Cell<bool>,
    tip: RefCell<Option<Rc<dyn LinkTip>>>,
    claim_released: RefCell<Option<Rc<dyn Fn()>>>,
}

impl TerminalLinkGesture {
    /// `opens_link` says which presses on a link of a known kind claim the click. Without it, and for a hover
    /// that names no kind, that is Ctrl or Cmd.
    pub fn new(
        timers: Rc<dyn Timers>,
        is_mac: bool,
        opens_link: Option<LinkOpenPredicate>,
    ) -> Rc<Self> {
        Rc::new(Self {
            timers,
            opens_link,
            is_mac,
            is_hovering: Cell::default(),
            hovered_kind: Cell::default(),
            is_clicking: Cell::default(),
            plain_press: Cell::default(),
            awaits_release: Cell::default(),
            tip: RefCell::default(),
            claim_released: RefCell::default(),
        })
    }

    /// Shows `tip` for each link the pointer is on.
    pub fn set_tip(&self, tip: Rc<dyn LinkTip>) {
        *self.tip.borrow_mut() = Some(tip);
    }

    /// The pointer is on a link. `hover` says where the link is, for its tip.
    pub fn note_link_hover(&self, hover: Option<LinkHover>) {
        self.is_hovering.set(true);
        self.hovered_kind
            .set(hover.as_ref().map(|hover| hover.kind));
        let tip = self.tip.borrow().clone();
        if let (Some(hover), Some(tip)) = (hover, tip) {
            tip.show(hover);
        }
    }

    pub fn note_link_leave(&self) {
        self.is_hovering.set(false);
        self.hovered_kind.set(None);
        let tip = self.tip.borrow().clone();
        if let Some(tip) = tip {
            tip.leave();
        }
    }

    /// `mousedown` on the terminal. Every press answers afresh, so a release that never came holds nothing.
    pub fn pressed(&self, press: &LinkPress) {
        self.plain_press.set(None);
        let opens = match (self.hovered_kind.get(), &self.opens_link) {
            (Some(kind), Some(opens_link)) => opens_link(&press.modifiers, kind),
            _ => is_link_open_gesture(&press.modifiers, self.is_mac),
        };
        let is_plain = is_plain_click(&press.modifiers);
        let claims = self.is_hovering.get()
            && press.button == 0
            && opens
            && (!is_plain || press.held_keyboard);
        self.is_clicking.set(claims);
        if !claims {
            return;
        }
        if is_plain {
            self.plain_press.set(Some(PlainPress {
                x: press.client_x,
                y: press.client_y,
                dragged: false,
            }));
        }
        self.awaits_release.set(true);
    }

    /// `mousemove` anywhere in the window. A press that turns into a drag is the program's after all.
    pub fn pointer_moved(&self, client_x: f64, client_y: f64) {
        let Some(press) = self.plain_press.get().filter(|press| !press.dragged) else {
            return;
        };
        if !self.awaits_release.get()
            || (client_x - press.x).hypot(client_y - press.y) <= LINK_CLICK_DRAG_THRESHOLD_PX
        {
            return;
        }
        self.plain_press.set(Some(PlainPress {
            dragged: true,
            ..press
        }));
        self.is_clicking.set(false);
        let claim_released = self.claim_released.borrow().clone();
        if let Some(claim_released) = claim_released {
            claim_released();
        }
    }

    /// `mouseup` anywhere in the window.
    ///
    /// The press is over on the next turn of the event loop, so that the terminal's own report of this
    /// release still reads as part of the click, and the link's release still reads its press.
    pub fn released(self: &Rc<Self>) {
        if !self.awaits_release.replace(false) {
            return;
        }
        let gesture = Rc::clone(self);
        let end = move || {
            gesture.is_clicking.set(false);
            gesture.plain_press.set(None);
        };
        self.timers.set_timeout(0.0, Box::new(end));
    }

    /// True from a press that opens a link until that press is released, or until it turns into a drag.
    #[must_use]
    pub fn is_clicking_link(&self) -> bool {
        self.is_clicking.get()
    }

    /// Whether the release of the press that is down may open the link: always with Ctrl or Cmd, and a plain
    /// one when its press was claimed and is no drag.
    #[must_use]
    pub fn opens_on_release(&self, click: &ClickModifiers) -> bool {
        is_link_open_gesture(click, self.is_mac)
            || self.plain_press.get().is_some_and(|press| !press.dragged)
    }

    /// Called when a claimed plain press turns into a drag, so the terminal can send the report it held. A
    /// later listener takes the place of this one.
    pub fn on_claim_released(&self, listener: impl Fn() + 'static) {
        *self.claim_released.borrow_mut() = Some(Rc::new(listener));
    }
}
