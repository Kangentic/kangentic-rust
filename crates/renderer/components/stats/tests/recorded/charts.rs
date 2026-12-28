//! How a new line is uncovered. `tests/drawn/` compares what is drawn of the charts, and
//! `crates/libraries/charts` what else Recharts works out for them.

use kangentic_ui_stats::charts::kng_line_area_chart::uncovered;
use kangentic_ui_stats::charts::layout::{Line, LinePoint};
use kangentic_ui_stats::charts::shapes::Point;

use super::load;

#[test]
fn a_new_line_is_uncovered_the_same_way() {
    for case in load("chart-uncovered") {
        let points = case.argument::<Vec<(f64, f64)>>(0).into_iter();
        let line = Line {
            points: points
                .map(|(x, y)| LinePoint {
                    bucket: x,
                    at: Point { x, y },
                })
                .collect(),
            ground: case.argument(1),
        };
        let stroke_width = case.argument::<f64>(2).to_string();
        let shown = uncovered(&line, &stroke_width, case.argument(3));
        case.assert_returns(&shown.map(|area| (area.x, area.width, area.height)));
    }
}
