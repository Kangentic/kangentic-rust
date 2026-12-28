//! Scrolling against recordings of monaco's own.

use kangentic_diff_editor::view::scroll::{
    Axis, Bar, Reveal, STICKY_LINES, Wheel, fits_across, fits_down, reveal_across, reveal_down,
};
use kangentic_port_fixtures::{Case, load};
use serde_json::json;

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
const ROW_HEIGHT: i64 = 18;

fn axis(size: i64, content: i64, position: i64) -> Axis {
    let mut axis = Axis::default();
    axis.resize(size, content);
    axis.scroll_to(position);
    axis
}

#[test]
fn scrolls_an_area_as_monaco_does() {
    for case in load(FOLDER, "moved-axis") {
        let mut axis = Axis::default();
        let steps: Vec<(String, i64, i64)> = case.argument(0);
        let read = steps.into_iter().map(|(kind, first, second)| {
            if kind == "size" {
                axis.resize(first, second);
            } else {
                axis.scroll_to(first);
            }
            axis.position()
        });
        case.assert_returns(&read.collect::<Vec<_>>());
    }
}

fn assert_bar(case: &Case, bar: Bar) {
    let places: Vec<f64> = case.argument(4);
    case.assert_returns(&json!({
        "length": bar.length,
        "isNeeded": bar.is_needed,
        "slider": bar.slider,
        "sliderAt": bar.slider_at,
        "at": places.iter().map(|place| bar.position_at(*place)).collect::<Vec<_>>(),
        "after": places.iter().map(|place| bar.position_after(*place)).collect::<Vec<_>>(),
    }));
}

#[test]
fn sizes_a_scrollbar_as_monaco_does() {
    for case in load(FOLDER, "scrollbars") {
        let area = axis(case.argument(1), case.argument(2), case.argument(3));
        assert_bar(&case, Bar::new(area, case.argument(0)));
    }
}

/// The original gives `ScrollbarState` the height of the diff there, not of the text under the banner.
#[test]
fn sizes_the_slider_beside_a_diff_as_without_its_banner() {
    let cases = load(FOLDER, "scrollbars").into_iter();
    for case in cases.filter(|case| case.argument::<i64>(0) == 0) {
        let size: i64 = case.argument(1);
        let under_banner = axis((size - 26).max(0), case.argument(2), case.argument(3));
        assert_bar(&case, Bar::beside(under_banner, size));
    }
}

#[test]
fn turns_the_wheel_as_far_as_monaco_does() {
    for case in load(FOLDER, "wheel") {
        let wheel = Wheel {
            across: case.argument(0),
            down: case.argument(1),
            shift: case.argument(2),
            alt: case.argument(3),
        };
        case.assert_returns(&wheel.distances(false));
    }
}

#[test]
fn scrolls_to_several_cursors_as_monaco_does() {
    for case in load(FOLDER, "revealed-rows-of-several") {
        let area = axis(case.argument(1), 1_000_000, case.argument(0));
        let pieces: Vec<(i64, i64)> = case.argument(2);
        let top = pieces.iter().map(|(first, _)| first - 1).min().unwrap() * ROW_HEIGHT;
        let bottom = pieces.iter().map(|(_, last)| *last).max().unwrap() * ROW_HEIGHT;
        let free = Some(if case.argument(3) { STICKY_LINES } else { 0 });
        let place = if fits_down(area, ROW_HEIGHT, top, bottom, free) {
            reveal_down(area, ROW_HEIGHT, top, bottom, Reveal::Near, free)
        } else {
            -1.0
        };
        case.assert_returns(&place);
    }
    for case in load(FOLDER, "revealed-pieces-of-several") {
        let area = axis(case.argument(1), 1_000_000, case.argument(0));
        let room = case.argument(2);
        let pieces: Vec<(f64, f64)> = case.argument(3);
        let left = pieces
            .iter()
            .map(|(from, _)| *from)
            .fold(f64::INFINITY, f64::min);
        let right = pieces.iter().map(|(_, to)| *to).fold(0.0, f64::max);
        let is_shown = fits_across(area, room, left, right);
        case.assert_returns(&is_shown.then(|| reveal_across(area, 14, room, left, right, false)));
    }
}

#[test]
fn scrolls_to_a_place_as_monaco_does() {
    for case in load(FOLDER, "revealed-rows") {
        let (top, height): (i64, i64) = (case.argument(0), case.argument(1));
        let (first, last): (i64, i64) = (case.argument(2), case.argument(3));
        let how = match case.argument::<String>(4).as_str() {
            "near" => Reveal::Near,
            "center" => Reveal::Center,
            _ => Reveal::CenterIfOutside,
        };
        let area = axis(height, 1_000_000, top);
        let [top, bottom] = [first - 1, last].map(|row| row * ROW_HEIGHT);
        let free = if case.argument(6) { STICKY_LINES } else { 0 };
        let free = (!case.argument::<bool>(5)).then_some(free);
        case.assert_returns(&reveal_down(area, ROW_HEIGHT, top, bottom, how, free));
    }
    for case in load(FOLDER, "revealed-pieces") {
        let area = axis(case.argument(1), 1_000_000, case.argument(0));
        let (from, to) = (case.argument(3), case.argument(4));
        case.assert_returns(&reveal_across(
            area,
            14,
            case.argument(2),
            from,
            to,
            case.argument(5),
        ));
    }
}
