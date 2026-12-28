//! The way in and the way out of a dialog, a popover or a panel: `useOverlayPhase`.
//!
//! The original can also skip the way in after a live update of its code. A live update here keeps what is
//! open, so there is no such option.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;

use crate::page::{self, ElementRef, Timeout, WebEvent};

/// How long after it began to close an overlay is gone, when no animation says so.
const EXIT_FALLBACK_MS: i32 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OverlayVariant {
    #[default]
    Dialog,
    Popover,
    Panel,
    CommandBar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayPhaseName {
    Entering,
    Visible,
    Exiting,
}

/// The class of the overlay itself.
#[must_use]
pub const fn content_class(variant: OverlayVariant, phase: OverlayPhaseName) -> &'static str {
    match (phase, variant) {
        (OverlayPhaseName::Visible, _) => "",
        (OverlayPhaseName::Entering, OverlayVariant::Dialog) => "overlay-content-in",
        (OverlayPhaseName::Entering, OverlayVariant::Popover) => "overlay-popover-in",
        (OverlayPhaseName::Entering, OverlayVariant::Panel) => "overlay-panel-in",
        (OverlayPhaseName::Entering, OverlayVariant::CommandBar) => "overlay-command-bar-in",
        (OverlayPhaseName::Exiting, OverlayVariant::Dialog) => "overlay-content-out",
        (OverlayPhaseName::Exiting, OverlayVariant::Popover) => "overlay-popover-out",
        (OverlayPhaseName::Exiting, OverlayVariant::Panel) => "overlay-panel-out",
        (OverlayPhaseName::Exiting, OverlayVariant::CommandBar) => "overlay-command-bar-out",
    }
}

/// The class of what dims the page under it. A popover dims nothing.
#[must_use]
pub const fn backdrop_class(variant: OverlayVariant, phase: OverlayPhaseName) -> &'static str {
    match (variant, phase) {
        (OverlayVariant::Popover, _) | (_, OverlayPhaseName::Visible) => "",
        (_, OverlayPhaseName::Entering) => "overlay-backdrop-in",
        (_, OverlayPhaseName::Exiting) => "overlay-backdrop-out",
    }
}

/// Where an overlay is on its way.
#[derive(Clone, Copy, PartialEq)]
pub struct OverlayPhase {
    variant: OverlayVariant,
    phase: Signal<OverlayPhaseName>,
    is_exit_finished: Signal<bool>,
    onclose: Callback<()>,
}

impl OverlayPhase {
    #[must_use]
    pub fn phase(&self) -> OverlayPhaseName {
        (self.phase)()
    }

    #[must_use]
    pub fn is_exiting(&self) -> bool {
        self.phase() == OverlayPhaseName::Exiting
    }

    /// Starts the way out. `onclose` hears when it has ended.
    pub fn request_close(mut self) {
        if *self.phase.peek() != OverlayPhaseName::Exiting {
            self.phase.set(OverlayPhaseName::Exiting);
        }
    }

    /// Starts over, for an overlay that opens again without leaving the page.
    pub fn reset(mut self) {
        self.is_exit_finished.set(false);
        self.phase.set(OverlayPhaseName::Entering);
    }

    pub fn mark_visible(mut self) {
        self.is_exit_finished.set(false);
        self.phase.set(OverlayPhaseName::Visible);
    }

    #[must_use]
    pub fn backdrop_class(&self) -> &'static str {
        backdrop_class(self.variant, self.phase())
    }

    #[must_use]
    pub fn content_class(&self) -> &'static str {
        content_class(self.variant, self.phase())
    }

    fn finish_exit(mut self) {
        if !*self.is_exit_finished.peek() {
            self.is_exit_finished.set(true);
            self.onclose.call(());
        }
    }

    /// For `onanimationend` of the overlay's own element. The end of an animation inside it says nothing.
    pub fn animation_ended(mut self, event: &AnimationEvent, element: &ElementRef) {
        let target = event.web().and_then(|event| page::target_node(&event));
        if target != element.get().map(Into::into) {
            return;
        }
        let phase = *self.phase.peek();
        match phase {
            OverlayPhaseName::Exiting => self.finish_exit(),
            OverlayPhaseName::Entering => self.phase.set(OverlayPhaseName::Visible),
            OverlayPhaseName::Visible => {}
        }
    }
}

/// `skip_enter` is for an overlay that comes back with its project and was open before.
pub fn use_overlay_phase(
    variant: OverlayVariant,
    skip_enter: bool,
    mut onclose: impl FnMut() + 'static,
) -> OverlayPhase {
    let onclose = use_callback(move |()| onclose());
    let phase = use_signal(|| {
        if skip_enter {
            OverlayPhaseName::Visible
        } else {
            OverlayPhaseName::Entering
        }
    });
    let is_exit_finished = use_signal(|| false);
    let overlay = OverlayPhase {
        variant,
        phase,
        is_exit_finished,
        onclose,
    };
    let fallback = use_hook(|| Rc::new(RefCell::new(None::<Timeout>)));
    use_effect(move || {
        let is_exiting = phase() == OverlayPhaseName::Exiting;
        let timeout =
            is_exiting.then(|| Timeout::new(EXIT_FALLBACK_MS, move || overlay.finish_exit()));
        *fallback.borrow_mut() = timeout.flatten();
    });
    overlay
}
