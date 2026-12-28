//! Dragging answers what `@dnd-kit` answers. The recordings are in `fixtures/`.

use kangentic_port_fixtures::load;
use kangentic_ui_kit::drag::collision::{
    Collision, CollisionInput, Target, closest_center, closest_corners, pointer_within,
    rect_intersection,
};
use kangentic_ui_kit::drag::keyboard::{Arrow, DragKey, KeyboardInput, ListPlace, step_to};
use kangentic_ui_kit::drag::scrolling::{
    Intent, KeyStep, Scroller, edge_scroll, follow_with_scroll,
};
use kangentic_ui_kit::drag::sorting::displacement;
use kangentic_ui_kit::drag::{AutoScroll, Direction, DragId, Point, Rect, scaled_transform_text};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct RecordedTarget {
    id: String,
    rect: Rect,
    list: Option<String>,
    index: usize,
}

#[derive(Deserialize)]
struct Step {
    key: String,
    active: String,
    over: Option<String>,
    dragged: Rect,
    targets: Vec<RecordedTarget>,
    #[serde(default)]
    apart: Vec<String>,
}

#[derive(Deserialize)]
struct RecordedScroller {
    rect: Rect,
    inner: Point,
    offset: Point,
    limit: Point,
}

impl From<RecordedScroller> for Scroller {
    fn from(recorded: RecordedScroller) -> Self {
        let RecordedScroller {
            rect,
            inner,
            offset,
            limit,
        } = recorded;
        Self {
            rect,
            inner,
            offset,
            limit,
        }
    }
}

fn arrow(code: &str) -> Option<Arrow> {
    match DragKey::from_code(code)? {
        DragKey::Step(arrow) => Some(arrow),
        _ => None,
    }
}

fn targets(recorded: &[RecordedTarget]) -> Vec<Target> {
    recorded
        .iter()
        .map(|target| Target {
            id: target.id.as_str().into(),
            rect: target.rect,
        })
        .collect()
}

fn check_collision(fixture: &str, rule: fn(&CollisionInput) -> Vec<Collision>) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let recorded: Vec<RecordedTarget> = case.argument(1);
        let found = rule(&CollisionInput {
            active: "dragged".into(),
            dragged: case.argument(0),
            targets: targets(&recorded),
            pointer: case.argument(2),
        });
        let found: Vec<_> = found
            .iter()
            .map(|collision| json!({ "id": &*collision.id, "value": collision.value }))
            .collect();
        case.assert_returns(&found);
    }
}

#[test]
fn the_nearest_center() {
    check_collision("closest-center", closest_center);
}

#[test]
fn the_nearest_corners() {
    check_collision("closest-corners", closest_corners);
}

#[test]
fn what_is_under_the_pointer() {
    check_collision("pointer-within", pointer_within);
}

#[test]
fn what_the_item_covers() {
    check_collision("rect-intersection", rect_intersection);
}

fn check_sorting(fixture: &str, direction: Direction) {
    for case in load(env!("CARGO_MANIFEST_DIR"), fixture) {
        let rects: Vec<Option<Rect>> = case.argument(0);
        let (dragged, active, over) = (case.argument(1), case.argument(2), case.argument(3));
        let moves: Vec<Option<Point>> = (0..rects.len())
            .map(|index| displacement(direction, &rects, dragged, active, over, index))
            .collect();
        case.assert_returns(&moves);
    }
}

#[test]
fn how_a_column_makes_room() {
    check_sorting("vertical-list", Direction::Vertical);
}

#[test]
fn how_a_row_makes_room() {
    check_sorting("horizontal-list", Direction::Horizontal);
}

#[test]
fn where_an_arrow_key_goes() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "keyboard-step") {
        let step: Step = case.argument(0);
        let active: DragId = step.active.as_str().into();
        let over: Option<DragId> = step.over.as_deref().map(Into::into);
        let place_of = |id: &str| {
            let target = step.targets.iter().find(|target| target.id == id)?;
            Some(ListPlace {
                list: target
                    .list
                    .as_ref()?
                    .trim_start_matches("list-")
                    .parse()
                    .ok()?,
                index: target.index,
            })
        };
        case.assert_returns(&step_to(
            arrow(&step.key).unwrap(),
            &KeyboardInput {
                active: &active,
                over: over.as_ref(),
                dragged: step.dragged,
                targets: &targets(&step.targets),
                place_of: &place_of,
                scrolls_apart: &|id| step.apart.iter().any(|apart| apart == id),
            },
        ));
    }
}

#[test]
fn what_an_arrow_key_scrolls() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "keyboard-scroll") {
        let (from, to): (Point, Point) = (case.argument(1), case.argument(2));
        let recorded: Vec<RecordedScroller> = case.argument(3);
        let scrollers: Vec<Scroller> = recorded.into_iter().map(Scroller::from).collect();
        let scroll = |scroller: usize, how: &str, by: Point| json!({ "scroller": scroller, "how": how, "x": by.x, "y": by.y });
        let key: String = case.argument(0);
        let step = follow_with_scroll(arrow(&key).unwrap(), from, to, &scrollers);
        case.assert_returns(&match step {
            KeyStep::ScrollTo { scroller, offset } => {
                json!({ "scroll": scroll(scroller, "to", offset), "moved": null })
            }
            KeyStep::Move {
                scroll: by,
                correction,
            } => json!({
                "scroll": by.map(|(scroller, by)| scroll(scroller, "by", by)),
                "moved": to - from + correction,
            }),
        });
    }
}

#[test]
fn how_fast_an_edge_scrolls() {
    let mut every_way = Intent::default();
    every_way.note(Point::new(0.0, 0.0), Point::new(1.0, 1.0));
    every_way.note(Point::new(1.0, 1.0), Point::new(0.0, 0.0));
    for case in load(env!("CARGO_MANIFEST_DIR"), "edge-scroll") {
        let scroller: RecordedScroller = case.argument(1);
        let settings = AutoScroll {
            acceleration: case.argument(2),
            edge: case.argument(3),
            ..AutoScroll::default()
        };
        case.assert_returns(&edge_scroll(
            case.argument(0),
            &scroller.into(),
            settings,
            every_way,
        ));
    }
}

#[test]
fn how_a_transform_is_written() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "transform-text") {
        let by = Point::new(case.argument(0), case.argument(1));
        case.assert_returns(&scaled_transform_text(
            by,
            case.argument(2),
            case.argument(3),
        ));
    }
}
