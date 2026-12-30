//! The list beside the library of the original, in a page made of numbers: `fixtures/record.ts`.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ops::Deref;
use std::rc::Rc;

use kangentic_port_fixtures::Case;
use kangentic_virtual_list::measured_rows::{self, MeasuredRows, Scroller};
use kangentic_virtual_list::virtual_list::{
    ListOptions, ListRow, ScrollPage, VirtualList, is_webkit,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

const FRAME_MS: f64 = 16.0;
const RESTS_AFTER_MS: f64 = 150.0;

#[derive(Deserialize, Default, Clone)]
struct World {
    estimates: Vec<f64>,
    heights: Vec<f64>,
    outer: f64,
    /// The page scrolls in steps of this size.
    pixel: f64,
    /// How far the element scrolls beyond the rows.
    #[serde(default)]
    tail: f64,
    /// How long a frame takes, when it is not `FRAME_MS`.
    tick: Option<f64>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
struct Listed {
    first: usize,
    count: usize,
    gone: Vec<usize>,
    top: bool,
    bottom: bool,
    paged: bool,
    /// The wheel turns while the page takes the rows.
    turns: bool,
    /// So far the page scrolls meanwhile.
    scrolls: Option<f64>,
}

struct Row {
    number: usize,
    key: String,
    estimate: f64,
}

impl ListRow for Row {
    fn key(&self) -> &str {
        &self.key
    }
    fn estimated_height(&self) -> f64 {
        self.estimate
    }
}

/// Rows that are the same only as long as nobody made new ones.
#[derive(Default, Clone)]
struct Shared(Rc<Vec<Rc<Row>>>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Deref for Shared {
    type Target = Vec<Rc<Row>>;

    fn deref(&self) -> &Vec<Rc<Row>> {
        &self.0
    }
}

/// Runs `check` on every case of a recording.
fn check(fixture: &str, check: impl Fn(&Case)) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        check(&case);
    }
}

fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("as the recorder writes it")
}

/// The element that scrolls.
#[derive(Default)]
struct Page {
    pixel: Cell<f64>,
    outer: Cell<f64>,
    content: Cell<f64>,
    tail: Cell<f64>,
    top: Cell<f64>,
    glide: Cell<Option<f64>>,
    has_scrolled: Cell<bool>,
    lines: RefCell<Vec<Value>>,
}

impl Page {
    fn note(&self, line: Value) {
        self.lines.borrow_mut().push(line);
    }

    fn limit(&self, top: f64) -> f64 {
        let pixel = self.pixel.get();
        ((top.max(0.0) / pixel).round() * pixel).min(self.max_offset())
    }

    fn move_to(&self, top: f64) {
        let next = self.limit(top);
        if self.top.replace(next) != next {
            self.has_scrolled.set(true);
        }
    }

    fn glide_on(&self) {
        let Some(glide) = self.glide.get() else {
            return;
        };
        let (end, top) = (self.limit(glide), self.top.get());
        let left = end - top;
        let to = if left.abs() < 4.0 {
            end
        } else {
            top + (left / 3.0).trunc()
        };
        if to == end {
            self.glide.set(None);
        }
        self.move_to(to);
    }
}

impl ScrollPage for Page {
    fn max_offset(&self) -> f64 {
        let height = self.content.get() + self.tail.get();
        height.max(self.outer.get()) - self.outer.get()
    }

    fn offset(&self) -> f64 {
        self.top.get()
    }

    fn scroll_to(&self, offset: f64, is_smooth: bool) {
        self.note(json!(["to", number(offset), is_smooth]));
        self.glide.set(is_smooth.then(|| self.limit(offset)));
        if !is_smooth {
            self.move_to(offset);
        }
    }
}

/// As JSON writes it: no zero after the point.
fn number(value: f64) -> Value {
    json!(kangentic_shared_types::Number::new(value))
}

#[derive(Clone, Copy, PartialEq)]
enum Waiting {
    Frame,
    FrameAtTop,
}

/// The component around the list.
#[derive(Default)]
struct Host {
    list: VirtualList<Shared>,
    world: World,
    listed: Listed,
    rows: Shared,
    page: Page,
    /// Whether the view tells of the wheel, which it does in WebKit alone.
    hears_wheel: bool,
    is_attached: bool,
    must_draw: bool,
    /// The first and the last row of the last drawing, and where each row between them stood in it.
    stood: Option<(usize, usize, Vec<Option<f64>>)>,
    /// The rows in the page, in the order they came, and their places.
    nodes: Vec<(usize, usize)>,
    /// The rows whose height the size watch tells in this frame, in the order it was asked.
    news: Vec<usize>,
    has_new_outer: bool,
    now: f64,
    rests_at: Option<f64>,
    wheel_rests_at: Option<f64>,
    /// What the list asked to be called for in the next frame, in the order it asked.
    waiting: Vec<Waiting>,
}

impl Host {
    /// Does what the list asks for.
    fn follow(&mut self) {
        let asks = self.list.take_asks();
        if asks.redraw && !asks.has_moved && !self.must_draw && self.list.is_scrolling() {
            // The view lets such a drawing wait, so no row that is drawn may have to move.
            let stood = self.stood.take();
            let stands = stood
                .as_ref()
                .map(|(first, last, _)| self.places(*first, *last));
            assert_eq!(stands, stood);
            self.stood = stood;
        }
        self.must_draw |= asks.redraw;
        if asks.frame_at_top {
            self.wait_for(Waiting::FrameAtTop);
        }
        if asks.frame {
            self.wait_for(Waiting::Frame);
        }
        if asks.wheel_rest {
            self.wheel_rests_at = Some(self.now + RESTS_AFTER_MS);
        }
        if asks.measure {
            self.news = self.nodes.iter().map(|(row, _)| *row).collect();
        }
    }

    /// Only the last call of a kind comes. One that was asked for before the element went comes too.
    fn wait_for(&mut self, next: Waiting) {
        self.waiting.retain(|waiting| *waiting != next);
        self.waiting.push(next);
    }

    fn places(&mut self, first: usize, last: usize) -> (usize, usize, Vec<Option<f64>>) {
        let start = |index| self.list.placed_item(index).map(|item| item.start);
        (first, last, (first..=last).map(start).collect())
    }

    fn draw(&mut self) {
        self.must_draw = false;
        let padding = |is_on: bool| if is_on { 48.0 } else { 0.0 };
        let options = ListOptions {
            padding_start: padding(self.listed.top),
            padding_end: padding(self.listed.bottom),
            keeps_place: self.listed.paged,
        };
        self.list.set_rows(self.rows.clone(), options);
        let drawn = self.list.drawn_rows();
        let start = drawn.and_then(|drawn| self.list.drawn_item(drawn.first));
        if let Some(drawn) = drawn {
            // Where the view stops a row is no longer one the library would draw.
            for index in 0..self.rows.len() {
                let is_drawn = (drawn.first..=drawn.last).contains(&index);
                assert_eq!(self.list.drawn_item(index).is_some(), is_drawn, "{index}");
            }
        }
        self.stood = drawn.map(|drawn| self.places(drawn.first, drawn.last));
        let total = self.list.total_size();
        self.page.note(json!([
            "drawn",
            drawn.map(|drawn| drawn.first),
            drawn.map(|drawn| drawn.last),
            start.map(|item| number(item.start)),
            number(total)
        ]));
        self.page.content.set(total);
        self.page.move_to(self.page.top.get());
        let drawn: BTreeMap<usize, usize> = drawn
            .map(|drawn| {
                (drawn.first..=drawn.last)
                    .map(|index| (self.rows[index].number, index))
                    .collect()
            })
            .unwrap_or_default();
        self.nodes.retain(|(row, _)| drawn.contains_key(row));
        self.news.retain(|row| drawn.contains_key(row));
        for (row, index) in &mut self.nodes {
            *index = drawn[row];
        }
        for (row, index) in drawn {
            if self.nodes.iter().all(|(known, _)| *known != row) {
                self.nodes.push((row, index));
                self.news.push(row);
                self.list
                    .row_mounted(index, self.world.heights[row], &self.page);
                self.follow();
            }
        }
        if !self.is_attached {
            self.is_attached = true;
            self.has_new_outer = true;
            self.list
                .attach(self.page.outer.get(), self.page.top.get(), &self.page);
        }
        if std::mem::take(&mut self.listed.turns) && self.hears_wheel {
            self.list.wheel_turned(&self.page);
        }
        if let Some(by) = self.listed.scrolls.take() {
            self.page.move_to(self.page.top.get() + by);
            self.page.has_scrolled.set(false);
            self.rests_at = Some(self.now + RESTS_AFTER_MS);
            self.list.scrolled(self.page.top.get(), true, &self.page);
        }
        self.list.after_draw(&self.page);
        self.follow();
    }

    fn draw_all(&mut self) {
        self.follow();
        for _ in 0..20 {
            if self.must_draw {
                self.draw();
            }
        }
    }

    fn frame(&mut self) {
        self.now += self.world.tick.unwrap_or(FRAME_MS);
        if self.rests_at.is_some_and(|at| at <= self.now) {
            self.rests_at = None;
            self.list.scrolled(self.page.top.get(), false, &self.page);
            self.draw_all();
        }
        if self.wheel_rests_at.is_some_and(|at| at <= self.now) {
            self.wheel_rests_at = None;
            self.list.wheel_rested(&self.page);
            self.draw_all();
        }
        self.page.glide_on();
        if self.page.has_scrolled.take() {
            self.rests_at = Some(self.now + RESTS_AFTER_MS);
            self.list.scrolled(self.page.top.get(), true, &self.page);
            self.draw_all();
        }
        for waiting in std::mem::take(&mut self.waiting) {
            match waiting {
                Waiting::Frame => self.list.frame(self.now, &self.page),
                Waiting::FrameAtTop => self.list.frame_at_top(&self.page),
            }
            self.follow();
        }
        self.draw_all();
        if std::mem::take(&mut self.has_new_outer) {
            self.list.resize_outer(self.page.outer.get());
        }
        self.draw_all();
        let news = std::mem::take(&mut self.news);
        let place = |row: &usize| self.nodes.iter().find(|(known, _)| known == row);
        let changed: Vec<(usize, f64)> = news
            .iter()
            .filter_map(place)
            // The view rounds what its size watch tells, where the library does it itself.
            .map(|(row, index)| (*index, self.world.heights[*row].round()))
            .collect();
        self.list.measured(&changed, &self.page);
        self.draw_all();
    }

    fn step(&mut self, name: &str, values: &[Value]) {
        match name {
            "list" => {
                self.listed = read(&values[0]);
                let rows = self.listed.first..self.listed.first + self.listed.count;
                let rows = rows.filter(|row| !self.listed.gone.contains(row));
                let rows = rows.map(|number| Row {
                    number,
                    key: format!("row-{number}"),
                    estimate: self.world.estimates[number],
                });
                self.rows = Shared(Rc::new(rows.map(Rc::new).collect()));
                self.draw();
                self.draw_all();
            }
            "user" | "push" => {
                self.page.glide.set(None);
                self.page.move_to(
                    self.page.top.get() + values[0].as_f64().expect("as the recorder writes it"),
                );
                if name == "user" {
                    self.frame();
                }
            }
            "replace" => {
                self.step("away", values);
                self.step("back", values);
            }
            "away" => {
                self.list.detach();
                self.page.glide.set(None);
                self.page.top.set(0.0);
                self.page.has_scrolled.set(false);
                (self.rests_at, self.wheel_rests_at) = (None, None);
            }
            "back" => {
                self.list
                    .attach(self.page.outer.get(), self.page.top.get(), &self.page);
                self.list.after_draw(&self.page);
                self.has_new_outer = true;
                self.news = self.nodes.iter().map(|(row, _)| *row).collect();
                self.draw_all();
            }
            "guess" => {
                let row: usize = read(&values[0]);
                self.world.estimates[row] = read(&values[1]);
            }
            "wheel" => {
                if self.hears_wheel {
                    self.list.wheel_turned(&self.page);
                }
                self.draw_all();
                self.page.glide.set(None);
                self.page.move_to(
                    self.page.top.get() + values[0].as_f64().expect("as the recorder writes it"),
                );
                self.frame();
            }
            "bounce" => {
                let beyond = values[0].as_f64().expect("as the recorder writes it");
                self.page.glide.set(None);
                let end = if beyond < 0.0 {
                    0.0
                } else {
                    self.page.max_offset()
                };
                self.page.top.set(end + beyond);
                self.page.has_scrolled.set(true);
                self.frame();
            }
            "frames" => (0..values[0].as_u64().expect("as the recorder writes it"))
                .for_each(|_| self.frame()),
            "end" => {
                self.list
                    .scroll_to_end(values[0] == true, self.now, &self.page);
                // The library calls its timer off here. The list only does nothing when it comes.
                self.wheel_rests_at = None;
                self.follow();
            }
            "grow" => {
                let row = read(&values[0]);
                self.world.heights[row] = read(&values[1]);
                let is_in_page = self.nodes.iter().any(|(known, _)| *known == row);
                if is_in_page && !self.news.contains(&row) {
                    self.news.push(row);
                }
            }
            "outer" => {
                self.page.outer.set(read(&values[0]));
                self.page.move_to(self.page.top.get());
                self.has_new_outer = true;
            }
            other => {
                assert_eq!(other, "at");
                let item = self.list.item_at_offset(read(&values[0]));
                let item =
                    item.map(|item| json!([item.index, number(item.start), number(item.size)]));
                self.page.note(json!(["item", item]));
            }
        }
    }
}

#[test]
fn scrolls_as_the_library_does() {
    plays("virtual-list");
}

/// Where a write is held back while the wheel turns.
#[test]
fn scrolls_as_the_library_does_in_webkit() {
    plays("virtual-list-in-webkit");
}

/// Else the pager would ask for the next page of history right away.
#[test]
fn the_reader_is_not_at_the_top_while_a_write_is_held_back() {
    let mut host = Host {
        hears_wheel: true,
        ..Host::default()
    };
    host.world.estimates = vec![100.0; 40];
    host.world.heights = vec![100.0; 40];
    host.page.outer.set(300.0);
    host.page.pixel.set(1.0);
    let listed = |first: usize, turns: bool| json!({ "first": first, "count": 40 - first, "paged": true, "turns": turns });
    host.step("list", &[listed(20, false)]);
    host.step("frames", &[json!(5)]);
    assert!(host.list.reader_offset(&host.page).abs() < 1.0);
    host.step("list", &[listed(10, true)]);
    assert!(host.page.offset().abs() < 1.0);
    assert!((host.list.reader_offset(&host.page) - 1000.0).abs() < 1.0);
}

/// The page can tell of a row before the list was drawn with it, or after it is gone.
#[test]
fn a_row_can_be_told_of_too_early_and_too_late() {
    let mut host = Host::default();
    host.world.estimates = vec![100.0; 40];
    host.world.heights = vec![100.0; 40];
    host.page.outer.set(300.0);
    host.page.pixel.set(1.0);
    host.step("list", &[json!({ "first": 0, "count": 3 })]);
    host.list.row_mounted(3, 500.0, &host.page);
    host.list.measured(&[(3, 500.0)], &host.page);
    assert!((host.list.total_size() - 300.0).abs() < f64::EPSILON);
    let row = |number: usize| Row {
        number,
        key: format!("row-{number}"),
        estimate: 100.0,
    };
    let rows = Shared(Rc::new((0..6).map(row).map(Rc::new).collect()));
    host.list.set_rows(rows, ListOptions::default());
    host.list.measured(&[(5, 70.0)], &host.page);
    assert!((host.list.total_size() - 570.0).abs() < f64::EPSILON);
}

/// The view shows no list while there is no row, so nobody can ask for its end. The library would remember it.
#[test]
fn a_list_with_no_rows_has_no_end_to_go_to() {
    let mut host = Host::default();
    host.page.outer.set(300.0);
    host.page.pixel.set(1.0);
    host.step("list", &[json!({ "count": 0 })]);
    host.page.lines.take();
    host.step("end", &[json!(false)]);
    assert_eq!(host.page.lines.take(), Vec::<Value>::new());
    assert!(host.waiting.is_empty());
}

/// The rows the list did not measure while it glided are measured, also when it glided twice before anybody asked.
#[test]
fn what_the_list_asks_for_stays_asked_until_it_is_taken() {
    let mut host = Host::default();
    host.world.estimates = vec![100.0; 40];
    host.world.heights = vec![100.0; 40];
    host.page.outer.set(300.0);
    host.page.pixel.set(1.0);
    host.step("list", &[json!({ "count": 40 })]);
    host.step("frames", &[json!(12)]);
    assert!(!host.list.take_asks().measure);
    for _ in 0..2 {
        host.list.scroll_to_end(true, host.now, &host.page);
        host.list.detach();
        host.list.attach(300.0, 0.0, &host.page);
    }
    assert!(host.list.take_asks().measure);
    assert!(!host.list.take_asks().measure);
}

#[test]
fn knows_webkit() {
    check("is-webkit", |case| {
        let user_agent: String = case.argument(0);
        case.assert_returns(&is_webkit(&user_agent));
    });
}

fn plays(name: &str) {
    check(name, |case| {
        let mut host = Host {
            world: case.argument(0),
            hears_wheel: name == "virtual-list-in-webkit",
            ..Host::default()
        };
        host.page.outer.set(host.world.outer);
        host.page.pixel.set(host.world.pixel);
        host.page.tail.set(host.world.tail);
        let steps: Vec<Vec<Value>> = case.argument(1);
        let answers = steps.iter().map(|step| {
            let (name, values) = step.split_first().expect("as the recorder writes it");
            host.step(name.as_str().expect("as the recorder writes it"), values);
            json!([
                number(host.page.top.get()),
                number(host.list.offset()),
                host.list.is_scrolling(),
                host.page.lines.take()
            ])
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

/// An element that counts how often it hears that a height is no number.
#[derive(Default)]
struct Hears(Cell<usize>);

impl ScrollPage for Hears {
    fn max_offset(&self) -> f64 {
        0.0
    }

    fn offset(&self) -> f64 {
        0.0
    }

    fn scroll_to(&self, _: f64, _: bool) {}

    fn height_unknown(&self) {
        self.0.set(self.0.get() + 1);
    }
}

impl Scroller for Hears {
    fn max_offset(&self) -> f64 {
        0.0
    }

    fn scroll_to(&self, _: f64) {}

    fn height_unknown(&self) {
        self.0.set(self.0.get() + 1);
    }
}

#[derive(Default)]
struct Even(Vec<f64>);

impl measured_rows::Rows for Even {
    type Key = usize;
    const OVERSCAN: usize = 1;
    const DRAWS_FOR_SCROLL: bool = false;

    fn count(&self) -> usize {
        self.0.len()
    }

    fn key(&self, index: usize) -> Cow<'_, usize> {
        Cow::Owned(index)
    }

    fn estimated_height(&self, index: usize) -> f64 {
        self.0[index]
    }
}

/// Telling is up to the page. One that does not care gets the same drawing as before.
#[test]
fn a_page_that_does_not_hear_of_such_a_height_is_drawn_for_all_the_same() {
    let page = Quiet::default();
    let rows = (0..3).map(|number| Row {
        number,
        key: number.to_string(),
        estimate: 20.0,
    });
    let mut list = VirtualList::default();
    list.set_rows(
        Shared(Rc::new(rows.map(Rc::new).collect())),
        ListOptions::default(),
    );
    list.attach(100.0, 0.0, &page);
    list.measured(&[(1, f64::NAN)], &page);
    let scrolls = page.0.get();
    // This lays the rows out, so the drawing below finds that they have no end.
    assert!(list.total_size() <= 0.0, "no row has a place");
    list.after_draw(&page);
    assert_eq!(page.0.get(), scrolls, "nothing is scrolled for it");

    let quiet = Quiet::default();
    let mut rows = MeasuredRows::<Even>::default();
    rows.draw(Even(vec![20.0, f64::NAN, 20.0]));
    assert!(!rows.total_size().is_finite());
    rows.attach(100.0, &quiet);
    let scrolls = quiet.0.get();
    rows.drawn(&quiet);
    assert_eq!(quiet.0.get(), scrolls, "nothing is scrolled for it");
}

/// An element that says nothing of a height, and counts how often it is scrolled.
#[derive(Default)]
struct Quiet(Cell<usize>);

impl ScrollPage for Quiet {
    fn max_offset(&self) -> f64 {
        0.0
    }

    fn offset(&self) -> f64 {
        0.0
    }

    fn scroll_to(&self, _: f64, _: bool) {
        self.0.set(self.0.get() + 1);
    }
}

impl Scroller for Quiet {
    fn max_offset(&self) -> f64 {
        0.0
    }

    fn scroll_to(&self, _: f64) {
        self.0.set(self.0.get() + 1);
    }
}

/// Every row after such a one has no place, so the list is empty and nobody would know why.
#[test]
fn a_height_that_is_no_number_is_told_at_the_next_drawing() {
    for (height, told) in [(20.0, 0), (0.0, 0), (f64::NAN, 1), (f64::INFINITY, 1)] {
        let page = Hears::default();
        let rows = (0..3).map(|number| Row {
            number,
            key: number.to_string(),
            estimate: 20.0,
        });
        let mut list = VirtualList::default();
        list.set_rows(
            Shared(Rc::new(rows.map(Rc::new).collect())),
            ListOptions::default(),
        );
        list.attach(100.0, 0.0, &page);
        list.total_size();
        list.after_draw(&page);
        assert_eq!(page.0.get(), 0);
        list.measured(&[(1, height)], &page);
        list.total_size();
        list.after_draw(&page);
        assert_eq!(
            page.0.get(),
            told,
            "a list that is scrolled to a row: {height}"
        );

        let page = Hears::default();
        let mut rows = MeasuredRows::<Even>::default();
        rows.draw(Even(vec![20.0, height, 20.0]));
        rows.total_size();
        rows.attach(100.0, &page);
        rows.drawn(&page);
        assert_eq!(page.0.get(), told, "a table: {height}");
    }
}
