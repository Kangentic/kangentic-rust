//! What the sessions that run now have used.

use indexmap::{IndexMap, IndexSet};
use kangentic_ui_stats::use_live_usage_aggregate::{LiveUsageAggregate, use_live_usage_aggregate};
use kangentic_ui_stores::Store;

use super::drawing::draw_twice;
use super::load;

#[test]
fn usage_adds_up_as_it_did() {
    for case in load("live-usage") {
        let ids: IndexSet<String> = case.argument(1);
        case.assert_returns(&LiveUsageAggregate::add_up(
            &case.argument::<IndexMap<_, _>>(0),
            &ids,
        ));
    }
}

#[test]
fn the_hook_of_the_live_usage_is_drawn() {
    let sessions = Store::default();
    draw_twice(
        |dom| dom,
        move || {
            let _ = use_live_usage_aggregate(&sessions, IndexSet::new());
        },
    );
}
