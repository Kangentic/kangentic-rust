//! What is told who types into a text that cannot be changed, against the box monaco makes for it.

use kangentic_diff_editor::ranges::Position;
use kangentic_diff_editor::view::notices::message::{
    Area, Bounds, CLASS, READ_ONLY, markup, place_box,
};
use kangentic_port_fixtures::load;
use serde_json::{Value, json};

#[test]
fn tells_that_a_text_cannot_be_changed() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "message") {
        let line: usize = case.argument(0);
        let mut bounds = Some(Bounds::new(line));
        let seen: Vec<bool> = case
            .argument::<Vec<Value>>(2)
            .iter()
            .map(|step| {
                match step[0].as_str() {
                    Some("type") => bounds = Some(Bounds::new(line)),
                    Some("move") => {
                        let number =
                            |index: usize| usize::try_from(step[index].as_u64().unwrap()).unwrap();
                        let place = Position::new(number(1), number(2));
                        bounds = bounds.filter_map_holds(place);
                    }
                    Some("moveBeside") => {}
                    _ => bounds = None,
                }
                bounds.is_some()
            })
            .collect();
        let shown = format!(
            "<div class=\"{CLASS} fadeIn\" style=\"margin-left: -6px;\">{}</div>",
            markup()
        );
        let of_alert = |text: &str, style: &str| {
            format!(
                "<div aria-atomic=\"true\" class=\"monaco-alert\" role=\"alert\"{style}>{text}</div>"
            )
        };
        let of_status =
            "<div aria-atomic=\"true\" aria-live=\"polite\" class=\"monaco-status\"></div>";
        let aloud = format!(
            "<body><div class=\"monaco-aria-container\">{}{}{of_status}{of_status}</div></body>",
            of_alert(READ_ONLY, " style=\"visibility: visible;\""),
            of_alert("", "")
        );
        case.assert_returns(&json!({ "markup": shown, "aloud": aloud, "seen": seen }));
    }
}

trait Near {
    fn filter_map_holds(self, place: Position) -> Self;
}

impl Near for Option<Bounds> {
    fn filter_map_holds(self, place: Position) -> Self {
        let mut bounds = self?;
        bounds.holds(place).then_some(bounds)
    }
}

fn area(value: &Value) -> Area {
    let number = |name: &str| value[name].as_f64().unwrap_or(0.0);
    Area {
        left: number("left"),
        top: number("top"),
        width: number("width"),
        height: number("height"),
    }
}

#[test]
fn puts_a_box_beside_a_row() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "message-places") {
        let part = |index: usize| area(&case.argument::<Value>(index));
        let (window, size) = (part(0), part(5));
        let (scrolled, margin): (f64, f64) = (case.argument(3), case.argument(4));
        let mut row = part(2);
        row.left += margin - scrolled;
        let placed = place_box(
            (window.width, window.height),
            part(1),
            row,
            (size.width, size.height),
            case.argument::<String>(6) == "below",
        );
        case.assert_returns(&json!({
            "left": format!("{}px", placed.left),
            "top": format!("{}px", placed.top),
            "isBelow": placed.is_below,
        }));
    }
}
