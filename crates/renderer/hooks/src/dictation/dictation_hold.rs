//! What a press of the push-to-talk shortcut means, and which pointer event ends a hold.

use kangentic_shared_content::keybindings::registry::is_mouse_combo;
use kangentic_shared_types::DictationHoldEndReason;
use serde::{Deserialize, Serialize};

use kangentic_ui_utils_board::input::keybindings::{
    PointerEventKind, PointerInput, is_mouse_combo_button, matches_mouse_release,
};

/// What dictation is doing when the shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct PressState {
    pub active: bool,
    /// The last utterance is still being worked out.
    pub finalizing: bool,
    /// The key was down already.
    pub repeat: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Press {
    Start,
    /// It records already, so the release was missed. This press ends that hold.
    Finish,
    /// Starting while the last utterance is worked out would lose track of the text it wrote.
    Ignore,
}

#[must_use]
pub fn decide_press(state: PressState) -> Press {
    if state.repeat || state.finalizing {
        Press::Ignore
    } else if state.active {
        Press::Finish
    } else {
        Press::Start
    }
}

/// How a hold ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HoldEnd {
    pub reason: DictationHoldEndReason,
    /// Whether a short hold can still count as the button's own click, such as Back.
    pub may_navigate: bool,
    /// Whether to keep the event from the page. Any event but the button's own has to arrive there.
    pub consume: bool,
}

/// Whether a pointer event during a hold ends it. `None` while it goes on.
#[must_use]
pub fn hold_end_from_pointer(event: &PointerInput, combo: &str) -> Option<HoldEnd> {
    let end = |reason, may_navigate, consume| {
        Some(HoldEnd {
            reason,
            may_navigate,
            consume,
        })
    };
    if !is_mouse_combo(combo) {
        return None;
    }
    if event.kind == PointerEventKind::Cancel {
        let cancelled = end(DictationHoldEndReason::Pointercancel, false, false);
        return cancelled.filter(|_| event.is_mouse);
    }
    if !matches_mouse_release(event, combo) {
        return None;
    }
    if !is_mouse_combo_button(event.button, combo) {
        return end(DictationHoldEndReason::MissedRelease, false, false);
    }
    match event.kind {
        PointerEventKind::Up => end(DictationHoldEndReason::Released, true, true),
        PointerEventKind::Move => end(DictationHoldEndReason::LiftedWithOtherButton, true, false),
        PointerEventKind::Down | PointerEventKind::Cancel => None,
    }
}
