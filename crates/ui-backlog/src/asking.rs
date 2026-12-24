//! Asking the core, with the answer still heard when the screen that asked is gone.

use std::future::Future;
use std::rc::Rc;

use dioxus::core::spawn_forever;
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
pub async fn ask<Message: Request>(core: &Core, message: Message) -> Result<Message::Answer, CaughtError> {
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
