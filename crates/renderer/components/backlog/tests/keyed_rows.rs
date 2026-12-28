//! The rows the Import dialog draws beside what `@tanstack/virtual-core` draws.

#![expect(
    clippy::expect_used,
    reason = "a step that does not read as expected fails its test"
)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_port_fixtures::load;
use kangentic_ui_backlog::keyed_rows::KeyedRows;
use kangentic_ui_common::virtual_rows::Scroller;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An element that is as high as a step says, and keeps where it was scrolled to.
#[derive(Default)]
struct FakeScroller {
    max: Cell<f64>,
    wrote: RefCell<Vec<f64>>,
}

impl Scroller for FakeScroller {
    fn max_offset(&self) -> f64 {
        self.max.get()
    }

    fn scroll_to(&self, offset: f64) {
        self.wrote.borrow_mut().push(offset);
    }
}

#[derive(Serialize)]
struct Shown {
    first: Option<usize>,
    starts: Vec<f64>,
    total: f64,
}

/// What the list did after a step.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Done {
    wrote: Vec<f64>,
    shown: Option<Shown>,
    is_told: bool,
}

fn read<Part: for<'part> Deserialize<'part>>(step: &Value, index: usize) -> Part {
    let part = step.get(index).cloned().expect("a part of a step");
    serde_json::from_value(part).expect("a part as the recorder writes it")
}

struct List {
    rows: KeyedRows,
    ids: Vec<u32>,
    outer: f64,
    is_attached: bool,
    scroller: FakeScroller,
}

impl List {
    fn draw(&mut self, step: &Value) -> (Option<Shown>, bool) {
        let (first, count, left_out): (u32, u32, u32) =
            (read(step, 1), read(step, 2), read(step, 3));
        let stays = |id: &u32| left_out == 0 || !id.is_multiple_of(left_out);
        self.ids = (first..first + count).filter(stays).collect();
        let ids = self.ids.iter().map(|id| Rc::from(id.to_string())).collect();
        let rows = self.rows.draw(ids);
        let shown = read::<bool>(step, 4).then(|| Shown {
            first: rows.first().map(|row| row.index),
            starts: rows.iter().map(|row| row.start).collect(),
            total: self.rows.total(),
        });
        let mut is_told = false;
        if !self.is_attached {
            is_told = self.rows.attach(self.outer, &self.scroller);
            self.is_attached = true;
        }
        (shown, self.rows.drawn(&self.scroller) || is_told)
    }

    fn place(&self, id: u32) -> usize {
        self.ids
            .iter()
            .position(|other| *other == id)
            .expect("a row of the list")
    }

    fn step(&mut self, step: &Value) -> Done {
        let set_max = |index| self.scroller.max.set(read(step, index));
        let mut shown = None;
        let is_told = match read::<String>(step, 0).as_str() {
            "draw" => {
                set_max(5);
                let is_told;
                (shown, is_told) = self.draw(step);
                is_told
            }
            "mount" => {
                set_max(3);
                let index = self.place(read(step, 1));
                self.rows.mounted(index, read(step, 2), &self.scroller)
            }
            "measure" => {
                set_max(2);
                let rows: Vec<(u32, f64)> = read(step, 1);
                let rows: Vec<_> = rows
                    .iter()
                    .map(|(id, height)| (self.place(*id), *height))
                    .collect();
                self.rows.measured(&rows, &self.scroller)
            }
            "outer" => {
                self.outer = read(step, 1);
                self.rows.resize_outer(self.outer)
            }
            kind => {
                set_max(2);
                self.rows
                    .scrolled(read(step, 1), kind == "scroll", &self.scroller)
            }
        };
        Done {
            wrote: self.scroller.wrote.take(),
            shown,
            is_told,
        }
    }
}

#[test]
fn a_long_list_draws_and_scrolls_as_the_original_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "keyed-rows") {
        let mut list = List {
            rows: KeyedRows::default(),
            ids: Vec::new(),
            outer: case.argument(0),
            is_attached: false,
            scroller: FakeScroller::default(),
        };
        let steps: Vec<Value> = case.argument(1);
        let done: Vec<Done> = steps.iter().map(|step| list.step(step)).collect();
        case.assert_returns(&done);
    }
}
