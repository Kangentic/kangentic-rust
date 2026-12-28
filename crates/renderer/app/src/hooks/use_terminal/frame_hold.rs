//! A new size while the layout moves: the terminal keeps its old frame until the program has painted one of
//! the new size, so the user never sees lines wrapped for a moment.
//!
//! The pane sends the size, keeps the output back, and shows the frame it has at the bottom of the pane. A
//! pane that grew hides its cells instead, as the old frame does not fill it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{Either, select, try_join};
use kangentic_shared_content::error_reporting::handled_error_copy::HandledErrorContexts;
use kangentic_shared_types::SessionResizeResult;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::terminal_layout_transition::{HiddenFrameCount, next_frame};
use serde_json::json;

use super::TerminalPane;
use super::page_terminal::PageTerminal;
use super::pty_echo::TerminalGrid;

/// How long the program gets to paint.
const FRAME_HOLD_CAP_MS: f64 = 1000.0;
/// How long the terminal gets to take in what was kept back.
const FRAME_HOLD_DRAW_MAX_MS: f64 = 100.0;
/// A hold that is still there after this long is given up.
const FRAME_HOLD_WATCHDOG_MS: f64 = FRAME_HOLD_CAP_MS + 1000.0;
/// How long the cells of a pane that grew take to come up.
const GROW_FADE_IN_MS: f64 = 80.0;
/// Marks a pane that holds its frame: `TERMINAL_FRAME_HOLD_ATTRIBUTE`.
pub const TERMINAL_FRAME_HOLD_ATTRIBUTE: &str = "data-terminal-frame-hold";

type Answer = Option<SessionResizeResult>;

#[derive(Clone)]
struct FrameHold {
    /// The terminal's size as the hold began.
    base: TerminalGrid,
    /// The size it is to have.
    target: TerminalGrid,
    /// The size the program was asked to take last.
    sent: Option<TerminalGrid>,
    send_sequence: u32,
    /// The answer to that number, which came while the pane had another target.
    answered: Option<(u32, Answer)>,
}

#[derive(Default)]
pub(super) struct HoldState {
    hold: RefCell<Option<FrameHold>>,
    /// Whether output waits.
    pub(super) keeps_output: Cell<bool>,
    /// Whether the terminal takes a size that the program has already.
    pub(super) skips_resize_send: Cell<bool>,
    send: RefCell<Option<Subscription>>,
    watchdog: RefCell<Option<Subscription>>,
}

impl HoldState {
    fn cancel_timers(&self) {
        drop((self.send.take(), self.watchdog.take()));
    }

    /// Ends a hold with its pane.
    pub(super) fn forget(&self) {
        self.cancel_timers();
        self.hold.take();
        self.keeps_output.set(false);
    }

    fn get(&self) -> Option<FrameHold> {
        self.hold.borrow().clone()
    }

    /// Whether the size with this number is still the one the pane wants.
    fn is_current(&self, send_sequence: u32) -> bool {
        self.hold.borrow().as_ref().is_some_and(|hold| {
            hold.send_sequence == send_sequence && hold.sent == Some(hold.target)
        })
    }

    /// Keeps an answer for a pane that comes back to the size it was about.
    fn keep_answer(&self, send_sequence: u32, answer: Answer) {
        if let Some(hold) = &mut *self.hold.borrow_mut()
            && hold.send_sequence == send_sequence
        {
            hold.answered = Some((send_sequence, answer));
        }
    }
}

impl TerminalPane {
    pub(super) fn is_frame_held(&self) -> bool {
        self.hold.hold.borrow().is_some()
    }

    pub(super) fn held_frame_target(&self) -> Option<TerminalGrid> {
        self.hold.hold.borrow().as_ref().map(|hold| hold.target)
    }

    pub(super) fn can_hold_frame(&self, terminal: &dyn PageTerminal) -> bool {
        self.session_id().is_some_and(|session_id| {
            self.repaint_wait().is_some()
                && !self.replay.is_pending.get()
                && !self.is_suppressed.get()
                && terminal.is_shown()
                && !self.page.parked.is_parked(&session_id)
        })
    }

    /// Gives the hold up. The caller fits the terminal.
    pub(super) fn drop_frame_hold(&self, reason: &str) {
        if !self.is_frame_held() {
            return;
        }
        self.hold.cancel_timers();
        self.hold.hold.take();
        if let Some(terminal) = self.terminal() {
            terminal.set_clipped(false);
            terminal.set_screen_transform("");
            terminal.set_screen_hidden(false);
            terminal.mark_frame_hold(false);
        }
        self.hold.keeps_output.set(false);
        self.resume_output();
        self.trace("frame-hold-dropped", || json!({ "reason": reason }));
    }

    /// Aims at a new size, in a new hold or in the one there is.
    pub(super) fn hold_frame(self: &Rc<Self>, terminal: &dyn PageTerminal, target: TerminalGrid) {
        let hold = match self.hold.get() {
            Some(hold) => FrameHold { target, ..hold },
            None => FrameHold {
                base: terminal.grid(),
                target,
                sent: None,
                send_sequence: 0,
                answered: None,
            },
        };
        let base = hold.base;
        self.hold.hold.replace(Some(hold));
        self.hold.keeps_output.set(true);
        terminal.set_clipped(true);
        let fills = target.cols <= base.cols && target.rows <= base.rows;
        let cell = terminal.measure().measure_cell();
        let cell_height = cell.map_or(0.0, |cell| cell.height);
        terminal.set_screen_hidden(!fills);
        if fills && cell_height > 0.0 {
            // The last lines are the ones to see.
            let shift = (f64::from(target.rows) - f64::from(base.rows)) * cell_height;
            terminal.set_screen_transform(&format!("translateY({shift}px)"));
        } else {
            terminal.set_screen_transform("");
        }
        terminal.mark_frame_hold(true);
        self.trace("frame-hold", || {
            json!({ "fromCols": base.cols, "fromRows": base.rows, "cols": target.cols, "rows": target.rows })
        });
        self.hold.cancel_timers();
        // A pane that changes many times in a frame sends the last size only.
        let pane = Rc::downgrade(self);
        let send = self.frame.next_frame(move || {
            let Some(pane) = pane.upgrade() else {
                return;
            };
            let send = pane.later(0.0, |pane| {
                pane.hold.send.take();
                pane.send_held_grid();
            });
            pane.hold.send.replace(Some(send));
        });
        self.hold.send.replace(Some(send));
        let watchdog = self.later(FRAME_HOLD_WATCHDOG_MS, |pane| {
            pane.hold.watchdog.take();
            if pane.is_frame_held() {
                pane.drop_frame_hold("watchdog");
                // Whether it fits is nothing to act on here, as in the original.
                let _ = pane.fit_terminal("frame-hold-recover", false);
            }
        });
        self.hold.watchdog.replace(Some(watchdog));
    }

    /// Asks for the size the pane aims at, and ends the hold once the program has painted at it.
    fn send_held_grid(self: &Rc<Self>) {
        let (Some(hold), Some(session_id)) = (self.hold.get(), self.session_id()) else {
            return;
        };
        let target = hold.target;
        if target == hold.sent.unwrap_or(hold.base) {
            // The pane came back to where it was.
            if hold.sent.is_none() {
                self.drop_frame_hold("unchanged");
            } else if let Some((sequence, answer)) = hold.answered
                && sequence == hold.send_sequence
            {
                drop(self.start(Rc::clone(self).finish_frame_hold(sequence, answer)));
            }
            return;
        }
        let send_sequence = hold.send_sequence + 1;
        self.hold.hold.replace(Some(FrameHold {
            sent: Some(target),
            send_sequence,
            answered: None,
            ..hold
        }));
        let repainted = self.repaint_wait().map(|wait| wait.begin());
        let answered = self.request_grid(&session_id, target, "frame-hold");
        let pane = Rc::clone(self);
        let painted = self.start(async move {
            let repainted = async move {
                if let Some(repainted) = repainted {
                    repainted.await;
                }
                Ok(())
            };
            match try_join(answered, Box::pin(repainted)).await {
                Ok((answer, ())) => Some(answer),
                Err(error) => {
                    let contexts = HandledErrorContexts::default();
                    let failures = &pane.page.failures;
                    failures.report_renderer_failure(
                        "terminal",
                        "frame_hold_answer",
                        &error,
                        contexts,
                    );
                    None
                }
            }
        });
        let (pane, capped) = (Rc::clone(self), self.sleep(FRAME_HOLD_CAP_MS));
        drop(self.start(async move {
            let answer = match select(painted, capped).await {
                Either::Left((answer, _)) => answer,
                Either::Right(_) => None,
            };
            pane.finish_frame_hold(send_sequence, answer).await;
        }));
    }

    /// Ends the hold: the terminal takes the size, then what was kept back, and shows itself again.
    ///
    /// The original also reports an error thrown here or while the size is sent (`frame_hold_end`,
    /// `frame_hold_send`) and fits the terminal. Nothing here can throw.
    async fn finish_frame_hold(self: Rc<Self>, send_sequence: u32, answer: Answer) {
        let Some(terminal) = self.terminal() else {
            return;
        };
        if !self.hold.is_current(send_sequence) {
            self.hold.keep_answer(send_sequence, answer);
            return;
        }
        // What the program painted last may still be on its way through the terminal.
        if self.next_frame_drawn().await.is_some() {
            self.sleep(0.0).await;
        }
        let Some(hold) = self
            .hold
            .get()
            .filter(|_| self.hold.is_current(send_sequence))
        else {
            self.hold.keep_answer(send_sequence, answer);
            return;
        };
        let grew = terminal.is_screen_hidden();
        let is_accepted = answer
            .as_ref()
            .is_none_or(|answer| answer.refused != Some(true) && answer.held.is_none());
        self.trace(
            "frame-hold-finish-start",
            || json!({ "accepted": is_accepted }),
        );
        terminal.set_screen_hidden(true);
        let hidden_frames = self
            .page
            .is_dev
            .then(|| HiddenFrameCount::start(&self.frame.frames));
        terminal.set_clipped(false);
        terminal.set_screen_transform("");
        self.hold.hold.take();
        let was_at_bottom = self.is_at_bottom.get();
        if is_accepted && hold.target != terminal.grid() {
            self.hold.skips_resize_send.set(true);
            terminal.resize(hold.target);
            self.hold.skips_resize_send.set(false);
            self.keep_natural_cell(&*terminal);
        }
        if was_at_bottom {
            terminal.scroll_to_bottom();
        }
        self.hold.keeps_output.set(false);
        self.resume_output();
        let settled = self.output_settled();
        select(settled, self.sleep(FRAME_HOLD_DRAW_MAX_MS)).await;
        let shown_at = self.next_frame_drawn().await;
        let frames_hidden = hidden_frames.map_or(0, |frames| frames.finish(shown_at));
        // Another hold can have begun meanwhile, and that one hides or shows the cells now.
        if !self.is_frame_held() {
            terminal.set_screen_hidden(false);
            if grew {
                terminal.fade_in(GROW_FADE_IN_MS);
            }
            terminal.mark_frame_hold(false);
        }
        self.trace(
            "frame-hold-finished",
            || json!({ "accepted": is_accepted, "grew": grew, "framesHidden": frames_hidden }),
        );
    }

    /// The next frame's time, or `None` when the page draws none for 50 ms.
    fn next_frame_drawn(&self) -> impl Future<Output = Option<f64>> + use<> {
        let (draw, drawn) = oneshot::channel();
        next_frame(&self.frame.timers, &*self.frame.frames, move |at| {
            // Nobody may be waiting any more.
            let _ = draw.send(at);
        });
        drawn.map(Result::unwrap_or_default)
    }
}
