//! What is drawn, against what the original's WebGL drawing did with the same cells.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use kangentic_port_fixtures::{Case, load};
use kangentic_shared_domain::terminal::wcwidth_v11;
use kangentic_terminal_view::draw::atlas::{Atlas, Glyph, Glyphs, Text};
use kangentic_terminal_view::draw::blink::{Blink, IDLE, Step};
use kangentic_terminal_view::draw::cells::Paint;
use kangentic_terminal_view::draw::color::{Color, Colors, Theme};
use kangentic_terminal_view::draw::glyph::Style;
use kangentic_terminal_view::draw::pen::{Font, Pattern, Pen};
use kangentic_terminal_view::draw::scene::{
    CursorShape, FindColors, Rect, Scene, Setting, read_quad, read_rect,
};
use kangentic_terminal_view::draw::size::CellSize;
use kangentic_terminal_view::input::compose::TextBox;
use kangentic_terminal_view::input::{Held, Platform};
use kangentic_terminal_view::links::Link;
use kangentic_terminal_view::model::{CursorStyle, Dirty, Options, Terminal};
use kangentic_terminal_view::select::Point;
use kangentic_terminal_view::view::{Effect, MouseEvent, Timer, View};
use serde::Deserialize;
use serde_json::{Value, json};

/// As `Look` in `fixtures/draw.ts`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Look {
    letter: (f64, f64),
    size: f64,
    ratio: f64,
    line_height: f64,
    spacing: f64,
}

impl Look {
    fn cell(&self) -> CellSize {
        let (width, height) = self.letter;
        CellSize::new(width, height, self.ratio, self.line_height, self.spacing)
    }

    fn style(&self) -> Style {
        Style {
            family: "Mono".to_owned(),
            size: self.size,
            weight: "400".to_owned(),
            bold_weight: "700".to_owned(),
            cell: self.cell(),
            colors: Colors::from(&theme()),
        }
    }
}

/// As `THEME` in `fixtures/draw.ts`.
pub(super) fn theme() -> Theme {
    let color = |text: &str| Color::parse(text).unwrap();
    Theme {
        foreground: color("#e4e4e7"),
        background: color("#0c0c0c"),
        cursor: color("#f0e0d0"),
        cursor_accent: color("#0c0c0c"),
        selection: color("rgba(58, 130, 246, 0.35)"),
        selection_inactive: Some(color("rgba(90, 90, 90, 0.5)")),
        selection_foreground: None,
        palette: [
            "#18181b", "#C50F1F", "#13A10E", "#C19C00", "#0037DA", "#881798", "#3A96DD", "#CCCCCC",
            "#767676", "#E74856", "#16C60C", "#F9F1A5", "#3B78FF", "#B4009E", "#61D6D6", "#F2F2F2",
        ]
        .map(color),
    }
}

/// Runs every case before it fails, so one look shows how many differ.
fn compare(fixture: &str, act: impl Fn(&Case) -> Value + std::panic::RefUnwindSafe) {
    let cases = load(env!("CARGO_MANIFEST_DIR"), fixture);
    let failed = cases
        .iter()
        .filter(|case| std::panic::catch_unwind(|| case.assert_returns(&act(case))).is_err())
        .count();
    assert_eq!(failed, 0, "of {} cases", cases.len());
}

#[test]
fn sizes_cells_as_the_original() {
    compare("cell-sizes", |case| {
        let cell = case.argument::<Look>(0).cell();
        let (columns, rows) = case.argument(1);
        json!({
            "cell": [cell.cell_width, cell.cell_height],
            "char": [cell.char_width, cell.char_height, cell.char_left, cell.char_top],
            "page": cell.on_page(columns, rows),
            "onPage": cell.cell_on_page(),
        })
    });
}

/// Thousandths, rounded as JavaScript does.
fn place(numbers: &[f64]) -> String {
    let numbers: Vec<String> = numbers
        .iter()
        .map(|number| ((number * 1000.0 + 0.5).floor() as i64).to_string())
        .collect();
    numbers.join(",")
}

fn hex(color: Color) -> String {
    format!("{:08x}", color.0)
}

#[derive(Clone)]
struct State {
    fill: String,
    stroke: String,
    line_width: f64,
    is_square: bool,
    dash: String,
    font: String,
    clips: String,
}

/// Writes the same marks as `Canvas2d` in `fixtures/draw.ts`.
struct Marks {
    marks: Rc<RefCell<Vec<String>>>,
    picture: [i64; 5],
    size: (u32, u32),
    behind: Color,
    state: State,
    saved: Vec<State>,
    path: Vec<String>,
    last_clips: String,
}

impl Marks {
    fn new(marks: Rc<RefCell<Vec<String>>>, picture: [i64; 5]) -> Self {
        Self {
            marks,
            picture,
            size: (1, 1),
            behind: Color(0xFF),
            state: State {
                fill: "000000ff".to_owned(),
                stroke: "000000ff".to_owned(),
                line_width: 1.0,
                is_square: false,
                dash: String::new(),
                font: String::new(),
                clips: String::new(),
            },
            saved: Vec::new(),
            path: Vec::new(),
            last_clips: String::new(),
        }
    }

    fn mark(&mut self, text: String) {
        let mut marks = self.marks.borrow_mut();
        if self.state.clips != self.last_clips {
            marks.push(format!("in{}", self.state.clips));
            self.last_clips.clone_from(&self.state.clips);
        }
        marks.push(text);
    }

    fn step(&mut self, name: &str, numbers: &[f64]) {
        self.path.push(format!("{name}{}", place(numbers)));
    }

    fn lines(&self) -> String {
        let State {
            stroke,
            line_width,
            is_square,
            dash,
            ..
        } = &self.state;
        let square = if *is_square { " square" } else { "" };
        format!("{stroke} {}{square}{dash}", place(&[*line_width]))
    }
}

impl Pen for Marks {
    fn width(&self) -> u32 {
        self.size.0
    }

    fn height(&self) -> u32 {
        self.size.1
    }

    fn grow(&mut self, width: u32, height: u32) {
        self.size = (width, height);
    }

    fn save(&mut self) {
        self.saved.push(self.state.clone());
    }

    fn restore(&mut self) {
        self.state = self.saved.pop().unwrap();
    }

    fn cover(&mut self, color: Color) {
        self.behind = color;
        self.set_fill(color);
        self.mark(format!("cover {}", hex(color)));
    }

    fn set_fill(&mut self, color: Color) {
        self.state.fill = hex(color);
    }

    fn set_stroke(&mut self, color: Color) {
        self.state.stroke = hex(color);
    }

    fn stroke_as_fill(&mut self) {
        self.state.stroke.clone_from(&self.state.fill);
    }

    fn line_width(&self) -> f64 {
        self.state.line_width
    }

    fn set_line_width(&mut self, width: f64) {
        self.state.line_width = width;
    }

    fn set_square_ends(&mut self) {
        self.state.is_square = true;
    }

    fn set_dash(&mut self, lengths: &[f64]) {
        self.state.dash = format!(" dash{}", place(lengths));
    }

    fn fill_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        let fill = &self.state.fill;
        let is_whole =
            [x, y, width, height] == [0.0, 0.0, f64::from(self.size.0), f64::from(self.size.1)];
        let text = if is_whole {
            format!("cover {fill}")
        } else {
            format!("rect {fill} {}", place(&[x, y, width, height]))
        };
        self.mark(text);
    }

    fn fill_pattern(&mut self, pattern: Pattern, color: Color, shift: (f64, f64), area: [f64; 4]) {
        let pixels: String = pattern
            .cover
            .iter()
            .map(|cover| {
                if *cover == 0 {
                    "-".to_owned()
                } else {
                    hex(color)
                }
            })
            .collect();
        let (x, y) = (-(shift.0 as i32), -(shift.1 as i32));
        self.state.fill = format!("dots{}:{pixels}@{x},{y}", pattern.width);
        let [x, y, width, height] = area;
        self.fill_rect(x, y, width, height);
    }

    fn clip_rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.state.clips += &format!(" [R{}]", place(&[x, y, width, height]));
    }

    fn begin(&mut self) {
        self.path.clear();
    }

    fn move_to(&mut self, x: f64, y: f64) {
        self.step("M", &[x, y]);
    }

    fn line_to(&mut self, x: f64, y: f64) {
        self.step("L", &[x, y]);
    }

    fn quadratic_to(&mut self, control: (f64, f64), to: (f64, f64)) {
        self.step("Q", &[control.0, control.1, to.0, to.1]);
    }

    fn cubic_to(&mut self, first: (f64, f64), second: (f64, f64), to: (f64, f64)) {
        self.step("C", &[first.0, first.1, second.0, second.1, to.0, to.1]);
    }

    fn ellipse(
        &mut self,
        center: (f64, f64),
        radii: (f64, f64),
        angles: (f64, f64),
        is_backwards: bool,
    ) {
        let numbers = [center.0, center.1, radii.0, radii.1, angles.0, angles.1];
        let backwards = if is_backwards { "b" } else { "" };
        self.path.push(format!("E{}{backwards}", place(&numbers)));
    }

    fn close(&mut self) {
        self.path.push("Z".to_owned());
    }

    fn fill(&mut self) {
        self.mark(format!("fill {} {}", self.state.fill, self.path.join(" ")));
    }

    fn stroke(&mut self) {
        self.mark(format!("stroke {} {}", self.lines(), self.path.join(" ")));
    }

    fn clip(&mut self) {
        self.state.clips += &format!(" [{}]", self.path.join(" "));
    }

    fn set_font(&mut self, font: &Font<'_>, size: f64) {
        let italic = if font.is_italic { "italic " } else { "" };
        self.state.font = format!(
            "{italic}{} {size}px {} ideographic",
            font.weight, font.family
        );
    }

    fn fill_text(&mut self, text: &str, x: f64, y: f64) {
        let State { fill, font, .. } = &self.state;
        self.mark(format!("text {fill} {font} {} {text}", place(&[x, y])));
    }

    fn stroke_text(&mut self, text: &str, x: f64, y: f64) {
        let font = &self.state.font;
        self.mark(format!(
            "edge {} {font} {} {text}",
            self.lines(),
            place(&[x, y])
        ));
    }

    fn has_descent(&mut self, text: &str) -> bool {
        text.contains(['g', 'j', 'p', 'q', 'y', '_'])
    }

    fn pixels(&mut self, left: u32, top: u32, width: u32, height: u32) -> Vec<u8> {
        let [box_left, box_top, box_width, box_height, delta] = self.picture;
        let behind = self.behind.channels();
        let mut pixels = Vec::new();
        for y in i64::from(top)..i64::from(top + height) {
            for x in i64::from(left)..i64::from(left + width) {
                let is_inside = (box_left..box_left + box_width).contains(&x)
                    && (box_top..box_top + box_height).contains(&y);
                let delta = if is_inside { delta as u8 } else { 0 };
                pixels.extend([0, 1, 2].map(|index| behind[index].wrapping_add(delta)));
                pixels.push(0xFF);
            }
        }
        pixels
    }
}

/// As `short` in `fixtures/draw.ts`.
fn short(text: &str, longest: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= longest {
        return text.to_owned();
    }
    let hash = units.iter().fold(0x811C_9DC5_u32, |hash, unit| {
        (hash ^ u32::from(*unit)).wrapping_mul(0x0100_0193)
    });
    format!("{} long, {hash:x}", units.len())
}

fn draw_glyphs(case: &Case) -> Value {
    let marks = Rc::new(RefCell::new(Vec::new()));
    let style = case.argument::<Look>(0).style();
    let mut atlas = Atlas::new(Marks::new(Rc::clone(&marks), case.argument(1)), style);
    let longest = case.argument(3);
    let texts: Vec<(String, u32, u32, u32)> = case.argument(2);
    let drawn = texts.iter().map(|(text, bg, fg, ext)| {
        // Two cells of one case can be the same, and the original draws each here.
        atlas.clear();
        marks.borrow_mut().clear();
        let cells = text
            .chars()
            .map(|letter| u32::from(wcwidth_v11(letter)))
            .sum();
        let mut letters = text.chars();
        let letter = letters.next().unwrap();
        let shown = if letters.next().is_none() {
            Text::One(letter)
        } else {
            Text::Joined(text)
        };
        let paint = Paint {
            bg: *bg,
            fg: *fg,
            ext: *ext,
        };
        let glyph = atlas.glyph(shown, cells, paint);
        let marks = short(&marks.borrow().join("; "), longest);
        format!(
            "{marks} > {},{},{},{}",
            glyph.width, glyph.height, glyph.left, glyph.top
        )
    });
    drawn.collect()
}

#[test]
fn draws_lines_boxes_and_blocks_as_the_original() {
    compare("own-glyphs", draw_glyphs);
}

#[test]
fn draws_letters_in_every_style_as_the_original() {
    compare("styled-glyphs", draw_glyphs);
}

/// xterm merges its images when they are full. The port empties them, so there is nothing to compare with.
#[test]
fn keeps_every_glyph_apart_when_the_atlas_is_full() {
    let look = Look {
        letter: (60.0, 110.0),
        size: 90.0,
        ratio: 1.0,
        line_height: 1.0,
        spacing: 0.0,
    };
    let marks = Marks::new(Rc::new(RefCell::new(Vec::new())), [4, 4, 100, 100, 120]);
    let mut atlas = Atlas::new(marks, look.style());
    let first = atlas.layout();
    let mut layout = first;
    let mut placed = Vec::new();
    for number in 0..500_u32 {
        let paint = Paint {
            bg: (3 << 24) | (number << 4),
            ..Paint::default()
        };
        let glyph = atlas.glyph(Text::One('W'), 1, paint);
        assert_eq!((glyph.width, glyph.height), (100, 100));
        if atlas.layout() != layout {
            layout = atlas.layout();
            placed.clear();
        }
        placed.push((number, glyph));
        assert_eq!(atlas.glyph(Text::One('W'), 1, paint), glyph);
    }
    assert_ne!(layout, first);
    for (number, glyph) in placed {
        let [_, _, green, blue] = (number << 4).to_be_bytes();
        let expected = [120, green.wrapping_add(120), blue.wrapping_add(120), 0xFF];
        let page = &atlas.pages()[usize::from(glyph.page)];
        for y in [glyph.y, glyph.y + 99] {
            let row = page.pixels((y.into(), u32::from(y) + 1));
            let pixels = row.as_chunks::<4>().0;
            let own = &pixels[usize::from(glyph.x)..usize::from(glyph.x) + 100];
            assert!(own.iter().all(|pixel| *pixel == expected), "glyph {number}");
        }
    }
}

/// Hands out glyphs of made-up sizes, as `named` in `fixtures/draw.ts`.
struct Named {
    names: Vec<String>,
}

impl Glyphs for Named {
    fn glyph(&mut self, text: Text<'_>, _cells: u32, paint: Paint) -> Glyph {
        let text = match text {
            Text::One(letter) => letter.to_string(),
            Text::Joined(text) => text.to_owned(),
        };
        let name = format!("{text} {:x} {:x} {:x}", paint.bg, paint.fg, paint.ext);
        let known = self.names.iter().position(|known| *known == name);
        let index = known.unwrap_or_else(|| {
            self.names.push(name);
            self.names.len() - 1
        });
        if text == " " && paint.ext == 0 {
            return Glyph::default();
        }
        let unit = text.encode_utf16().last().unwrap();
        Glyph {
            page: 0,
            x: 0,
            y: u16::try_from(index).unwrap(),
            width: 6 + unit % 5,
            height: 12,
            left: (unit % 4).cast_signed() - 1,
            top: (unit % 3).cast_signed(),
        }
    }

    fn layout(&self) -> u64 {
        1
    }
}

enum Job {
    Timer(Timer),
    Frame,
}

/// The part a page plays: it draws, and runs the timers a view asks for.
struct Page {
    view: View,
    scene: Scene,
    glyphs: Named,
    style: Style,
    unfocused_cursor: CursorShape,
    now: u32,
    jobs: Vec<(u32, Job)>,
}

const FIND: FindColors = FindColors {
    found: Color(0x574E_1EFF),
    current: Color(0x7D6E_29FF),
    current_edge: Color(0xD9B8_3FFF),
};

impl Page {
    fn setting(&self) -> Setting<'_> {
        Setting {
            size: &self.style.cell,
            colors: &self.style.colors,
            line_width: self.style.line_width(),
            unfocused_cursor: self.unfocused_cursor,
            is_cursor_on: true,
            find: Some(FIND),
        }
    }

    /// Returns the rows it drew.
    fn draw(&mut self, rows: Dirty) -> Dirty {
        let mut scene = std::mem::take(&mut self.scene);
        let mut glyphs = Named {
            names: std::mem::take(&mut self.glyphs.names),
        };
        let drawn = scene.update(&self.view, rows, &self.setting(), &mut glyphs);
        (self.scene, self.glyphs) = (scene, glyphs);
        drawn
    }

    fn follow(&mut self) {
        let effects = self.view.take_effects();
        self.follow_all(effects);
    }

    fn follow_all(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Draw => self.jobs.push((self.now + 16, Job::Frame)),
                Effect::Start {
                    timer,
                    milliseconds,
                    ..
                } => {
                    self.stop(&timer);
                    self.jobs.push((self.now + milliseconds, Job::Timer(timer)));
                }
                Effect::Stop(timer) => self.stop(&timer),
                _ => {}
            }
        }
    }

    fn stop(&mut self, timer: &Timer) {
        self.jobs
            .retain(|(_, job)| !matches!(job, Job::Timer(waiting) if waiting == timer));
    }

    fn wait(&mut self, milliseconds: u32) {
        self.follow();
        let end = self.now + milliseconds;
        while let Some(index) = (0..self.jobs.len()).min_by_key(|index| self.jobs[*index].0)
            && self.jobs[index].0 <= end
        {
            let (at, job) = self.jobs.remove(index);
            self.now = at;
            match job {
                Job::Timer(timer) => self.view.run(&timer, &TextBox::default()),
                Job::Frame => {
                    if let Some(rows) = self.view.frame() {
                        self.draw(rows);
                    }
                }
            }
            self.follow();
        }
        self.now = end;
    }

    /// A press asks for the keyboard, and the browser gives it at once.
    fn focus_if_asked(&mut self) {
        let effects = self.view.take_effects();
        if !self.view.is_focused() && effects.iter().any(|effect| matches!(effect, Effect::Focus)) {
            self.view.set_focus(true);
        }
        self.follow_all(effects);
    }

    fn act(&mut self, step: &Value) {
        let whole = |value: &Value| i32::try_from(value.as_i64().unwrap()).unwrap();
        let (name, value) = step.as_object().unwrap().iter().next().unwrap();
        let view = &mut self.view;
        match name.as_str() {
            "write" => view.write(value.as_str().unwrap()),
            "size" => {
                let [columns, rows] = serde_json::from_value(value.clone()).unwrap();
                view.resize(columns, rows);
                view.redraw();
            }
            // A browser tells only of a change.
            "focus" if value == view.is_focused() => {}
            "focus" => view.set_focus(value.as_bool().unwrap()),
            "scroll" => view.scroll_lines(whole(value)),
            "select" => view.select(whole(&value[0]), whole(&value[1]), whole(&value[2])),
            "call" if value == "selectAll" => view.select_all(),
            "call" => view.clear_selection(),
            "box" => {
                let [x1, y1, x2, y2]: [f64; 4] = serde_json::from_value(value.clone()).unwrap();
                let event = |x, y, buttons, time| MouseEvent {
                    x,
                    y,
                    button: 0,
                    buttons,
                    clicks: 1,
                    held: Held {
                        alt: true,
                        ..Held::default()
                    },
                    time,
                };
                let _ = view.mouse_down(&event(x1, y1, 1, 0.0));
                self.focus_if_asked();
                let _ = self.view.mouse_move(&event(x2, y2, 1, 100.0), true);
                self.view.mouse_up(&event(x2, y2, 0, 900.0), true);
            }
            "find" => view.find(value.as_str().unwrap(), false),
            other => panic!("no such step: {other}"),
        }
    }

    /// As `rows` in `fixtures/draw.ts`.
    fn rows(&self) -> BTreeMap<String, String> {
        let mut listed = BTreeMap::<String, String>::new();
        let mut add = |name: String, text: String| {
            let row = listed.entry(name).or_default();
            if !row.is_empty() {
                row.push_str(" | ");
            }
            row.push_str(&text);
        };
        let height = f64::from(self.style.cell.cell_height);
        let sides = |rect: &Rect| {
            let (sides, color) = read_rect(rect);
            let sides = sides.map(|side| ((side * 100.0).round() / 100.0).to_string());
            format!("{} {}", sides.join(","), hex(color))
        };
        let mut behind = Vec::new();
        self.scene.push_behind(&self.setting(), &mut behind);
        for (index, rect) in behind.as_chunks::<20>().0.iter().enumerate() {
            let row = (read_rect(rect).0[1] / height).round();
            let name = if index == 0 {
                "behind".to_owned()
            } else {
                format!("behind {row}")
            };
            add(name, sides(rect));
        }
        for rect in self.scene.above() {
            // The original draws the edge of a match with an element of the page.
            if read_rect(rect).1 != FIND.current_edge {
                add("cursor".to_owned(), sides(rect));
            }
        }
        let mut quads = Vec::new();
        self.scene.push_glyphs(&mut quads);
        for quad in quads.as_chunks::<16>().0 {
            let (glyph, x, y) = read_quad(quad);
            let row = (i32::from(y) + 2).div_euclid(self.style.cell.cell_height.cast_signed());
            let name = &self.glyphs.names[usize::from(glyph.y)];
            let text = format!(
                "{x},{y},{},{}+{} {name}",
                glyph.width, glyph.height, glyph.x
            );
            add(format!("text {row}"), text);
        }
        listed
    }
}

/// A page with a terminal on it that nothing was written to yet.
fn open_page(look: &Look, (columns, rows): (usize, usize), finders: usize) -> Page {
    let options = Options {
        scrollback: 20,
        ..Options::default()
    };
    let terminal = Terminal::new(columns, rows, options);
    let mut view = View::new(terminal, Platform::Windows, finders, |_| false);
    view.set_find_limit(50);
    let style = look.style();
    let (cell_width, cell_height) = style.cell.cell_on_page();
    view.set_cell_size(cell_width, cell_height);
    Page {
        view,
        scene: Scene::default(),
        glyphs: Named {
            names: vec![String::new()],
        },
        style,
        unfocused_cursor: CursorShape::None,
        now: 0,
        jobs: Vec::new(),
    }
}

fn draw_screens(case: &Case) -> Value {
    let look = case.argument::<Look>(0);
    let [cursor, unfocused]: [String; 2] = case.argument(2);
    let mut page = open_page(&look, case.argument(1), 0);
    page.view.set_cursor(
        match cursor.as_str() {
            "block" => CursorStyle::Block,
            "underline" => CursorStyle::Underline,
            _ => CursorStyle::Bar,
        },
        false,
    );
    page.unfocused_cursor = match unfocused.as_str() {
        "block" => CursorShape::Block,
        "underline" => CursorShape::Underline,
        "bar" => CursorShape::Bar,
        "outline" => CursorShape::Outline,
        _ => CursorShape::None,
    };
    let mut last = BTreeMap::new();
    let mut seen = Vec::new();
    let steps: Vec<Value> = case.argument(3);
    for step in std::iter::once(None).chain(steps.iter().map(Some)) {
        match step {
            None => page.view.redraw(),
            Some(step) => page.act(step),
        }
        page.wait(400);
        let now = page.rows();
        let names: std::collections::BTreeSet<&String> = last.keys().chain(now.keys()).collect();
        let changed: serde_json::Map<String, Value> = names
            .into_iter()
            .filter(|name| last.get(*name) != now.get(*name))
            .map(|name| {
                (
                    name.clone(),
                    json!(now.get(name).cloned().unwrap_or_default()),
                )
            })
            .collect();
        seen.push(Value::Object(changed));
        last = now;
    }
    Value::Array(seen)
}

#[test]
fn draws_the_same_screens_as_the_original() {
    compare("screens", draw_screens);
}

/// Runs of ten and more as `fixtures/draw.ts` writes them.
fn runs(seen: &[bool]) -> String {
    seen.chunk_by(|left, right| left == right)
        .map(|run| {
            let name = if run[0] { "1" } else { "0" };
            if run.len() >= 10 {
                format!("{name}*{} ", run.len())
            } else {
                name.repeat(run.len())
            }
        })
        .collect()
}

#[test]
fn blinks_as_the_original() {
    compare("cursor-blink", |case| {
        let steps: Vec<(u32, String)> = case.argument(0);
        let mut steps = steps.iter().peekable();
        let mut blink = Blink::default();
        let (mut next, mut idle) = (None::<f64>, None::<f64>);
        let mut seen = Vec::new();
        for time in (0..=case.argument::<u32>(1)).step_by(10) {
            let now = f64::from(time);
            let mut taken = Vec::new();
            if idle.is_some_and(|at| at <= now) {
                blink.stop();
                (next, idle) = (None, None);
            }
            while next.take_if(|at| *at <= now).is_some() {
                next = blink.step(now).wait.map(|wait| now + wait);
            }
            while let Some((_, what)) = steps.next_if(|(at, _)| *at <= time) {
                match what.as_str() {
                    "focus" => taken.push(blink.start()),
                    "blur" => {
                        blink.pause();
                        (next, idle) = (None, None);
                    }
                    _ => taken.push(blink.restart(now)),
                }
            }
            for Step {
                wait, counts_idle, ..
            } in taken
            {
                next = wait.map(|wait| now + wait).or(next);
                if counts_idle {
                    idle = Some(now + f64::from(IDLE));
                }
            }
            if time % 50 == 0 {
                seen.push(blink.is_on());
            }
        }
        json!(runs(&seen))
    });
}

const PLAIN: Look = Look {
    letter: (8.0, 17.0),
    size: 14.0,
    ratio: 1.0,
    line_height: 1.0,
    spacing: 0.0,
};

const fn rows(first: i32, last: i32) -> Dirty {
    Dirty { first, last }
}

/// Without it the user does not see what a click would open.
#[test]
fn draws_the_line_under_a_link_as_the_original() {
    compare("link-line", |case| {
        let look = case.argument::<Look>(0);
        let size: (usize, usize) = case.argument(1);
        let [x1, y1, x2, y2]: [i32; 4] = case.argument(4);
        let (column, row): (f64, f64) = case.argument(5);
        let mut page = open_page(&look, size, 1);
        page.view.write(&case.argument::<String>(2));
        page.wait(1000);
        page.view.scroll_lines(case.argument(3));
        page.wait(1000);
        let (cell_width, cell_height) = page.style.cell.cell_on_page();
        let event = MouseEvent {
            x: (column + 0.5) * cell_width,
            y: (row + 0.5) * cell_height,
            button: 0,
            buttons: 0,
            clicks: 0,
            held: Held::default(),
            time: 0.0,
        };
        let _ = page.view.mouse_move(&event, true);
        for effect in page.view.take_effects() {
            if let Effect::Ask(ask) = effect {
                let link = Link {
                    text: "link".to_owned(),
                    start: Point { x: x1, y: y1 },
                    end: Point { x: x2, y: y2 },
                };
                page.view.answer(&ask, Some(vec![link]));
            }
        }
        page.draw(rows(0, size.1 as i32 - 1));
        let lines = page.scene.above().iter().map(|line| {
            let (sides, color) = read_rect(line);
            format!("rect {} {}", hex(color), place(&sides))
        });
        lines.collect()
    });
}

/// A font that finished loading, or a canvas that is new, needs every row again.
#[test]
fn draws_every_row_after_it_forgot_them() {
    let mut page = open_page(&PLAIN, (6, 3), 0);
    page.view.write("ab\r\ncd\r\nef");
    page.draw(rows(0, 2));
    let shown = page.rows();
    assert_eq!(page.draw(rows(1, 1)), rows(1, 1));
    page.scene.clear();
    assert_eq!(page.draw(rows(1, 1)), rows(0, 2));
    assert_eq!(page.rows(), shown);
}

/// Moves every glyph once it has handed out `left` more, as an atlas that is full.
struct Moving {
    layout: u16,
    left: u32,
    /// How far each glyph begins to the left of its cell.
    to_left: i16,
}

impl Glyphs for Moving {
    fn glyph(&mut self, _text: Text<'_>, _cells: u32, _paint: Paint) -> Glyph {
        if self.left > 0 {
            self.left -= 1;
            self.layout += u16::from(self.left == 0);
        }
        Glyph {
            y: self.layout,
            width: 6,
            height: 12,
            left: self.to_left,
            ..Glyph::default()
        }
    }

    fn layout(&self) -> u64 {
        self.layout.into()
    }
}

/// Else a screen shows letters from places where others are by now.
#[test]
fn draws_all_again_when_the_glyphs_move_on_the_way() {
    let mut page = open_page(&PLAIN, (6, 2), 0);
    page.view.write("abcdef\r\nghijkl");
    let mut glyphs = Moving {
        layout: 1,
        left: 4,
        to_left: 0,
    };
    let mut scene = Scene::default();
    let layouts = |scene: &Scene| {
        let mut quads = Vec::new();
        scene.push_glyphs(&mut quads);
        let quads = quads.as_chunks::<16>().0.iter();
        quads.map(|quad| read_quad(quad).0.y).collect::<Vec<_>>()
    };
    scene.update(&page.view, rows(0, 1), &page.setting(), &mut glyphs);
    assert_eq!(layouts(&scene), [2; 12]);

    page.view.write("\x1b[HX");
    glyphs.left = 1;
    let drawn = scene.update(&page.view, rows(0, 0), &page.setting(), &mut glyphs);
    assert_eq!(drawn, rows(0, 1));
    assert_eq!(layouts(&scene), [3; 12]);
}

/// xterm asks for a texture of less than nothing here, which shows nothing either.
#[test]
fn a_glyph_wholly_left_of_a_cell_with_another_background_is_not_drawn() {
    let mut page = open_page(&PLAIN, (4, 1), 0);
    let mut count = |line: &str, to_left| {
        page.view.write(line);
        let mut glyphs = Moving {
            layout: 1,
            left: 0,
            to_left,
        };
        let mut scene = Scene::default();
        scene.update(&page.view, rows(0, 0), &page.setting(), &mut glyphs);
        let mut quads = Vec::new();
        scene.push_glyphs(&mut quads);
        quads.as_chunks::<16>().0.len()
    };
    let colored = "\rx\x1b[41my\x1b[42mz\x1b[43mw\x1b[m";
    assert_eq!(count(colored, 0), 4);
    assert!(
        count(colored, 20) <= 1,
        "only the first cell can be without an edge"
    );
    assert_eq!(count("\rxyzw", 20), 4, "no edge is between equal cells");
}

fn large_atlas(marks: &Rc<RefCell<Vec<String>>>, picture: [i64; 5]) -> Atlas<Marks> {
    let look = Look {
        letter: (60.0, 110.0),
        size: 90.0,
        ..PLAIN
    };
    Atlas::new(Marks::new(Rc::clone(marks), picture), look.style())
}

/// The graphics card gets only these rows, so a wrong one leaves letters out.
#[test]
fn an_atlas_says_which_rows_of_a_page_are_new() {
    let marks = Rc::new(RefCell::new(Vec::new()));
    let mut atlas = large_atlas(&marks, [4, 4, 100, 100, 120]);
    assert!((atlas.style().size - 90.0).abs() < f64::EPSILON);
    let glyphs: Vec<Glyph> = "abcdefg"
        .chars()
        .map(|letter| atlas.glyph(Text::One(letter), 1, Paint::default()))
        .collect();
    let [page] = atlas.pages() else {
        panic!("{} pages", atlas.pages().len());
    };
    let filled = |glyph: &Glyph| (u32::from(glyph.y), u32::from(glyph.y + glyph.height));
    let (first, last) = (filled(&glyphs[0]), filled(&glyphs[6]));
    assert!(first.1 <= last.0, "seven of them take two rows");
    assert_eq!(page.size(), 512);
    assert_eq!(page.changes(), 7);
    assert_eq!(page.filled_since(0), Some((first.0, last.1)));
    assert_eq!(page.filled_since(6), Some(last));
    assert_eq!(page.filled_since(7), None);
    assert_eq!(page.filled_since(8), None);
}

#[test]
fn an_atlas_draws_joined_letters_once() {
    let marks = Rc::new(RefCell::new(Vec::new()));
    let mut atlas = large_atlas(&marks, [4, 4, 100, 100, 120]);
    let bold = Paint {
        fg: 0x0800_0000,
        ..Paint::default()
    };
    let glyph = atlas.glyph(Text::Joined("e\u{301}"), 1, Paint::default());
    let count = marks.borrow().len();
    assert_eq!(
        atlas.glyph(Text::Joined("e\u{301}"), 1, Paint::default()),
        glyph
    );
    assert_eq!(marks.borrow().len(), count);
    assert_ne!(atlas.glyph(Text::Joined("e\u{301}"), 1, bold), glyph);
    assert!(marks.borrow().len() > count);
}

/// No page has room for it, and looking for one must end.
#[test]
fn a_glyph_as_wide_as_the_largest_page_is_left_out() {
    let marks = Rc::new(RefCell::new(Vec::new()));
    let look = Look {
        letter: (2100.0, 1.0),
        size: 1.0,
        ..PLAIN
    };
    let picture = Marks::new(marks, [0, 0, 100_000, 100_000, 120]);
    let mut atlas = Atlas::new(picture, look.style());
    let glyph = atlas.glyph(Text::One('W'), 1, Paint::default());
    assert_eq!(glyph, Glyph::default());
    assert!(atlas.pages().is_empty());
}

/// A timer that was on its way when the keyboard went elsewhere rings once more.
#[test]
fn a_cursor_at_rest_does_not_blink() {
    let mut blink = Blink::default();
    blink.start();
    blink.pause();
    let step = blink.step(600.0);
    assert!(step.wait.is_none() && !step.draws && !step.counts_idle);
    assert!(blink.is_on());
}

/// Before the font is measured nothing can be drawn, and a canvas of no size is an error.
#[test]
fn a_cell_is_known_once_its_font_is_measured() {
    assert!(PLAIN.cell().is_known());
    assert!(!CellSize::default().is_known());
    assert!(!CellSize::new(8.0, 0.0, 1.0, 1.0, 0.0).is_known());
    assert!(!CellSize::new(0.0, 17.0, 1.0, 1.0, 0.0).is_known());
}

/// A terminal whose page has no search shows a match like any other text.
#[test]
fn a_match_looks_like_any_text_without_colors_for_it() {
    let mut page = open_page(&PLAIN, (8, 2), 0);
    page.view.write("a word\r\nword");
    page.view.find("word", false);
    page.view.clear_selection();
    page.wait(400);
    let colors_of = |page: &Page, find: Option<FindColors>| {
        let setting = Setting {
            find,
            ..page.setting()
        };
        let mut scene = Scene::default();
        let mut glyphs = Named {
            names: vec![String::new()],
        };
        let all = Dirty { first: 0, last: 1 };
        scene.update(&page.view, all, &setting, &mut glyphs);
        let mut behind = Vec::new();
        scene.push_behind(&setting, &mut behind);
        let rects = behind.as_chunks::<20>().0.iter().chain(scene.above());
        let of_find = [FIND.found, FIND.current, FIND.current_edge];
        rects
            .map(|rect| read_rect(rect).1)
            .filter(|color| of_find.contains(color))
            .count()
    };
    assert!(colors_of(&page, Some(FIND)) > 0);
    assert_eq!(colors_of(&page, None), 0);
}
