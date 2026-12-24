//! What is being dictated, and where the text goes: `dictation-store.ts`.
//!
//! Only the state is here. The microphone, the shortcut and the typing are elsewhere, and set the state as
//! they go.

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use kangentic_shared_types::{DictationModelProgress, Number};
use serde::{Deserialize, Serialize, Serializer};

use crate::Shared;
use crate::handle::state;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DictationStatus {
    #[default]
    Idle,
    Recording,
    Finalizing,
    Error,
    /// The chip says why no dictation started.
    Busy,
}

/// Why a dictation did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DictationBusyReason {
    /// A paste into this terminal is still under way.
    TerminalPaste,
    /// Another window dictates.
    OtherWindow,
}

/// What takes the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DictationTargetKind {
    Terminal,
    Input,
}

/// Why the text goes nowhere although a field has the focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DictationRefusal {
    Password,
}

/// Something on screen: a field or a Browser pane. The state keeps it for whoever put it in, and knows only
/// whether two are the same one.
#[derive(Clone)]
pub struct Element(Rc<dyn Any>);

impl Element {
    #[must_use]
    pub fn new(element: impl Any) -> Self {
        Self(Rc::new(element))
    }

    /// The element, or `None` when it is of another kind.
    #[must_use]
    pub fn get<T: Any>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }
}

impl PartialEq for Element {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Element {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("an element")
    }
}

impl Serialize for Element {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("an element")
    }
}

/// A box in a page, in the page's own CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnchorRect {
    pub left: Number,
    pub top: Number,
    pub width: Number,
    pub height: Number,
}

/// A field inside the page of a Browser pane.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GuestAnchor {
    pub webview: Element,
    pub rect: AnchorRect,
}

/// Where a new dictation's text goes.
#[derive(Debug, Clone, Default)]
pub struct DictationTarget {
    pub session_id: Option<String>,
    pub kind: Option<DictationTargetKind>,
    pub element: Option<Element>,
    pub content_editable_element: Option<Element>,
    pub guest_anchor: Option<Shared<GuestAnchor>>,
    pub will_submit: bool,
    pub refusal: Option<DictationRefusal>,
    pub concealed: bool,
}

state! {
    /// The dictation of this window.
    DictationState,
    /// The parts of [`DictationState`].
    DictationField {
        status: DictationStatus = Status "status",
        dictation_session_id: Option<String> = DictationSessionId "dictationSessionId",
        /// The terminal's session, when a terminal takes the text.
        target_session_id: Option<String> = TargetSessionId "targetSessionId",
        target_kind: Option<DictationTargetKind> = TargetKind "targetKind",
        target_element: Option<Element> = TargetElement "targetElement",
        content_editable_element: Option<Element> = ContentEditableElement "contentEditableElement",
        guest_anchor: Option<Shared<GuestAnchor>> = GuestAnchor "guestAnchor",
        /// Whether the text is sent once it is in.
        will_submit: bool = WillSubmit "willSubmit",
        refusal: Option<DictationRefusal> = Refusal "refusal",
        /// What was heard so far.
        partial_text: String = PartialText "partialText",
        final_text: String = FinalText "finalText",
        error: Option<String> = Error "error",
        busy_reason: Option<DictationBusyReason> = BusyReason "busyReason",
        /// How far the download of a model has got.
        model_progress: Option<Shared<DictationModelProgress>> = ModelProgress "modelProgress",
        /// Whether the chip stays hidden, because the key may still turn out to be a short press.
        concealed: bool = Concealed "concealed",
    }
}

impl DictationState {
    /// Starts a dictation. What a download has got to stays.
    pub fn begin_recording(&mut self, dictation_session_id: &str, target: DictationTarget) {
        *self = Self {
            status: DictationStatus::Recording,
            dictation_session_id: Some(dictation_session_id.to_owned()),
            target_session_id: target.session_id,
            target_kind: target.kind,
            target_element: target.element,
            content_editable_element: target.content_editable_element,
            guest_anchor: target.guest_anchor,
            will_submit: target.will_submit,
            refusal: target.refusal,
            concealed: target.concealed,
            model_progress: self.model_progress.take(),
            ..Self::default()
        };
    }

    pub fn reveal(&mut self) {
        self.concealed = false;
    }

    pub fn set_partial(&mut self, text: &str) {
        text.clone_into(&mut self.partial_text);
    }

    pub fn set_finalizing(&mut self) {
        self.status = DictationStatus::Finalizing;
        self.concealed = false;
    }

    pub fn set_error(&mut self, message: &str) {
        self.status = DictationStatus::Error;
        self.error = Some(message.to_owned());
        self.busy_reason = None;
        self.concealed = false;
    }

    fn turn_away(&mut self, reason: DictationBusyReason) {
        self.status = DictationStatus::Busy;
        self.concealed = false;
        self.busy_reason = Some(reason);
        self.error = None;
        self.partial_text.clear();
        self.final_text.clear();
    }

    /// Says that a paste into this terminal is under way. As in the original, the field an earlier dictation
    /// went to stays in the state.
    pub fn set_busy(&mut self, session_id: &str) {
        self.turn_away(DictationBusyReason::TerminalPaste);
        self.target_kind = Some(DictationTargetKind::Terminal);
        self.target_session_id = Some(session_id.to_owned());
    }

    pub fn set_busy_in_other_window(&mut self) {
        self.turn_away(DictationBusyReason::OtherWindow);
        self.target_kind = None;
        self.target_session_id = None;
        self.target_element = None;
        self.content_editable_element = None;
        self.guest_anchor = None;
        self.refusal = None;
    }

    pub fn set_model_progress(&mut self, progress: DictationModelProgress) {
        self.model_progress = Some(progress.into());
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
