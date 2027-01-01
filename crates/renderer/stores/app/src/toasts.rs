//! The toasts on screen: `toast-store.ts`.

use std::fmt;
use std::rc::Rc;

use kangentic_shared_types::Number;
pub use kangentic_ui_utils_board::open::ToastActionIcon;
use serde::{Serialize, Serializer};

use crate::config::Configs;
use crate::handle::{handle, state};
use crate::ids::IdWindow;
use crate::window::ToastVariant;
use crate::{Rows, Shared};

/// What a click does.
#[derive(Clone)]
pub struct Callback(Rc<dyn Fn()>);

impl Callback {
    #[must_use]
    pub fn new(run: impl Fn() + 'static) -> Self {
        Self(Rc::new(run))
    }

    pub fn run(&self) {
        (self.0)();
    }
}

impl fmt::Debug for Callback {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a function")
    }
}

impl Serialize for Callback {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str("a function")
    }
}

/// The button of a toast.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastAction {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<ToastActionIcon>,
    /// What the button's name does not say, such as that it asks for a password.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tip: Option<String>,
    pub on_click: Callback,
}

/// How long a new toast stays.
#[derive(Debug, Clone)]
pub enum ToastStay {
    /// It closes by itself, after the time in the settings unless it names its own. It has no button, because
    /// one could go away while somebody reaches for it.
    Timed { duration_ms: Option<Number> },
    /// It stays until somebody closes it.
    Persistent {
        action: Option<ToastAction>,
        on_dismiss: Option<Callback>,
    },
}

/// A toast to show: `ToastInput` in the original.
#[derive(Debug, Clone)]
pub struct NewToast {
    pub title: String,
    pub title_tag: Option<String>,
    pub message: String,
    pub variant: ToastVariant,
    pub since: Option<String>,
    pub on_open: Option<Callback>,
    pub reported: bool,
    pub stay: ToastStay,
}

impl NewToast {
    /// A toast that closes by itself.
    #[must_use]
    pub fn timed(variant: ToastVariant, title: String, message: String) -> Self {
        Self {
            title,
            title_tag: None,
            message,
            variant,
            since: None,
            on_open: None,
            reported: false,
            stay: ToastStay::Timed { duration_ms: None },
        }
    }

    /// A toast that stays until somebody closes it.
    #[must_use]
    pub fn persistent(
        variant: ToastVariant,
        title: String,
        message: String,
        action: Option<ToastAction>,
    ) -> Self {
        let on_dismiss = None;
        Self {
            stay: ToastStay::Persistent { action, on_dismiss },
            ..Self::timed(variant, title, message)
        }
    }
}

/// A toast on screen.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Toast {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_tag: Option<String>,
    pub message: String,
    pub variant: ToastVariant,
    pub persistent: bool,
    pub duration_ms: Number,
    /// What was left of the countdown when it last started or stopped.
    pub remaining_ms: Number,
    /// When the countdown started, in milliseconds since 1970. `None` while it is held.
    pub running_since: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ToastAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_open: Option<Callback>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_dismiss: Option<Callback>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reported: bool,
}

impl Toast {
    /// `resolveToast`
    #[must_use]
    pub fn resolve(input: NewToast, id: String, default_duration_ms: Number, now: Number) -> Self {
        let (persistent, duration_ms, action, on_dismiss) = match input.stay {
            ToastStay::Timed { duration_ms } => (
                false,
                duration_ms.unwrap_or(default_duration_ms),
                None,
                None,
            ),
            ToastStay::Persistent { action, on_dismiss } => {
                (true, Number::ZERO, action, on_dismiss)
            }
        };
        Self {
            id,
            title: input.title,
            title_tag: input.title_tag,
            message: input.message,
            variant: input.variant,
            persistent,
            duration_ms,
            remaining_ms: duration_ms,
            running_since: (!persistent).then_some(now),
            action,
            on_open: input.on_open,
            since: input.since,
            on_dismiss,
            reported: input.reported,
        }
    }

    /// `countdownRemaining`: the milliseconds until it closes.
    #[must_use]
    pub fn countdown_remaining(&self, now: Number) -> Number {
        self.running_since.map_or(self.remaining_ms, |since| {
            Number::new((self.remaining_ms - (now - since)).get().max(0.0))
        })
    }
}

/// What changes on a toast that is up. A part that is `None` stays as it is.
#[derive(Debug, Clone, Default)]
pub struct ToastPatch {
    pub title: Option<String>,
    pub message: Option<String>,
    pub variant: Option<ToastVariant>,
    pub since: Option<String>,
    pub action: Option<ToastAction>,
    pub on_open: Option<Callback>,
    pub reported: Option<bool>,
}

/// Drops toasts until `max_count` are left, the oldest first. Those that close by themselves go before those
/// that wait for somebody, and the newest always stays.
fn within_toast_limit(toasts: &mut Rows<Toast>, max_count: Number) {
    let mut excess = Number::from(toasts.len()) - Number::new(max_count.get().max(1.0));
    if excess <= 0.0 {
        return;
    }
    let mut dropped: Vec<Shared<Toast>> = Vec::new();
    let older = toasts.split_last().map_or(&[][..], |(_, older)| older);
    for persistent in [false, true] {
        for toast in older {
            if excess == 0.0 {
                break;
            }
            if toast.persistent == persistent {
                dropped.push(toast.clone());
                excess -= Number::from(1);
            }
        }
    }
    toasts.change(|toasts| toasts.retain(|toast| !dropped.contains(toast)));
}

state! {
    /// The toasts, the oldest first.
    ToastsState,
    /// The parts of [`ToastsState`].
    ToastsField {
        toasts: Rows<Toast> = Toasts "toasts",
    }
}

impl ToastsState {
    pub fn add(&mut self, toast: Toast, max_count: Number) {
        self.toasts.change(|toasts| toasts.push(toast.into()));
        within_toast_limit(&mut self.toasts, max_count);
    }

    /// Changes the toast with this id, when it is there and `change` says that it did.
    fn change_toast(&mut self, id: &str, change: impl FnOnce(&Toast) -> Option<Toast>) {
        let place = self.toasts.iter().position(|toast| toast.id == id);
        if let Some(place) = place
            && let Some(changed) = change(&self.toasts[place])
        {
            self.toasts.change(|toasts| toasts[place] = changed.into());
        }
    }

    pub fn update_toast(&mut self, id: &str, patch: ToastPatch) {
        self.change_toast(id, |toast| {
            let toast = toast.clone();
            Some(Toast {
                title: patch.title.unwrap_or(toast.title),
                message: patch.message.unwrap_or(toast.message),
                variant: patch.variant.unwrap_or(toast.variant),
                since: patch.since.or(toast.since),
                action: patch.action.or(toast.action),
                on_open: patch.on_open.or(toast.on_open),
                reported: patch.reported.unwrap_or(toast.reported),
                ..toast
            })
        });
    }

    pub fn dismiss_toast(&mut self, id: &str) {
        self.toasts
            .change(|toasts| toasts.retain(|toast| toast.id != id));
    }

    /// Stops the countdown while the pointer is over the toast.
    pub fn hold_countdown(&mut self, id: &str, now: Number) {
        self.change_toast(id, |toast| {
            let runs = !toast.persistent && toast.running_since.is_some();
            runs.then(|| Toast {
                remaining_ms: toast.countdown_remaining(now),
                running_since: None,
                ..toast.clone()
            })
        });
    }

    pub fn release_countdown(&mut self, id: &str, now: Number) {
        self.change_toast(id, |toast| {
            let held = !toast.persistent && toast.running_since.is_none();
            held.then(|| Toast {
                running_since: Some(now),
                ..toast.clone()
            })
        });
    }

    #[must_use]
    pub fn is_shown(&self, id: &str) -> bool {
        self.toasts.iter().any(|toast| toast.id == id)
    }
}

handle! {
    /// The toasts, which take how many show and for how long from the settings.
    Toasts: ToastsState, ToastsField, IdWindow, (), Configs
}

impl Toasts {
    /// Shows a toast, and gives back its id.
    pub fn add_toast(&self, input: NewToast) -> String {
        let id = self.window().new_id();
        let settings = self.others().get();
        let settings = &settings.config.notifications.toasts;
        let default_duration_ms = settings.duration_seconds * Number::from(1000);
        let toast = Toast::resolve(
            input,
            id.clone(),
            default_duration_ms,
            Number::from(self.window().now()),
        );
        self.set(|state| state.add(toast, settings.max_count));
        id
    }
}
