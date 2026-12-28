use dioxus::prelude::*;

use crate::app::use_pop_out_app;

#[component]
pub fn PopOutStatsRoot() -> Element {
    use_pop_out_app().screens.stats_dashboard()
}
