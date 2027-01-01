//! Where the model and the effort on the bar under a terminal come from.

use kangentic_port_fixtures::load;
use kangentic_ui_terminal::context_bar::pill_provenance::{
    PillSources, resolve_effort_display, resolve_model_display,
};

#[test]
fn says_where_a_pill_comes_from() {
    let sources: fn(&[Option<String>; 4]) -> PillSources<'_> = |values| PillSources {
        live: values[0].as_deref(),
        task_override: values[1].as_deref(),
        swimlane_override: values[2].as_deref(),
        project_default: values[3].as_deref(),
    };
    for case in load(env!("CARGO_MANIFEST_DIR"), "pill-effort") {
        let values = [0, 1, 2, 3].map(|index| case.argument(index));
        case.assert_returns(&resolve_effort_display(&sources(&values)));
    }
    for case in load(env!("CARGO_MANIFEST_DIR"), "pill-model") {
        let values = [0, 1, 2, 3].map(|index| case.argument(index));
        case.assert_returns(&resolve_model_display(&sources(&values), case.argument(4)));
    }
}
