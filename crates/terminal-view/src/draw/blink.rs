//! When a blinking cursor is there and when not.
//!
//! Follows `CursorBlinkStateManager.ts` of xterm.js's WebGL addon.
//! Copyright (c) 2017 The xterm.js authors. MIT License.

const INTERVAL: f64 = 600.0;
/// After this long without the cursor moving or a click, the blinking stops.
pub const IDLE: u32 = 5 * 60 * 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The cursor stays.
    Still,
    /// It is there, and goes at the next step.
    First,
    Blinking,
}

/// What the page has to do. Times are in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Step {
    /// Call [`Blink::step`] after this long, in place of a call that still waits.
    pub wait: Option<f64>,
    /// Call [`Blink::stop`] after [`IDLE`], in place of a call that still waits.
    pub counts_idle: bool,
    /// Draw the cursor's row.
    pub draws: bool,
}

#[derive(Debug)]
pub struct Blink {
    phase: Phase,
    is_on: bool,
    is_idle: bool,
    /// When the cursor last moved, if that was after the last step.
    moved_at: Option<f64>,
}

impl Default for Blink {
    fn default() -> Self {
        Self {
            phase: Phase::Still,
            is_on: true,
            is_idle: false,
            moved_at: None,
        }
    }
}

impl Blink {
    /// Whether the cursor is there now.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.is_on
    }

    /// The terminal has the keyboard, so the blinking starts.
    pub const fn start(&mut self) -> Step {
        *self = Self {
            phase: Phase::First,
            is_on: true,
            is_idle: false,
            moved_at: None,
        };
        Step {
            wait: Some(INTERVAL),
            counts_idle: true,
            draws: true,
        }
    }

    /// The keyboard went elsewhere, or the cursor should not blink. It stays where it is.
    pub const fn pause(&mut self) {
        self.phase = Phase::Still;
        self.is_on = true;
        self.is_idle = false;
    }

    /// The cursor moved, or someone clicked: it is there at once, and a full interval from now.
    ///
    /// As in xterm, a cursor that stopped because nothing happened does not start again here. It does
    /// when the terminal gets the keyboard the next time.
    pub fn restart(&mut self, now: f64) -> Step {
        let counts_idle = std::mem::take(&mut self.is_idle);
        if self.phase == Phase::Still {
            return Step {
                counts_idle,
                ..Step::default()
            };
        }
        self.moved_at = Some(now);
        self.is_on = true;
        Step {
            wait: None,
            counts_idle,
            draws: true,
        }
    }

    pub fn step(&mut self, now: f64) -> Step {
        if self.phase == Phase::Still {
            return Step::default();
        }
        let left = self.moved_at.take().map(|moved| INTERVAL - (now - moved));
        if let Some(left) = left
            && (left > 0.0 || self.phase == Phase::Blinking)
        {
            self.phase = Phase::First;
            return Step {
                wait: Some(left.max(0.0)),
                ..Step::default()
            };
        }
        self.is_on = self.phase == Phase::Blinking && !self.is_on;
        self.phase = Phase::Blinking;
        Step {
            wait: Some(INTERVAL),
            counts_idle: false,
            draws: true,
        }
    }

    /// Nothing happened for a long time.
    pub const fn stop(&mut self) {
        self.phase = Phase::Still;
        self.is_on = true;
        self.is_idle = true;
    }
}
