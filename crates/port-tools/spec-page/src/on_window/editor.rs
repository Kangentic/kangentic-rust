//! Puts what the diff viewers know of themselves on `window.__portDiffViewers`. `scripts/port-spec/page-editor.mjs`
//! gives it to the specs in the words of monaco.
//!
//! Every answer is the viewer's own, and is asked for again each time. A line or a column counts from 1, as in both
//! editors, and the end of a range is the port's: the line after the last.

use std::rc::Rc;

use js_sys::{Array, Function, Object};
use kangentic_diff_editor::page::{DiffEditor, Side};
use kangentic_diff_editor::ranges::Position;
use kangentic_ui_changes::changes_pick_diff::PickLineChange;
use kangentic_ui_changes::live_viewers::{LiveViewers, Told, live_viewers};
use kangentic_ui_stores_board::screen::Screens;
use wasm_bindgen::prelude::*;

use super::{error, forever, put, throw_later};

struct Viewers {
    live: LiveViewers,
    screens: Screens,
}

impl Viewers {
    fn with<T>(&self, id: u32, run: impl FnOnce(&DiffEditor) -> T) -> Result<T, JsValue> {
        let _screens = self.screens.enter();
        let viewer = self.live.viewer(id);
        let viewer = viewer.ok_or_else(|| error("rig: this diff viewer is gone"))?;
        Ok(run(&viewer))
    }
}

fn side(is_modified: bool) -> Side {
    if is_modified {
        Side::Modified
    } else {
        Side::Original
    }
}

fn count(number: usize) -> JsValue {
    u32::try_from(number).unwrap_or(u32::MAX).into()
}

/// An `i64` would be a `BigInt` in the page.
fn pixels(number: i64) -> JsValue {
    i32::try_from(number).unwrap_or(i32::MAX).into()
}

fn list(items: impl IntoIterator<Item = JsValue>) -> JsValue {
    items.into_iter().collect::<Array>().into()
}

fn place(position: Position) -> [JsValue; 2] {
    [count(position.line), count(position.column)]
}

/// The change as `getLineChanges()` tells it, which the app itself needs too.
fn line_change(change: PickLineChange) -> JsValue {
    let told = Object::new();
    for (name, line) in [
        ("originalStartLineNumber", change.original_start_line_number),
        ("originalEndLineNumber", change.original_end_line_number),
        ("modifiedStartLineNumber", change.modified_start_line_number),
        ("modifiedEndLineNumber", change.modified_end_line_number),
    ] {
        put(&told, name, &count(line));
    }
    told.into()
}

fn line_changes(viewer: &DiffEditor) -> JsValue {
    match viewer.changes() {
        Some(changes) => list(changes.iter().map(|change| line_change(change.into()))),
        None => JsValue::NULL,
    }
}

fn visible_lines(viewer: &DiffEditor, side: Side) -> JsValue {
    let ranges = viewer.visible_lines(side);
    list(
        ranges
            .iter()
            .map(|lines| list([count(lines.start), count(lines.end)])),
    )
}

fn selection(viewer: &DiffEditor, side: Side) -> JsValue {
    let range = viewer.selection(side).range();
    list(place(range.start).into_iter().chain(place(range.end)))
}

fn is_comparing(viewer: &DiffEditor) -> bool {
    viewer.is_comparing()
}

fn font_family(viewer: &DiffEditor) -> String {
    viewer.font_family()
}

fn line_top(viewer: &DiffEditor, side: Side, line: usize) -> JsValue {
    pixels(viewer.line_top(side, line))
}

/// What the viewers tell by themselves goes to the one function that the page gives.
fn listen(live: &LiveViewers, hears: Function) {
    live.listen(move |id, told| {
        let what = match told {
            Told::Replaced => "replaced",
            Told::Compared => "compared",
        };
        if let Err(problem) = hears.call2(&JsValue::UNDEFINED, &id.into(), &what.into()) {
            throw_later(&problem);
        }
    });
}

type Reads = dyn Fn(u32, bool) -> Result<JsValue, JsValue>;
type ReadsLine = dyn Fn(u32, bool, usize) -> Result<JsValue, JsValue>;
type Focuses = dyn Fn(u32, bool) -> Result<(), JsValue>;
type Scrolls = dyn Fn(u32, bool, i32) -> Result<(), JsValue>;
type Selects = dyn Fn(u32, bool, usize, usize, usize, usize) -> Result<(), JsValue>;

type Read = fn(&DiffEditor, Side) -> JsValue;

fn show_answers(viewers: &Rc<Viewers>, shown: &Object) {
    let reads: [(&str, Read); 12] = [
        ("lineChanges", |viewer, _| line_changes(viewer)),
        ("isComparing", |viewer, _| is_comparing(viewer).into()),
        ("fontFamily", |viewer, _| font_family(viewer).into()),
        ("element", |viewer, side| viewer.element(side).into()),
        ("scrollTop", |viewer, side| {
            pixels(viewer.scroll_position(side).1)
        }),
        ("scrollHeight", |viewer, side| {
            pixels(viewer.scroll_height(side))
        }),
        ("lineCount", |viewer, side| count(viewer.line_count(side))),
        ("text", |viewer, side| viewer.text(side).into()),
        ("visibleLines", visible_lines),
        ("cursor", |viewer, side| list(place(viewer.cursor(side)))),
        ("selection", selection),
        ("wraps", |viewer, side| {
            viewer.sizes(side).wraps_at.is_some().into()
        }),
    ];
    for (name, read) in reads {
        let viewers = Rc::clone(viewers);
        let answer = move |id: u32, is_modified: bool| {
            viewers.with(id, |viewer| read(viewer, side(is_modified)))
        };
        put(shown, name, &forever(Closure::<Reads>::new(answer)));
    }

    let tops = Rc::clone(viewers);
    let top = move |id: u32, is_modified: bool, line: usize| {
        tops.with(id, |viewer| line_top(viewer, side(is_modified), line))
    };
    put(shown, "lineTop", &forever(Closure::<ReadsLine>::new(top)));

    let live = viewers.live.clone();
    let ids = move || list(live.ids().into_iter().map(JsValue::from));
    put(
        shown,
        "ids",
        &forever(Closure::<dyn Fn() -> JsValue>::new(ids)),
    );
}

fn show_acts(viewers: &Rc<Viewers>, shown: &Object) {
    let scrolls = Rc::clone(viewers);
    let scroll_to = move |id: u32, is_modified: bool, down: i32| {
        scrolls.with(id, |viewer| {
            viewer.scroll_to(side(is_modified), None, Some(down.into()))
        })
    };
    put(
        shown,
        "scrollTo",
        &forever(Closure::<Scrolls>::new(scroll_to)),
    );

    let selects = Rc::clone(viewers);
    let select = move |id: u32,
                       is_modified: bool,
                       line: usize,
                       column: usize,
                       to_line: usize,
                       to_column: usize| {
        let (from, to) = (
            Position::new(line, column),
            Position::new(to_line, to_column),
        );
        selects.with(id, |viewer| viewer.select(side(is_modified), from, to))
    };
    put(shown, "select", &forever(Closure::<Selects>::new(select)));

    let focuses = Rc::clone(viewers);
    let focus = move |id: u32, is_modified: bool| {
        focuses.with(id, |viewer| viewer.focus(side(is_modified)))
    };
    put(shown, "focus", &forever(Closure::<Focuses>::new(focus)));

    let live = viewers.live.clone();
    let hears = move |hears: Function| listen(&live, hears);
    put(
        shown,
        "listen",
        &forever(Closure::<dyn Fn(Function)>::new(hears)),
    );
}

/// Call it once, where the screens run.
pub fn show(window: &Object, screens: &Screens) {
    let viewers = Rc::new(Viewers {
        live: live_viewers(),
        screens: screens.clone(),
    });
    let shown = Object::new();
    show_answers(&viewers, &shown);
    show_acts(&viewers, &shown);
    put(window, "__portDiffViewers", &shown);
}
