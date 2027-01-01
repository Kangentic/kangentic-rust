//! The marks that stand for all of the text, against recordings of monaco's own.

use kangentic_diff_editor::view::draw::layout::{Layout, Zone};
use kangentic_diff_editor::view::draw::ruler::{Mark, Ruler};
use kangentic_port_fixtures::{Case, load};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");

fn layout(case: &Case) -> Layout {
    let mut layout = Layout::new(case.argument(0), 18);
    let zones: Vec<(usize, usize)> = case.argument(1);
    let zones = zones.into_iter().map(|(after, height)| Zone {
        id: 0,
        after,
        ordinal: 0,
        height,
        min_width: 0,
    });
    layout.set_zones(zones.collect());
    layout
}

fn ruler<'view>(case: &Case, layout: &'view Layout) -> Ruler<'view> {
    let (height, ratio): (f64, f64) = (case.argument(3), case.argument(4));
    Ruler {
        layout,
        content: case.argument(2),
        height: height * ratio,
        ratio,
    }
}

fn pairs(marks: &[Mark]) -> Vec<(i64, i64)> {
    marks.iter().map(|mark| (mark.from, mark.to)).collect()
}

#[test]
fn marks_changes_where_monaco_does() {
    for case in load(FOLDER, "ruler-changes") {
        let layout = layout(&case);
        let rows: Vec<(usize, usize)> = case.argument(5);
        case.assert_returns(&pairs(&ruler(&case, &layout).changes(&rows)));
    }
}

#[test]
fn marks_decorations_and_the_cursors_where_monaco_does() {
    for case in load(FOLDER, "ruler-decorations") {
        let layout = layout(&case);
        let ruler = ruler(&case, &layout);
        let rows: Vec<(usize, usize)> = case.argument(5);
        let mut marks = ruler.decorations(&rows);
        marks.extend(ruler.cursors(case.argument(6)));
        case.assert_returns(&pairs(&marks));
    }
}
