//! Asking the core, with the answer still heard when the screen that asked is gone.

use std::future::Future;
use std::rc::Rc;

use dioxus::core::{Runtime, spawn_forever};
use dioxus::prelude::*;
use kangentic_core_link::Request;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_ui_common::outside::Outside;
use kangentic_ui_kit::link::Core;
use kangentic_ui_stores_board::screen::{EndOfLife, Life, caught};
use kangentic_ui_stores_board::{Running, start};

/// Runs `work` up to its first wait at once, and the rest whatever becomes of the component: an `async`
/// function of the original. It asks a [`Life`] before it shows anything.
pub fn go_on<T: 'static>(work: impl Future<Output = T> + 'static) -> Running<T> {
    let spawn = |rest| {
        spawn_forever(rest);
    };
    start(spawn, work)
}

/// The answer, or the error the original catches.
///
/// # Errors
/// When the core refused, or did not answer.
pub async fn ask<Message: Request>(
    core: &Core,
    message: Message,
) -> Result<Message::Answer, CaughtError> {
    core.request(&message).await.map_err(caught)
}

/// Asks at once and shows nothing. A failure is only reported.
pub fn ask_or_report<Message: Request<Answer = ()>>(
    core: &Core,
    outside: &Rc<dyn Outside>,
    message: Message,
    area: &'static str,
    operation: &'static str,
) {
    let (core, outside) = (core.clone(), Rc::clone(outside));
    drop(go_on(async move {
        if let Err(error) = ask(&core, message).await {
            outside.report_renderer_failure(area, operation, &error);
        }
    }));
}

/// Whether the component is still there: `mountedRef` of the original.
pub fn use_life() -> Life {
    let (life, _) = use_hook(|| {
        let life = Life::default();
        let end: Rc<EndOfLife> = Rc::new(life.clone().end_on_drop());
        (life, end)
    });
    life
}

/// `setState` of the original: it does nothing once the component is gone, where `Signal::set` panics.
pub trait Show<T> {
    fn show(self, value: T);
}

impl<T: 'static> Show<T> for Signal<T> {
    fn show(self, value: T) {
        if let Ok(mut shown) = self.try_write_unchecked() {
            *shown = value;
        }
    }
}

/// A handler that work can still call when the component is gone, as a closure of the original can. It keeps what
/// the first drawing gave it, for as long as the page stands, so give it stores and nothing of the component.
pub fn use_lasting_callback<Args: 'static, Answer: 'static>(
    handler: impl FnMut(Args) -> Answer + 'static,
) -> Callback<Args, Answer> {
    use_hook(|| Runtime::current().in_scope(ScopeId::ROOT, || Callback::new(handler)))
}

/// The screen a dialog was opened from, for a dialog that tells it something after it has closed itself. The
/// screen provides it with `use_context_provider`. Its handlers have to come from `use_callback`, because one
/// written in `rsx!` goes with the dialog.
#[derive(Clone)]
pub struct Host(pub Life);
