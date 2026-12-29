//! What the components draw where there is no page, and where there is no area around them. What they do in a page is compared with
//! the library in `tests/page/`.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_drag::collision::closest_center;
use kangentic_drag::{
    Direction, DragArea, DragHelp, DragId, DragItemOptions, DragNews, DragOverlay, MoveStyle,
    SortableList, provide_drag_help, use_drag_item,
};

struct Help;

impl DragHelp for Help {
    fn instructions(&self) -> String {
        "Press space.".to_owned()
    }

    fn role_description(&self) -> String {
        "sortable".to_owned()
    }

    fn announce(&self, news: &DragNews) -> String {
        format!("{news:?}")
    }

    fn reached_by_keyboard(&self, _element: &web_sys::Element) -> bool {
        true
    }
}

#[component]
fn Row(id: String, can_drag: bool, move_style: MoveStyle) -> Element {
    let mut options = DragItemOptions::sortable(id.as_str());
    options.can_drag = can_drag;
    options.move_style = move_style;
    let row = use_drag_item(options);
    rsx! {
        div { ..row.whole(), "{id}" }
        p { ..row.node(),
            b { ..row.handle(), "{row.is_dragging()} {row.is_over()}" }
        }
    }
}

#[component]
fn Target() -> Element {
    let target = use_drag_item(DragItemOptions::target("place"));
    rsx! {
        div { ..target.node() }
    }
}

fn drawn(page: fn() -> Element) -> String {
    let mut page = VirtualDom::new(page);
    page.rebuild_in_place();
    dioxus_ssr::render(&page)
}

fn list() -> Element {
    rsx! {
        SortableList { items: vec!["a".into(), "b".into()], direction: Direction::Vertical,
            Row { id: "a", can_drag: true, move_style: MoveStyle::RestsTransformed }
            Row { id: "b", can_drag: false, move_style: MoveStyle::RestsStill }
            Target {}
        }
        DragOverlay {
            content: move |id: DragId| rsx! {
                i { "{id}" }
            },
        }
    }
}

const RESTS: &str = "translate3d(0px, 0px, 0) scaleX(1) scaleY(1)";

/// As on a screen that draws a card with no board around it.
#[test]
fn with_no_area_the_items_are_plain_elements() {
    let handle =
        |is_disabled| format!(r#"aria-disabled="{is_disabled}" role="button" tabindex="0""#);
    let first = handle(false);
    let second = handle(true);
    let still = "transition:transform 0ms linear;";
    assert_eq!(
        drawn(list),
        format!(
            r#"<div {first} style="transform:{RESTS};">a</div><p style="transform:{RESTS};"><b {first}>false false</b></p><div {second} style="{still}">b</div><p style="{still}"><b {second}>false false</b></p><div></div>"#
        )
    );
}

fn area() -> Element {
    rsx! {
        DragArea { collision: |input| closest_center(&input), press_distance: 5.0, {list()} }
    }
}

/// An area with no help says nothing to a screen reader, and shows no copy before a drag.
#[test]
fn an_area_adds_nothing_to_what_it_holds() {
    assert_eq!(drawn(area), drawn(list));
}

#[test]
fn an_area_with_help_tells_a_screen_reader_how() {
    let html = drawn(|| {
        provide_drag_help(use_hook(|| Rc::new(Help)));
        rsx! {
            {area()}
            {area()}
        }
    });
    let ids = |start: &str| -> Vec<String> {
        let parts = html.split(start).skip(1);
        parts
            .filter_map(|rest| Some(rest.split_once('"')?.0.to_owned()))
            .collect()
    };
    let told = ids(r#" id="DndDescribedBy-"#);
    assert_eq!(told.len(), 2, "{html}");
    assert_ne!(told[0], told[1]);
    assert_eq!(ids(r#" id="DndLiveRegion-"#), told);
    let [first, second] = [&told[0], &told[1]];
    // Two items in each area, each with two handles.
    let expected = [first, first, first, first, second, second, second, second];
    assert_eq!(
        ids(r#"aria-describedby="DndDescribedBy-"#)
            .iter()
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(ids(r#"aria-roledescription=""#), ["sortable"; 8]);
    assert_eq!(html.matches("Press space.").count(), 2);
}

/// A list that is drawn again with other items, and one that goes away with its area.
#[test]
fn lists_and_areas_come_and_go() {
    let mut page = VirtualDom::new(|| {
        let mut round = use_signal(|| 0);
        let names: Vec<DragId> = (round()..3).map(|name| format!("{name}").into()).collect();
        if round() < 3 {
            dioxus::core::queue_effect(move || round += 1);
        }
        rsx! {
            if round() < 3 {
                DragArea { collision: |input| closest_center(&input), press_distance: 5.0,
                    SortableList { items: names.clone(), direction: Direction::Vertical,
                        for id in names {
                            Row { key: "{id}", id: "{id}", can_drag: true, move_style: MoveStyle::Plain }
                        }
                    }
                }
            }
        }
    });
    page.rebuild_in_place();
    let mut texts = vec![dioxus_ssr::render(&page)];
    for _ in 0..3 {
        page.process_events();
        page.render_immediate(&mut dioxus::core::NoOpMutations);
        texts.push(dioxus_ssr::render(&page));
    }
    let rows: Vec<usize> = texts
        .iter()
        .map(|text| text.matches("<div").count())
        .collect();
    assert_eq!(rows, [3, 2, 1, 0]);
}
