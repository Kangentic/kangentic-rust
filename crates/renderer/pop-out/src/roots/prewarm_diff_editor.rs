use dioxus::prelude::*;

use crate::app::use_pop_out_app;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::{Screens, use_effect_on};

const PREWARM_DIFF_TIMEOUT_MS: u32 = 5_000;

/// Draws a small diff outside the window, so that the first one somebody sees is there sooner. `on_finish` runs
/// once it is drawn, or when that takes too long, and this has to go then.
#[component]
pub fn PrewarmDiffEditor(on_finish: Callback) -> Element {
    let app = use_pop_out_app();
    let stores = app.stores.clone();
    use_effect_on((), move |()| {
        let screens = Screens::here();
        let finish = move || {
            let _screens = screens.enter();
            on_finish(());
        };
        let timer = stores.set_timer(PREWARM_DIFF_TIMEOUT_MS, Box::new(finish));
        Subscription::new(move || stores.clear_timer(timer))
    });
    rsx! {
        div {
            "aria-hidden": "true",
            style: "position:fixed;left:-10000px;top:0;width:640px;height:320px;pointer-events:none;",
            {app.screens.warm_diff("warm\n", "warmer\n", on_finish)}
        }
    }
}
