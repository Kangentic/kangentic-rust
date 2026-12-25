//! What the find widget looks for and finds, against recordings of monaco's own controller.

use std::rc::Rc;

use kangentic_port_fixtures::load;
use kangentic_ui_diff_editor::ranges::{Position, Range};
use kangentic_ui_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_ui_diff_editor::view::coloring::Coloring;
use kangentic_ui_diff_editor::view::cursor::Selection;
use kangentic_ui_diff_editor::view::find::{Change, Find, Flags, Seed, Way, selection_of};
use kangentic_ui_diff_editor::view::line::SpaceSigns;
use kangentic_ui_diff_editor::view::overlays::RulerColor;
use kangentic_ui_diff_editor::view::pane::{Font, Pane, PaneOptions};
use kangentic_ui_diff_editor::view::search::{Finder, Pattern};
use kangentic_ui_diff_editor::view::text::Text;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

const FOLDER: &str = env!("CARGO_MANIFEST_DIR");
/// Of more marks only the ones that are not like the rest were recorded.
const MOST_MARKS: usize = 60;

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Select(IgnoredAny, usize, usize, usize, usize),
    Move(IgnoredAny, usize, usize),
    /// What is typed, or another text.
    With(String, String),
    Other((String,)),
}

/// The page takes the browser's own. The patterns of the recording mean the same in this one.
struct Compiled(regex::Regex);

impl Pattern for Compiled {
    fn finder<'text>(&'text self, text: &'text [u16]) -> Finder<'text> {
        let text = String::from_utf16_lossy(text);
        // Where each character starts, in units and in bytes.
        let mut places = Vec::new();
        let mut unit = 0;
        for (byte, character) in text.char_indices() {
            places.push((unit, byte));
            unit += character.len_utf16();
        }
        places.push((unit, text.len()));
        Box::new(move |from| {
            let from = places.get(places.partition_point(|(unit, _)| *unit < from))?;
            let found = self.0.find_at(&text, from.1)?;
            let unit_at = |byte: usize| places[places.partition_point(|place| place.1 < byte)].0;
            Some(unit_at(found.start())..unit_at(found.end()))
        })
    }
}

fn compile(source: &str, matches_case: bool, goes_over_lines: bool) -> Option<Rc<dyn Pattern>> {
    // The browser takes no lone brace.
    if source.ends_with('}') && !source.contains('{') {
        return None;
    }
    // In the browser words are of ASCII. Without case two more letters are the same as two of these.
    let others = if matches_case { "" } else { r"\u{17F}\u{212A}" };
    let source = source
        .replace(r"\W", &format!("[^0-9A-Za-z_{others}]"))
        .replace(r"\b", r"(?-u:\b)");
    let pattern = regex::RegexBuilder::new(&source)
        .case_insensitive(!matches_case)
        .multi_line(goes_over_lines)
        .build();
    Some(Rc::new(Compiled(pattern.ok()?)))
}

fn numbers(range: Range) -> [usize; 4] {
    let Range { start, end } = range;
    [start.line, start.column, end.line, end.column]
}

fn marks(find: &Find, pane: &Pane) -> [Vec<Vec<usize>>; 2] {
    let (mut found, mut others) = (Vec::new(), Vec::new());
    for mark in find.marks(pane) {
        let class = mark.look.class.as_deref().unwrap_or_default();
        let (list, kind) = match (class, mark.look.ruler) {
            ("findMatch", Some(RulerColor::Found)) => (&mut found, 0),
            ("currentFindMatch", _) => (&mut found, 1),
            ("findMatch", _) => (&mut found, 2),
            ("rangeHighlight", _) => (&mut others, 0),
            ("findScope", _) => (&mut others, 1),
            _ => (&mut others, 2),
        };
        let mut numbers = numbers(mark.range).to_vec();
        numbers.push(kind);
        list.push(numbers);
    }
    found.sort_unstable();
    if found.len() > MOST_MARKS {
        found.retain(|mark| mark[4] != 2);
        found.truncate(MOST_MARKS);
    }
    others.sort_unstable();
    [found, others]
}

/// What was recorded after each step. A `Case` does not hand that out, and one step that differs says more than all.
fn recorded() -> Vec<Vec<Value>> {
    let recording: Value =
        serde_json::from_str(include_str!("../../fixtures/finds.json")).unwrap_or_default();
    let cases = recording["cases"].as_array().cloned().unwrap_or_default();
    let read = cases
        .into_iter()
        .map(|mut case| serde_json::from_value(case["output"].take()));
    read.collect::<serde_json::Result<_>>().unwrap_or_default()
}

/// Does one step. Returns the match that is gone to.
fn take(find: &mut Find, pane: &mut Pane, step: Step) -> Option<Range> {
    let place = Position::new;
    let name = match step {
        Step::Select(_, anchor_line, anchor, line, column) => {
            pane.select(Selection {
                anchor: place(anchor_line, anchor),
                cursor: place(line, column),
            });
            return None;
        }
        Step::Move(_, line, column) => {
            pane.select(Selection::at(place(line, column)));
            find.see_cursor(place(line, column));
            return None;
        }
        Step::With(name, text) => {
            if name == "swap" {
                let flags = find.flags();
                pane.replace(&text, coloring());
                find.take_text(pane, flags);
                return None;
            }
            let text = Some(text);
            let change = Change {
                text,
                ..Change::default()
            };
            return find.change(pane, change, true);
        }
        Step::Other((name,)) => name,
    };
    let mut flags = find.flags();
    match name.as_str() {
        "find" => find.open(pane, Seed::Line),
        "findSelected" => find.open(pane, Seed::Lines),
        "next" => return find.go_by_key(pane, Way::Next),
        "previous" => return find.go_by_key(pane, Way::Previous),
        "nextSelection" => return find.go_to_same(pane, Way::Next),
        "previousSelection" => return find.go_to_same(pane, Way::Previous),
        "close" => find.close(),
        "scope" => return find.toggle_scope(pane),
        "pressScope" => return find.press_scope(pane),
        "focus" => return find.see_focus(pane),
        _ => {
            match name.as_str() {
                "case" => flags.matching.case = !flags.matching.case,
                "words" => flags.matching.whole_words = !flags.matching.whole_words,
                _ => flags.is_pattern = !flags.is_pattern,
            }
            let flags = Some(flags);
            let change = Change {
                flags,
                ..Change::default()
            };
            find.change(pane, change, false);
        }
    }
    None
}

fn coloring() -> Coloring {
    Coloring::new(Known::default(), LanguageId::new("typescript"), Theme::Dark)
}

#[test]
fn finds_as_monaco_does() {
    let font = Font {
        half: 7.0,
        full: 14.0,
        space: 7.0,
        digit: 7.0,
        is_monospace: true,
        space_signs: SpaceSigns {
            dot: 0xB7,
            half_arrow: true,
            each_by_itself: false,
        },
        is_linux: false,
    };
    let mut wrong = Vec::new();
    let cases = load(FOLDER, "finds");
    let recorded = recorded();
    assert_eq!(cases.len(), recorded.len());
    for (index, (case, recorded)) in cases.into_iter().zip(recorded).enumerate() {
        let text = Text::new(&case.argument::<String>(0));
        let mut pane = Pane::new(text, coloring(), font, PaneOptions::default());
        pane.set_size(600, case.argument(1));
        let mut find = Find::new(Flags::default(), compile);
        let steps: Vec<Step> = case.argument(2);
        let names: Vec<Value> = case.argument(2);
        for ((step, name), recorded) in steps.into_iter().zip(names).zip(recorded) {
            let found = take(&mut find, &mut pane, step);
            if let Some(found) = found {
                pane.select(selection_of(found));
            }
            let [marks, others] = marks(&find, &pane);
            let Flags { matching, is_pattern } = find.flags();
            let Selection { anchor, cursor } = pane.selection();
            let same = find.same_texts(&pane, recorded["inText"] == true);
            let mut same_texts = vec![json!(same.len())];
            same_texts.extend(same.into_iter().take(20).map(|range| json!(numbers(range))));
            let answer = json!({
                "inText": recorded["inText"],
                "same": same_texts,
                "text": find.text(),
                "open": find.is_open(),
                "flags": [matching.case, matching.whole_words, is_pattern],
                "scope": find.scope().map(numbers),
                "pressed": find.is_in_selection,
                "place": find.place(),
                "current": find.current().map(numbers),
                "selection": [anchor.line, anchor.column, cursor.line, cursor.column],
                "revealed": found.map(numbers),
                "marks": marks,
                "others": others,
            });
            if answer != recorded {
                wrong.push(format!(
                    "case {index}, {name}:\n  is     {answer}\n  should {recorded}"
                ));
                break;
            }
        }
    }
    let first: Vec<_> = wrong.iter().take(6).cloned().collect();
    assert!(wrong.is_empty(), "{} differ\n{}", wrong.len(), first.join("\n"));
}
