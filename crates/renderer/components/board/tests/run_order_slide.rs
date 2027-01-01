//! How far a card slides when the run order changes.

use indexmap::IndexMap;
use kangentic_port_fixtures::load;
use kangentic_ui_board::motion::run_order_slide::slide_offsets;

#[test]
fn slides_cards_to_their_new_place() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "run-order-slide") {
        let (before, after): (Vec<String>, Vec<String>) = (case.argument(0), case.argument(1));
        let heights: IndexMap<String, Option<f64>> = case.argument(2);
        let height_of = |id: &str| heights.get(id).copied().flatten();
        let offsets = slide_offsets(&before, &after, height_of, case.argument(3));
        case.assert_returns(&offsets);
    }
}
