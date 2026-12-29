//! The drag in progress, without a page: no item has an element here, and nothing scrolls. How far the items go is judged by the
//! recordings in `fixtures/`. What needs an element is in `tests/page/`.

use std::cmp::Ordering;
use std::sync::atomic::{AtomicUsize, Ordering as Memory};

use kangentic_port_fixtures::{Case, load};
use serde_json::json;

use super::*;

const LIST: usize = 100;

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

fn item(component: usize) -> Item {
    let options = DragItemOptions::sortable("unused");
    Item::new(component, &options, Some(LIST), Arc::new(|| {}))
}

fn order(engine: &Engine) -> Vec<(&str, usize)> {
    engine
        .items
        .iter()
        .map(|(id, item)| (&**id, item.key))
        .collect()
}

fn ids(names: &[&str]) -> Vec<DragId> {
    names.iter().map(|name| (*name).into()).collect()
}

fn set_list(engine: &mut Engine, names: Vec<DragId>, direction: Direction) {
    let items = Rc::new(names);
    engine.lists.insert(LIST, List { direction, items });
}

fn row(index: usize) -> Rect {
    Rect {
        left: 10.0,
        top: 48.0 * index as f64,
        width: 200.0,
        height: 40.0,
    }
}

/// Tells the run where the items are, as [`Engine::measure`] would.
fn read(engine: &mut Engine, places: &[(DragId, Rect)]) {
    let run = engine.run.as_mut().unwrap();
    run.scrolled = vec![ScrollGroup {
        parent: None,
        scrollers: Vec::new(),
        at_measure: Point::default(),
    }];
    run.measured = places
        .iter()
        .map(|(id, rect)| {
            (
                id.clone(),
                Measured {
                    rect: *rect,
                    group: 0,
                },
            )
        })
        .collect();
}

/// Rows of 40 pixels with 8 between them, and the one at `held` picked up at its corner.
fn holding(names: &[&str], held: usize, keyboard: bool) -> Engine {
    let mut engine = Engine::default();
    let names = ids(names);
    for (component, id) in names.iter().enumerate() {
        engine.register(id, item(component));
    }
    set_list(&mut engine, names.clone(), Direction::Vertical);
    let corner = Point::new(row(held).left, row(held).top);
    engine.run = Some(Run::new(names[held].clone(), keyboard, corner, row(held)));
    let places: Vec<(DragId, Rect)> = names.into_iter().zip((0..).map(row)).collect();
    read(&mut engine, &places);
    engine.plan_transitions();
    engine
}

fn found(id: &str) -> Vec<Collision> {
    vec![Collision {
        id: id.into(),
        value: 0.0,
        rect: Rect::default(),
    }]
}

/// Moves the held item so far, and has it over this one.
fn drag_over(engine: &mut Engine, by: Point, over: &str) -> News {
    engine.run.as_mut().unwrap().translate = by;
    engine.ask_collision(by).unwrap();
    let news = engine.take(found(over)).unwrap();
    engine.draw();
    news
}

fn written(engine: &Engine) -> Vec<Option<&str>> {
    let items = engine.items.iter();
    items.map(|(_, item)| item.written.as_deref()).collect()
}

fn sliding(engine: &Engine) -> Vec<bool> {
    engine.items.iter().map(|(_, item)| item.slides).collect()
}

fn down(y: f64) -> Point {
    Point::new(0.0, y)
}

#[test]
fn a_component_with_another_id_comes_last_and_keeps_its_element() {
    let mut engine = Engine::default();
    engine.register(&"a".into(), item(1));
    engine.register(&"b".into(), item(2));
    engine.item_of(1).unwrap().written = Some("moved".to_owned());
    engine.item_of(1).unwrap().slides = true;
    engine.register(&"c".into(), item(1));
    assert_eq!(order(&engine), [("b", 2), ("c", 1)]);
    let same = engine.item_of(1).unwrap();
    assert_eq!(
        (same.written.as_deref(), same.slides),
        (Some("moved"), true)
    );
}

/// The list of a column stands among the sorted columns, and fades its color under a held card by itself.
#[test]
fn a_place_to_drop_on_is_in_no_list() {
    let in_list = |options| Item::new(1, &options, Some(7), Arc::new(|| {})).list;
    assert_eq!(in_list(DragItemOptions::sortable("a")), Some(7));
    assert_eq!(in_list(DragItemOptions::target("a")), None);
}

#[test]
fn an_id_belongs_to_the_component_that_came_anew_with_it() {
    let mut engine = Engine::default();
    engine.register(&"a".into(), item(1));
    engine.register(&"b".into(), item(2));
    engine.register(&"a".into(), item(3));
    assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
    // The first one is still there, and does not take the id back when it is drawn again.
    engine.register(&"a".into(), item(1));
    assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
    assert!(engine.item_of(1).is_some());
    engine.unregister(1);
    assert!(engine.item_of(1).is_none());
    assert_eq!(order(&engine), [("b", 2), ("a", 3)]);
    engine.unregister(3);
    assert_eq!(order(&engine), [("b", 2)]);
}

/// The targets are read again only for something that is held, and only when they are other ones.
#[test]
fn a_held_item_has_other_targets_when_one_comes_goes_or_closes() {
    let mut engine = Engine::default();
    assert!(!engine.register(&"a".into(), item(0)));
    assert!(!engine.take_targets_changed());
    let mut engine = holding(&["a", "b"], 0, false);
    assert!(!engine.register(&"b".into(), item(1)));
    assert!(!engine.take_targets_changed());
    let closed = Item {
        can_drop: false,
        kind: Some("closed"),
        ..item(1)
    };
    assert!(engine.register(&"b".into(), closed));
    assert_eq!(engine.item_of(1).unwrap().kind, Some("closed"));
    assert!(engine.take_targets_changed());
    assert!(!engine.take_targets_changed());
    assert!(engine.register(&"c".into(), item(2)));
    assert!(engine.unregister(1));
    // This one was not read yet, and the other is gone already.
    assert!(!engine.unregister(2));
    assert!(!engine.unregister(1));
}

/// What one drawing of the screen brings has a number of its own.
#[test]
fn items_of_one_drawing_are_known_as_such() {
    let mut engine = Engine::default();
    assert!(!engine.is_drawing());
    engine.register(&"a".into(), item(0));
    engine.register(&"b".into(), item(1));
    assert!(engine.is_drawing());
    engine.end_drawing();
    assert!(!engine.is_drawing());
    engine.register(&"b".into(), item(1));
    assert!(!engine.is_drawing());
    engine.register(&"c".into(), item(2));
    let drawings: Vec<usize> = engine.items.iter().map(|(_, item)| item.drawing).collect();
    assert_eq!(drawings, [0, 0, 1]);
}

#[test]
fn with_nothing_held_there_is_nothing_to_do() {
    let mut engine = Engine::default();
    set_list(&mut engine, ids(&["a"]), Direction::Vertical);
    engine.register(&"a".into(), item(0));
    engine.source_drawn();
    engine.measure();
    engine.move_to(down(5.0));
    engine.note_focus();
    engine.list_changed(LIST, &ids(&["a"]));
    engine.scroll_at_edge(AutoScroll::default(), true);
    engine.draw();
    engine.show_overlay(None, None);
    assert!(!engine.read_source() && !engine.step(Arrow::Down));
    assert!(engine.wanted().is_none() && engine.event().is_none());
    assert!(engine.ask_modifier(down(5.0)).is_none() && engine.ask_collision(down(5.0)).is_none());
    assert!(engine.take(found("a")).is_none() && engine.overlay_place().is_none());
    assert!(engine.take_focus().is_none() && engine.scrollers().is_empty());
    assert!(engine.finish().is_none() && engine.settle().is_none());
    assert!(engine.slide_home(&"a".into()).is_none());
    // One without an element is not picked up either.
    assert!(engine.begin(&"a".into(), down(0.0), false).is_none());
    assert!(engine.run.is_none());
    assert_eq!(
        (written(&engine), sliding(&engine)),
        (vec![None], vec![false])
    );
}

#[test]
fn only_what_is_held_or_under_it_is_drawn_again() {
    let mut engine = holding(&["a", "b", "c"], 0, false);
    let drawn: Vec<Arc<AtomicUsize>> = (0..3).map(|_| Arc::default()).collect();
    for ((_, item), count) in engine.items.iter_mut().zip(&drawn) {
        let count = Arc::clone(count);
        item.redraw = Arc::new(move || {
            count.fetch_add(1, Memory::Relaxed);
        });
    }
    let counts = || -> Vec<usize> {
        drawn
            .iter()
            .map(|count| count.load(Memory::Relaxed))
            .collect()
    };
    drag_over(&mut engine, down(20.0), "a");
    assert_eq!(counts(), [1, 0, 0]);
    drag_over(&mut engine, down(40.0), "b");
    assert_eq!(counts(), [2, 1, 0]);
    drag_over(&mut engine, down(44.0), "b");
    assert_eq!(counts(), [2, 1, 0]);
    assert!(engine.holds(&"a".into()) && !engine.holds(&"b".into()));
    assert!(engine.is_over(&"b".into()) && !engine.is_over(&"a".into()));
    engine.redraw([None, Some(&"gone".into())]);
    assert_eq!(counts(), [2, 1, 0]);
}

/// As `onDragMove` and `onDragOver` of the page tests: a move is told when it is one, a target when it is another.
#[test]
fn a_move_and_a_new_target_are_news_once() {
    let mut engine = holding(&["a", "b"], 0, false);
    engine.item_of(1).unwrap().kind = Some("row");
    engine.move_to(Point::new(13.0, 45.0));
    assert_eq!(engine.wanted(), Some(Point::new(3.0, 45.0)));
    let asked = engine.ask_collision(down(45.0)).unwrap();
    assert_eq!(asked.pointer, Some(Point::new(13.0, 45.0)));
    assert_eq!(
        (&*asked.active, asked.dragged),
        ("a", row(0).moved(down(45.0)))
    );
    let targets = [("a", 0), ("b", 1)].map(|(id, index)| Target {
        id: id.into(),
        rect: row(index),
    });
    assert_eq!(asked.targets, targets);
    let news = engine.take(found("b")).unwrap();
    assert!(news.other_scrollers);
    // The target of before is told with a move, because the new one is news of its own.
    let moved = news.moved.unwrap();
    assert_eq!((moved.over, moved.by), (None, down(45.0)));
    let over = Over {
        id: "b".into(),
        kind: Some("row"),
        rect: row(1),
        place: Some(Place { index: 1, total: 2 }),
    };
    let event = news.over.unwrap();
    assert_eq!(event.over, Some(over));
    assert_eq!(event.collisions, found("b"));
    let held = Held {
        id: "a".into(),
        kind: None,
        picked_up: row(0),
        now: row(0).moved(down(45.0)),
    };
    assert_eq!(event.active, held);
    let again = engine.take(found("b")).unwrap();
    assert!(again.moved.is_none() && again.over.is_none());
    let nothing = engine.take(Vec::new()).unwrap();
    assert!(nothing.moved.is_none());
    assert_eq!(nothing.over.unwrap().over, None);
}

#[test]
fn the_keys_have_no_pointer_and_a_modifier_is_told_what_there_is() {
    let mut engine = holding(&["a", "b"], 1, true);
    assert_eq!(engine.ask_collision(down(1.0)).unwrap().pointer, None);
    let input = ModifierInput {
        by: down(7.0),
        active: "b".into(),
        dragged: row(1),
        container: None,
        scrollers: Vec::new(),
        window: Rect::default(),
    };
    assert_eq!(engine.ask_modifier(down(7.0)), Some(input));
    assert_eq!(engine.overlay_place(), Some(row(1)));
}

/// An item without an overlay counts from where the page has moved it to.
#[test]
fn what_the_page_moved_is_taken_off_the_move() {
    let mut engine = holding(&["a", "b"], 0, false);
    engine.move_to(Point::new(10.0, 50.0));
    let run = engine.run.as_mut().unwrap();
    assert!(run.source.read(row(0).moved(down(20.0))));
    assert_eq!(engine.wanted(), Some(down(30.0)));
}

#[test]
fn another_size_of_the_copy_is_news_and_its_place_stays() {
    let mut run = Run::new("a".into(), false, Point::default(), row(1));
    let other = Rect {
        left: 1.0,
        top: 2.0,
        width: 90.0,
        height: 30.0,
    };
    assert!(run.resize(other));
    let now = Rect {
        left: row(1).left,
        top: row(1).top,
        ..other
    };
    assert_eq!(run.dragged, now);
    assert!(!run.resize(other));
}

/// `verticalListSortingStrategy` and `horizontalListSortingStrategy`, written to the items.
#[test]
fn the_items_of_a_list_are_written_where_the_library_has_them() {
    for (fixture, direction) in [
        ("vertical-list", Direction::Vertical),
        ("horizontal-list", Direction::Horizontal),
    ] {
        for case in cases(fixture) {
            let rects: Vec<Option<Rect>> = case.argument(0);
            let dragged: Option<Rect> = case.argument(1);
            let (active, over): (usize, usize) = (case.argument(2), case.argument(3));
            // The engine always knows where the held item was read.
            let Some(held) = dragged.or(rects[active]) else {
                continue;
            };
            let names: Vec<DragId> = (0..rects.len())
                .map(|index| format!("item-{index}").into())
                .collect();
            let mut engine = Engine::default();
            for (component, id) in names.iter().enumerate() {
                engine.register(id, item(component));
            }
            set_list(&mut engine, names.clone(), direction);
            engine.run = Some(Run::new(
                names[active].clone(),
                false,
                Point::default(),
                held,
            ));
            let places = names.iter().cloned().zip(&rects);
            let places: Vec<(DragId, Rect)> = places
                .filter_map(|(id, rect)| Some((id, (*rect)?)))
                .collect();
            read(&mut engine, &places);
            drag_over(&mut engine, Point::default(), &names[over]);
            let expected = (0..names.len()).map(|index| {
                super::super::sorting::displacement(direction, &rects, dragged, active, over, index)
            });
            let ours: Vec<Option<Point>> = expected.collect();
            case.assert_returns(&ours);
            let texts = ours.iter().map(|by| by.map(transform_text));
            for (index, (text, now)) in texts.zip(written(&engine)).enumerate() {
                if index != active {
                    assert_eq!(text.as_deref(), now, "{fixture}: {index}");
                }
            }
        }
    }
}

/// `CSS.Transform.toString`, `defaultTransition` and `disabledTransition`, and the bare move of the app's columns.
#[test]
fn how_each_kind_of_item_is_moved_slides_and_rests() {
    for case in cases("move-styles") {
        let by = Point::new(case.argument(0), case.argument(1));
        for style in [
            MoveStyle::Plain,
            MoveStyle::RestsTransformed,
            MoveStyle::RestsStill,
        ] {
            case.assert_returns(&json!({
                "whole": style.text(by),
                "exact": MoveStyle::Exact.text(by),
                "rest": MoveStyle::RestsTransformed.at_rest(),
                "slides": SLIDE,
                "still": MoveStyle::RestsStill.transition_at_rest(),
            }));
        }
    }
}

#[test]
fn the_held_item_goes_with_the_pointer_and_is_stretched_to_its_target() {
    let mut engine = holding(&["a", "b"], 0, false);
    let tall = Rect {
        height: 80.0,
        ..row(1)
    };
    read(&mut engine, &[("a".into(), row(0)), ("b".into(), tall)]);
    drag_over(&mut engine, Point::new(2.4, 50.0), "b");
    let scaled = scaled_transform_text(Point::new(2.4, 50.0), 1.0, 2.0);
    assert_eq!(written(&engine)[0], Some(&*scaled));
    engine.item_of(0).unwrap().move_style = MoveStyle::Exact;
    engine.draw();
    assert_eq!(written(&engine)[0], Some("translate3d(2.4px, 50px, 0)"));
    // Over nothing, all go back.
    engine.take(Vec::new()).unwrap();
    engine.draw();
    assert_eq!(written(&engine), [None, None]);
}

/// `defaultNewIndexGetter`
#[test]
fn where_each_item_is_sliding_to() {
    for case in cases("sliding-to") {
        let names: Vec<String> = case.argument(0);
        let names: Vec<DragId> = names.iter().map(|name| name.as_str().into()).collect();
        let (active, over): (usize, usize) = (case.argument(1), case.argument(2));
        let mut engine = Engine::default();
        set_list(&mut engine, names.clone(), Direction::Vertical);
        let mut run = Run::new(names[active].clone(), false, Point::default(), row(0));
        run.over = Some(names[over].clone());
        engine.run = Some(run);
        let places = engine.sliding_to(LIST, &names);
        let places: Vec<usize> = names.iter().map(|name| places[name]).collect();
        case.assert_returns(&places);
        // In a list that is gone nothing slides.
        let places = engine.sliding_to(LIST + 1, &names);
        assert!(
            names
                .iter()
                .enumerate()
                .all(|(index, name)| places[name] == index)
        );
    }
}

#[test]
fn all_items_slide_but_the_one_under_the_pointer() {
    assert_eq!(
        sliding(&holding(&["a", "b", "c"], 1, false)),
        [true, false, true]
    );
    assert_eq!(sliding(&holding(&["a", "b"], 1, true)), [true, true]);
    let mut engine = holding(&["a", "b"], 0, true);
    engine.item_of(1).unwrap().list = None;
    engine.plan_transitions();
    assert_eq!(sliding(&engine), [true, false]);
}

#[test]
fn a_few_items_get_their_transition_in_each_frame() {
    let names: Vec<String> = (0..2 * TRANSITIONS_A_FRAME + 1)
        .map(|index| format!("{index}"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut engine = holding(&names, 0, true);
    let done = |engine: &Engine| {
        let items = engine.items.iter();
        items.filter(|(_, item)| item.slides_written).count()
    };
    assert!(engine.write_some_transitions());
    assert_eq!(done(&engine), TRANSITIONS_A_FRAME);
    assert!(engine.write_some_transitions());
    assert_eq!(done(&engine), 2 * TRANSITIONS_A_FRAME);
    assert!(!engine.write_some_transitions());
    assert_eq!(done(&engine), names.len());
    assert!(!engine.write_some_transitions());
}

/// The page test "a row goes down and up with the arrow keys" has the library's answer for such rows.
#[test]
fn an_arrow_key_takes_the_item_to_the_next_row() {
    let mut engine = holding(&["a", "b", "c"], 0, true);
    let mut go = |arrow, over: &str| {
        let moved = engine.step(arrow);
        let by = engine.wanted().unwrap();
        engine.ask_collision(by).unwrap();
        engine.take(found(over)).unwrap();
        (moved, by)
    };
    assert_eq!(go(Arrow::Up, "a"), (false, down(0.0)));
    assert_eq!(go(Arrow::Down, "b"), (true, down(48.0)));
    assert_eq!(go(Arrow::Down, "c"), (true, down(96.0)));
    assert_eq!(go(Arrow::Right, "c"), (false, down(96.0)));
    assert_eq!(go(Arrow::Up, "b"), (true, down(48.0)));
}

/// The rest of it needs a list that scrolls, and is in `tests/page/scrolling.spec.ts`.
#[test]
fn an_edge_is_asked_again_only_for_another_pointer_or_other_lists() {
    let mut engine = holding(&["a"], 0, false);
    engine.scroll_at_edge(AutoScroll::default(), false);
    let first = engine.run.as_ref().unwrap().edge_asked;
    assert_eq!(
        first.map(|(pointer, _)| pointer),
        Some(Point::new(10.0, 0.0))
    );
    engine.move_to(Point::new(10.0, 30.0));
    engine.scroll_at_edge(AutoScroll::off(), false);
    let (pointer, intent) = engine.run.as_ref().unwrap().edge_asked.unwrap();
    assert_eq!(pointer, Point::new(10.0, 30.0));
    let mut went_down = Intent::default();
    went_down.note(down(0.0), down(1.0));
    assert_eq!(intent, went_down);
}

/// A drop that changes nothing: the items slide back from where they were.
#[test]
fn after_a_refused_drop_the_items_slide_back() {
    let mut engine = holding(&["a", "b", "c"], 0, false);
    drag_over(&mut engine, down(50.0), "b");
    assert!(written(&engine).iter().all(Option::is_some));
    let run = engine.finish().unwrap();
    assert_eq!(&*run.id, "a");
    // The screen hears of the drop while they are still there.
    assert!(written(&engine).iter().all(Option::is_some));
    engine.take_transforms();
    assert_eq!(written(&engine), [None; 3]);
    let ended = engine.settle().unwrap();
    assert_eq!(&*ended.id, "a");
    assert_eq!(written(&engine), [None; 3]);
    // The last one was not in the way, and stays put.
    assert_eq!(sliding(&engine), [true, true, false]);
    engine.end_slides();
    assert_eq!(sliding(&engine), [false; 3]);
}

#[test]
fn after_a_drop_that_the_screen_took_nothing_slides() {
    let mut engine = holding(&["a", "b", "c"], 0, false);
    drag_over(&mut engine, down(50.0), "b");
    engine.finish().unwrap();
    engine.take_transforms();
    set_list(&mut engine, ids(&["b", "a", "c"]), Direction::Vertical);
    engine.settle().unwrap();
    assert_eq!(written(&engine), [None; 3]);
    assert_eq!(sliding(&engine), [false; 3]);
}

/// A canceled drag keeps the transforms until the screen has drawn, and then all slide back.
#[test]
fn after_a_cancel_the_items_slide_back() {
    let mut engine = holding(&["a", "b", "c"], 2, false);
    drag_over(&mut engine, down(-50.0), "b");
    engine.finish().unwrap();
    assert!(written(&engine).iter().all(Option::is_some));
    engine.settle().unwrap();
    assert_eq!(written(&engine), [None; 3]);
    assert_eq!(sliding(&engine), [false, true, true]);
}

/// Another order than the items were sliding to, and a list that closed with the drop.
#[test]
fn after_a_drop_elsewhere_only_the_items_that_are_elsewhere_slide() {
    let mut engine = holding(&["a", "b", "c", "d"], 0, false);
    drag_over(&mut engine, down(50.0), "b");
    engine.finish().unwrap();
    engine.take_transforms();
    set_list(&mut engine, ids(&["b", "c", "a", "d"]), Direction::Vertical);
    engine.settle().unwrap();
    assert_eq!(sliding(&engine), [true, false, true, false]);

    let mut engine = holding(&["a", "b"], 0, false);
    drag_over(&mut engine, down(50.0), "b");
    engine.finish().unwrap();
    engine.take_transforms();
    engine.lists.clear();
    engine.settle().unwrap();
    assert_eq!(
        (written(&engine), sliding(&engine)),
        (vec![None; 2], vec![false; 2])
    );
}

/// The slides of a drop do not end what the next drag has begun.
#[test]
fn the_end_of_a_slide_leaves_the_next_drag_alone() {
    let mut engine = holding(&["a", "b"], 0, false);
    engine.end_slides();
    assert_eq!(sliding(&engine), [false, true]);
}

/// Only targets with an element can be read, so a changed list has none here. Its items go back to their places.
#[test]
fn a_list_that_changes_is_read_again() {
    let mut engine = holding(&["a", "b", "c"], 0, false);
    drag_over(&mut engine, down(50.0), "b");
    engine.targets_changed = true;
    let before = ids(&["a", "b", "c"]);
    set_list(&mut engine, ids(&["b", "a", "c"]), Direction::Vertical);
    engine.list_changed(LIST, &before);
    assert!(engine.run.as_ref().unwrap().measured.is_empty() && !engine.take_targets_changed());
    assert_eq!(sliding(&engine), [false, true, true]);
    engine.lists.clear();
    engine.list_changed(LIST, &before);
    assert_eq!(written(&engine), [None; 3]);
}

#[test]
fn a_drag_knows_the_places_of_all_it_has_read() {
    let engine = holding(&["a", "b"], 0, false);
    let run = engine.run.as_ref().unwrap();
    assert_eq!(run.rect_of(&"b".into()), Some(row(1)));
    assert_eq!(run.rect_of(&"c".into()), None);
    let last = run.targets().into_iter().max_by(|one, other| {
        one.rect
            .top
            .partial_cmp(&other.rect.top)
            .unwrap_or(Ordering::Equal)
    });
    assert_eq!(last.map(|target| target.rect), Some(row(1)));
}
