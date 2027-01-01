//! The menu beside deleted lines and the sign beside deleted lines, against the ones monaco makes.

use kangentic_diff_editor::ranges::{Change, LineRange};
use kangentic_diff_editor::tokens::TokenStyle;
use kangentic_diff_editor::view::cursor::copied::System;
use kangentic_diff_editor::view::diff::deleted::{DeletedLines, PagePlace, draw_deleted_lines};
use kangentic_diff_editor::view::diff::menu::{
    Menu, Pressed, SIGN_CLASS, anchor_below, deleted_copy, deleted_items, highest, place,
    sign_place, sign_style,
};
use kangentic_diff_editor::view::draw::line::{Place, SpaceSigns};
use kangentic_diff_editor::view::text::Text;
use kangentic_diff_editor::view::text::wrap::{Breaks, CharacterWidths};
use kangentic_port_fixtures::load;
use serde::Deserialize;
use serde_json::{Value, json};

/// The page around a menu: what has the focus, and what was chosen.
struct Page {
    system: System,
    menu: Option<Menu>,
    chosen: Option<usize>,
}

impl Page {
    fn new(system: System) -> Self {
        Self {
            system,
            menu: None,
            chosen: None,
        }
    }

    /// Plays one step, and tells whether a key was for the menu.
    fn play(&mut self, step: &Value) -> Option<bool> {
        self.chosen = None;
        let menu = self.menu.as_mut()?;
        let row = || usize::try_from(step[1].as_u64().unwrap()).unwrap();
        match step[0].as_str().unwrap() {
            name @ ("key" | "withShift") => {
                let code = match step[1].as_str().unwrap() {
                    "Tab" => 9,
                    "Enter" => 13,
                    "Escape" => 27,
                    "Space" => 32,
                    "PageUp" => 33,
                    "PageDown" => 34,
                    "End" => 35,
                    "Home" => 36,
                    "ArrowUp" => 38,
                    "ArrowDown" => 40,
                    _ => 65,
                };
                let pressed = menu.press_key(code, name == "key", self.system);
                match pressed {
                    Pressed::Chosen(index) => {
                        self.chosen = Some(index);
                        self.menu = None;
                    }
                    Pressed::Closed => self.menu = None,
                    Pressed::Handled | Pressed::Nothing => {}
                }
                return Some(pressed != Pressed::Nothing);
            }
            "over" => {
                menu.move_over(row());
            }
            "down" => menu.press(row(), true),
            "soonUp" => menu.release(),
            "up" => {
                self.chosen = Some(row());
                self.menu = None;
            }
            "out" => menu.leave(),
            "leave" => self.menu = None,
            _ => {}
        }
        None
    }

    fn said(
        &self,
        sign: &Value,
        anchor: &Value,
        handled: Option<bool>,
        written: &[String],
    ) -> Value {
        let markup = self.menu.as_ref().map(|menu| {
            format!(
                "<div class=\"context-view monaco-component monaco-menu-container\" role=\"presentation\">{}</div>",
                menu.markup(highest(800.0, 0.0))
            )
        });
        json!({
            "sign": sign,
            "anchor": if self.menu.is_some() { anchor.clone() } else { Value::Null },
            "handled": handled,
            "written": written,
            "hasFocus": self.menu.is_none(),
            "menu": markup,
        })
    }
}

#[test]
fn offers_deleted_lines_as_monaco_does() {
    let on_windows = load(env!("CARGO_MANIFEST_DIR"), "beside-deleted").into_iter();
    let on_linux = load(env!("CARGO_MANIFEST_DIR"), "beside-deleted-on-linux").into_iter();
    let cases = on_windows.map(|case| (System::Windows, case));
    for (system, case) in cases.chain(on_linux.map(|case| (System::Linux, case))) {
        let text = Text::new(&case.argument::<String>(0));
        let lines = |index| {
            let (start, end) = case.argument::<(usize, usize)>(index);
            LineRange::new(start, end)
        };
        let change = Change {
            original: lines(1),
            modified: lines(2),
            inner: None,
        };
        let rows: Vec<usize> = case.argument(3);
        let mut page = Page::new(system);
        let mut shown: Option<usize> = None;
        let mut is_shown = false;
        let mut line = change.original.start;
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Value>>(4) {
            let handled = page.play(&step);
            if step[0] == "move" {
                is_shown = step[1] == true;
                if is_shown {
                    let (top, index) = sign_place(step[2].as_f64().unwrap() - 100.0, &rows);
                    shown = Some(top);
                    line = change.original.start + index;
                }
            } else if step[0] == "sign" && step[1] == 0 {
                page.menu = Some(Menu::new(deleted_items(&change, line)));
            }
            let written: Vec<String> = page
                .chosen
                .iter()
                .map(|index| deleted_copy(&text, &change, line, *index))
                .collect();
            let sign = json!(format!(
                "<div class=\"{SIGN_CLASS}\" style=\"{}\"></div>",
                sign_style(is_shown, shown)
            ));
            // The sign is as high as a row.
            let bottom = f64::from(u32::try_from(100 + shown.unwrap_or(0) + 18).unwrap());
            let [y, x, ..] = anchor_below(bottom, 33.0);
            let anchor = json!({ "x": whole(x), "y": whole(y) });
            answers.push(page.said(&sign, &anchor, handled, &written));
            // The page puts the focus where the line looks focused.
            if let Some(menu) = &page.menu {
                let looks = (0..menu.count()).map(|index| menu.look(index).class);
                let focused = looks.map(|class| class.split(' ').any(|name| name == "focused"));
                assert_eq!(
                    menu.holder(),
                    focused.collect::<Vec<_>>().iter().position(|is| *is)
                );
            }
        }
        case.assert_returns(&answers);
    }
}

/// The recording has whole numbers where nothing is behind the point.
#[expect(clippy::cast_possible_truncation, reason = "they are whole and small")]
fn whole(place: f64) -> i64 {
    place as i64
}

/// How many characters a piece of a row has, or the row itself.
fn length_in(html: &str, row: usize, piece: Option<usize>) -> usize {
    let Some(piece) = piece else {
        return 0;
    };
    let row = html.split("<div ").nth(row + 1).unwrap();
    let text = row.split("<span").nth(piece + 2).unwrap();
    let text = text.split_once('>').unwrap().1.split('<').next().unwrap();
    let mut parts = text.split('&');
    let first = parts.next().unwrap().encode_utf16().count();
    let rest = parts.map(|part| part.split_once(';').unwrap().1.encode_utf16().count() + 1);
    first + rest.sum::<usize>()
}

#[test]
fn copies_from_deleted_lines_what_monaco_copies() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "copied-deleted") {
        let text = Text::new(&case.argument::<String>(0));
        let (start, end) = case.argument(1);
        let column: Option<usize> = case.argument(2);
        let tab_size = text.tab_size();
        let widths = CharacterWidths {
            half: 7.0,
            full: 14.0,
        };
        let drawn = draw_deleted_lines(&DeletedLines {
            original: &text,
            lines: LineRange::new(start, end),
            tokens: &|line| vec![(text.line(line).len(), TokenStyle::PLAIN)],
            breaks: &|line| Breaks::new(text.line(line), Vec::new(), tab_size, column, widths),
            deleted: &[],
            tab_size,
            row_height: 18,
            longest: Some(10_000),
            shows_control_characters: true,
            space_signs: Some(SpaceSigns {
                dot: 0xB7,
                half_arrow: true,
                each_by_itself: false,
                space_width: None,
            }),
        });
        let places: [(usize, Option<usize>, usize); 2] = case.argument(3);
        let places = places.map(|(row, piece, character)| PagePlace {
            row,
            place: Place {
                part: piece.unwrap_or(row),
                character,
            },
            length: length_in(&drawn.html, row, piece),
        });
        let copied = drawn.copy(&text, places);
        case.assert_returns(&json!({ "isPrevented": true, "written": copied.as_slice() }));
    }
}

#[derive(Deserialize)]
struct Size {
    width: f64,
    height: f64,
}

#[derive(Deserialize)]
struct Anchor {
    top: f64,
    left: f64,
    width: f64,
    height: f64,
}

#[test]
fn puts_a_menu_where_monaco_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "menu-places") {
        let size = |index| {
            let Size { width, height } = case.argument(index);
            (width, height)
        };
        let anchor: Anchor = case.argument(3);
        let anchor = [anchor.top, anchor.left, anchor.width, anchor.height];
        let placed = place(size(0), size(1), size(2), anchor, case.argument(4));
        let [down, across] = placed.classes();
        case.assert_returns(&json!([placed.top, placed.left, down, across]));
    }
}
