//! The box in which a line to go to is typed or one of a list is chosen, against the one monaco makes.

use kangentic_diff_editor::ranges::Position;
use kangentic_diff_editor::view::cursor::copied::System;
use kangentic_diff_editor::view::find::goto::asked;
use kangentic_diff_editor::view::find::quick::{
    BELOW_ROWS, Closing, Frame, QuickBox, Step, Task, Topic,
};
use kangentic_diff_editor::view::notices::unusual::{Character, SETTINGS};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::{Case, load};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Size {
    width: i64,
    height: i64,
}

/// The page around the box: its field, and what the text was asked to do.
struct Page {
    quick: QuickBox,
    text: Text,
    system: System,
    frame: Frame,
    selected: (usize, usize),
    is_in: bool,
    told: String,
    done: Vec<Value>,
    /// Whose the marks are that stand in the text, by the number the recording gives them.
    marks: Vec<(Topic, usize)>,
    marks_made: usize,
}

impl Page {
    fn new(text: &str, size: &Size, system: System) -> Self {
        Self {
            quick: QuickBox::default(),
            text: Text::new(text),
            system,
            frame: Frame::over(size.width, size.height),
            selected: (0, 0),
            is_in: false,
            told: String::new(),
            done: Vec::new(),
            marks: Vec::new(),
            marks_made: 0,
        }
    }

    /// Follows the box as the page does. The list is as high as its rows, up to its highest.
    fn draw(&mut self, value: &str) {
        let quick = &mut self.quick;
        quick.set_room(
            quick
                .rows_height()
                .min((self.frame.list_height - BELOW_ROWS).max(0)),
        );
        if quick.value() != value {
            let end = quick.value().encode_utf16().count();
            self.selected = (end, end);
        }
        if let Some(selection) = quick.take_selection() {
            self.selected = selection;
        }
    }

    fn play(&mut self, step: &Value) {
        let before = self.quick.value().to_owned();
        let row = || usize::try_from(step[1].as_u64().unwrap()).unwrap();
        let (quick, text) = (&mut self.quick, &self.text);
        match step[0].as_str().unwrap() {
            "type" => {
                let typed = step[1].as_str().unwrap();
                if typed != before {
                    let end = typed.encode_utf16().count();
                    self.selected = (end, end);
                }
                quick.see_typed(typed, text);
                return self.draw(typed);
            }
            "ask" => {
                quick.ask_for_line(text);
                self.is_in = true;
            }
            "focus" => quick.go(match step[1].as_str().unwrap() {
                "First" => Step::First,
                "Last" => Step::Last,
                "Next" => Step::Next,
                "Previous" => Step::Previous,
                "NextPage" => Step::NextPage,
                "NextSeparator" => Step::NextGroup,
                "PreviousSeparator" => Step::PreviousGroup,
                _ => Step::PreviousPage,
            }),
            "press" | "pressRight" => quick.press(row(), false, text),
            "pressMiddle" => quick.press(row(), true, text),
            "accept" => quick.accept(false, text),
            "stay" => quick.accept(true, text),
            "hide" => quick.close(Closing::ByKey),
            name @ ("leave" | "leaveFar") => {
                let in_text = name == "leave";
                if in_text && self.is_in {
                    self.done.push(json!(["in the text"]));
                }
                quick.close(Closing::ByFocus { in_text });
                self.is_in = false;
            }
            "moved" => quick.see_cursor(),
            _ => quick.switch_start(text),
        }
        self.draw(&before);
    }

    fn drawn(&self) -> String {
        let Frame { left, width, .. } = self.frame;
        format!(
            "<div class=\"quick-input-widget show-file-icons\" \
             style=\"background-color: var(--vscode-quickInput-background); \
             color: var(--vscode-quickInput-foreground); border: 1px solid var(--vscode-widget-border); \
             width: {width}px; top: 0px; left: {left}px;\" tabindex=\"-1\">{}</div>",
            self.quick.markup(self.frame, self.system)
        )
    }

    fn done(&mut self) -> Vec<Value> {
        let numbers = |place: Position| {
            let Position { line, column } = place;
            [line, column, line, column]
        };
        let with = |name: &str, place| {
            let [line, column, end_line, end_column] = numbers(place);
            json!([name, line, column, end_line, end_column])
        };
        let mut done = std::mem::take(&mut self.done);
        for task in self.quick.take_tasks() {
            let told = match task {
                Task::Keep(number) => json!(["saved", number]),
                Task::GoBack(number) => json!(["restored", number]),
                Task::Show(place) => with("shown", place),
                Task::Mark(topic, place) => {
                    let known = self.marks.iter().find(|(owner, _)| *owner == topic);
                    let own = known.map_or(self.marks_made, |(_, own)| *own);
                    if own == self.marks_made {
                        self.marks.push((topic, own));
                        self.marks_made += 1;
                    }
                    let [line, column, end_line, end_column] = numbers(place);
                    json!(["marked", own, line, column, end_line, end_column])
                }
                Task::Unmark(topic) => {
                    let index = self.marks.iter().position(|(owner, _)| *owner == topic);
                    let (_, own) = self.marks.remove(index.unwrap());
                    json!(["unmarked", own])
                }
                Task::Select(place) => with("selected", place),
                Task::FocusText | Task::ReturnFocus => {
                    self.is_in = false;
                    if task == Task::FocusText {
                        done.push(json!(["focused"]));
                    }
                    json!(["in the text"])
                }
                Task::Tell(text) => {
                    self.told = text;
                    continue;
                }
            };
            done.push(told);
        }
        done
    }

    /// The same as `said` of the recording, with the rows read from the markup.
    fn said(&mut self, tells: bool) -> Value {
        let done = self.done();
        let quick = &self.quick;
        let markup = quick.rows_markup(self.system);
        let rows: Vec<&str> = markup.split("<div aria-label=").skip(1).collect();
        // The label with an icon and the keys in a row have such a label too.
        let rows = rows.iter().fold(Vec::<String>::new(), |mut rows, part| {
            match rows.last_mut() {
                Some(row) if !part.contains("role=\"option\"") => {
                    row.push_str("<div aria-label=");
                    row.push_str(part);
                }
                _ => rows.push(format!("<div aria-label={part}")),
            }
            rows
        });
        let bold: Vec<Vec<String>> = rows
            .iter()
            .map(|row| {
                let parts = row.split("<span class=\"highlight\">").skip(1);
                parts
                    .map(|part| part.split('<').next().unwrap().to_owned())
                    .collect()
            })
            .collect();
        let seen: Vec<Value> = rows
            .iter()
            .map(|row| {
                let label = row.split('"').nth(1).unwrap();
                json!([
                    plain(&without_tags(&row.replacen(label, "", 1))),
                    plain(label),
                    row.contains("monaco-list-row focused")
                ])
            })
            .collect();
        // The page marks the list by it.
        let focused = rows
            .iter()
            .find(|row| row.contains("monaco-list-row focused"));
        let index = focused.map(|row| row.split("data-index=\"").nth(1).unwrap());
        let index = index.map(|rest| rest.split('"').next().unwrap().parse().unwrap());
        assert!(index.is_none() || quick.focused() == index);
        assert_eq!(
            quick.focused().is_some(),
            quick
                .markup(self.frame, self.system)
                .contains(" element-focused")
        );
        let mut said = json!({
            "isOpen": quick.is_open(),
            "value": quick.value(),
            "selected": [self.selected.0, self.selected.1],
            "isIn": self.is_in,
            "rows": seen,
            "top": format!("-{}px", quick.top()),
            "bold": bold,
            "button": quick.button().map(|is_on| is_on.to_string()),
            "done": done,
        });
        if tells {
            said["told"] = json!(self.told);
        }
        said
    }
}

fn without_tags(markup: &str) -> String {
    let parts = markup.split('<').skip(1);
    parts
        .map(|part| part.split_once('>').map_or("", |(_, text)| text))
        .collect()
}

fn plain(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

fn compare(case: &Case, drawn: &[String], answers: &[Value]) {
    case.assert_returns(&json!({ "drawn": drawn, "answers": answers }));
}

#[test]
fn asks_for_a_line_as_monaco_does() {
    for (name, system) in [
        ("go-to-line", System::Windows),
        ("providers-on-a-mac", System::Mac),
    ] {
        for case in load(env!("CARGO_MANIFEST_DIR"), name) {
            let mut page = Page::new(
                &case.argument::<String>(0),
                &case.argument::<Size>(1),
                system,
            );
            page.quick.ask_for_line(&page.text);
            page.is_in = true;
            page.draw("");
            let kind = |page: &Page| {
                let rows = page
                    .quick
                    .rows_markup(system)
                    .matches("role=\"option\"")
                    .count();
                (page.quick.button().is_some(), rows)
            };
            let mut kinds = vec![kind(&page)];
            let mut drawn = vec![page.drawn()];
            let mut answers = vec![page.said(false)];
            for step in case.argument::<Vec<Value>>(2) {
                page.play(&step);
                answers.push(page.said(true));
                if !kinds.contains(&kind(&page)) {
                    kinds.push(kind(&page));
                    drawn.push(page.drawn());
                }
            }
            compare(&case, &drawn, &answers);
        }
    }
}

#[test]
fn asks_what_to_do_about_a_character_as_monaco_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "adjusted") {
        let character: Character = case.argument(0);
        let mut page = Page::new("one", &case.argument::<Size>(1), System::Windows);
        page.quick.ask_for_choice(SETTINGS, character.choices());
        page.is_in = true;
        page.draw("");
        let mut drawn = vec![page.drawn()];
        let mut answers = vec![page.said(false)];
        for step in case.argument::<Vec<Value>>(2) {
            page.play(&step);
            answers.push(page.said(false));
            if step[0] == "type" {
                drawn.push(page.drawn());
            }
        }
        compare(&case, &drawn, &answers);
    }
}

#[test]
fn reads_what_was_typed_as_monaco_does() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "lines-asked-for") {
        let text = Text::new(&case.argument::<String>(0));
        let asked = asked(&text, &case.argument::<String>(1), case.argument(2));
        let place = asked.place;
        case.assert_returns(&json!([
            asked.is_offset,
            place.map(|place| place.line),
            place.map(|place| place.column),
            asked.label
        ]));
    }
}

/// Another text is in the editor then. How places are counted is a choice of the user, and stays.
#[test]
fn forgets_all_but_how_places_are_counted() {
    let text = Text::new("one\ntwo");
    let mut quick = QuickBox::default();
    quick.ask_for_line(&text);
    quick.see_typed("::1", &text);
    let before = quick.button();
    quick.switch_start(&text);
    assert_ne!(quick.button(), before);
    quick.forget();
    assert!(!quick.is_open());
    assert!(quick.take_tasks().is_empty());
    assert_eq!(quick.value(), "");
    quick.ask_for_line(&text);
    quick.see_typed("::1", &text);
    assert_ne!(quick.button(), before);
}
