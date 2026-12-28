use kangentic_artifact_viewer::bridge::messages::pop_out;
use kangentic_shared_types::PopOutKind;

use super::app::{PopOutApp, use_pop_out_app};
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_stores_board::screen::use_effect_on;

fn report_demand(app: &PopOutApp, kind: PopOutKind, wanted: bool) {
    let answer = app.ask(pop_out::SetPrewarmDemand { kind, wanted });
    let window = app.clone();
    drop(app.start(async move {
        if let Err(error) = answer.await {
            window.report("prewarm_demand", &error);
        }
    }));
}

/// Asks the main process to keep a window of this kind ready while `wanted`.
pub fn use_pop_out_prewarm(kind: PopOutKind, wanted: bool) {
    let app = use_pop_out_app();
    use_effect_on((kind, wanted), move |(kind, wanted)| {
        let kind = *kind;
        wanted.then(|| {
            report_demand(&app, kind, true);
            Subscription::new(move || report_demand(&app, kind, false))
        })
    });
}
