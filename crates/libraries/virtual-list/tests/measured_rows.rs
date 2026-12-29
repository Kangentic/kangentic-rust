//! The rows of a table, the Import dialog and the monitor beside the library of the original, after each thing the page
//! tells them: `fixtures/measured-rows.ts`.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};

use kangentic_port_fixtures::{Case, load};
use kangentic_virtual_list::measured_rows::{MeasuredRows, Rows, Scroller};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// An element that scrolls as far as a step says, and keeps where it was scrolled to.
#[derive(Default)]
struct Element {
    max: Cell<f64>,
    wrote: RefCell<Vec<f64>>,
}

impl Scroller for Element {
    fn max_offset(&self) -> f64 {
        self.max.get()
    }

    fn scroll_to(&self, offset: f64) {
        self.wrote.borrow_mut().push(offset);
    }
}

/// Rows that know themselves by these ids.
trait Listed: Rows<Key = u32> + From<Vec<u32>> {}
impl<Kind: Rows<Key = u32> + From<Vec<u32>>> Listed for Kind {}

macro_rules! rows {
    ($name:ident, $overscan:literal, $draws_for_scroll:literal, $estimate:expr $(, $is_same:item)?) => {
        #[derive(Default)]
        struct $name(Vec<u32>);

        impl From<Vec<u32>> for $name {
            fn from(ids: Vec<u32>) -> Self {
                Self(ids)
            }
        }

        impl Rows for $name {
            type Key = u32;
            const OVERSCAN: usize = $overscan;
            const DRAWS_FOR_SCROLL: bool = $draws_for_scroll;

            fn count(&self) -> usize {
                self.0.len()
            }

            fn key(&self, index: usize) -> Cow<'_, u32> {
                Cow::Borrowed(&self.0[index])
            }

            fn estimated_height(&self, index: usize) -> f64 {
                let estimate: fn(u32) -> f64 = $estimate;
                estimate(self.0[index])
            }

            $($is_same)?
        }
    };
}

// A table with the same rows is not laid out again.
rows!(
    Table,
    10,
    true,
    |_| 45.0,
    fn is_same(&self, other: &Self) -> bool {
        self.0 == other.0
    }
);
rows!(Dialog, 10, true, |_| 64.0);
rows!(Monitor, 6, false, |id| [36.0, 72.0, 120.0]
    [(id % 3) as usize]);

#[derive(Serialize)]
struct Shown {
    first: Option<usize>,
    starts: Vec<f64>,
    total: Option<f64>,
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

struct List<Kind: Listed> {
    rows: MeasuredRows<Kind>,
    ids: Vec<u32>,
    outer: f64,
    /// Where the element that comes with the next drawing is scrolled to.
    comes_at: Option<f64>,
    element: Element,
}

impl<Kind: Listed> List<Kind> {
    fn draw(&mut self, step: &Value) -> (Shown, bool) {
        let (first, count, left_out, is_turned): (u32, u32, u32, bool) = read(step, 1);
        let stays = |id: &u32| left_out == 0 || !id.is_multiple_of(left_out);
        self.ids = (first..first + count).filter(stays).collect();
        if is_turned {
            self.ids.reverse();
        }
        let drawn = self.rows.draw(Kind::from(self.ids.clone()));
        let drawn_rows = drawn.into_iter().flat_map(|drawn| drawn.first..=drawn.last);
        let shown = Shown {
            first: drawn.map(|drawn| drawn.first),
            starts: drawn_rows.map(|index| self.rows.start(index)).collect(),
            total: read::<bool>(step, 2).then(|| self.rows.total_size()),
        };
        let is_told = match self.comes_at.take() {
            Some(offset) if offset > 0.0 => self.rows.attach_at(self.outer, offset, &self.element),
            Some(_) => self.rows.attach(self.outer, &self.element),
            None => false,
        };
        (shown, self.rows.drawn(&self.element) || is_told)
    }

    fn place(&self, id: u32) -> usize {
        let place = self.ids.iter().position(|other| *other == id);
        place.expect("a row of the list")
    }

    fn step(&mut self, step: &Value) -> Done {
        let set_max = |index| self.element.max.set(read(step, index));
        let mut shown = None;
        let is_told = match read::<String>(step, 0).as_str() {
            "draw" => {
                set_max(3);
                let (drawn, is_told) = self.draw(step);
                shown = Some(drawn);
                is_told
            }
            "mount" => {
                set_max(3);
                let index = self.place(read(step, 1));
                self.rows.mounted(index, read(step, 2), &self.element)
            }
            "measure" => {
                set_max(2);
                let rows: Vec<(u32, f64)> = read(step, 1);
                let rows = rows.iter().map(|(id, height)| (self.place(*id), *height));
                let rows: Vec<_> = rows.collect();
                self.rows.measured(&rows, &self.element)
            }
            "outer" => {
                self.outer = read(step, 1);
                self.rows.resize_outer(self.outer)
            }
            "element" => {
                self.comes_at = Some(read(step, 1));
                self.outer = read(step, 2);
                false
            }
            kind => {
                set_max(2);
                let is_scrolling = kind == "scroll";
                self.rows
                    .scrolled(read(step, 1), is_scrolling, &self.element)
            }
        };
        Done {
            wrote: self.element.wrote.take(),
            shown,
            is_told,
        }
    }
}

fn play<Kind: Listed>(case: &Case) {
    let mut list = List::<Kind> {
        rows: MeasuredRows::default(),
        ids: Vec::new(),
        outer: case.argument(1),
        comes_at: Some(0.0),
        element: Element::default(),
    };
    let steps: Vec<Value> = case.argument(2);
    let done: Vec<Done> = steps.iter().map(|step| list.step(step)).collect();
    case.assert_returns(&done);
}

#[test]
fn draws_and_scrolls_as_the_library_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "measured-rows") {
        match case.argument::<String>(0).as_str() {
            "table" => play::<Table>(&case),
            "dialog" => play::<Dialog>(&case),
            _ => play::<Monitor>(&case),
        }
    }
}

/// The page can tell of a row that the last drawing left out.
#[test]
fn a_row_that_is_gone_changes_nothing() {
    let (mut rows, element) = (MeasuredRows::<Dialog>::default(), Element::default());
    rows.draw(Dialog(vec![1, 2]));
    rows.attach(300.0, &element);
    assert!(!rows.mounted(2, 500.0, &element));
    assert!(!rows.measured(&[(2, 500.0)], &element));
    assert!(rows.measured(&[(2, 500.0), (1, 70.0)], &element));
    assert!((rows.total_size() - 134.0).abs() < f64::EPSILON);
}
