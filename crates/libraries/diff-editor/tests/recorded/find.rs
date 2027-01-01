//! What the find widget looks for and finds, against recordings of monaco's own controller.

use std::rc::Rc;

use kangentic_diff_editor::ranges::{Position, Range};
use kangentic_diff_editor::tokens::{Known, LanguageId, Theme};
use kangentic_diff_editor::view::cursor::Selection;
use kangentic_diff_editor::view::cursor::keys::Toggle;
use kangentic_diff_editor::view::draw::coloring::Coloring;
use kangentic_diff_editor::view::draw::line::SpaceSigns;
use kangentic_diff_editor::view::draw::overlays::RulerColor;
use kangentic_diff_editor::view::find::search::{
    Finder, MOST_MATCHES, Pattern, Search, goes_over_lines,
};
use kangentic_diff_editor::view::find::{Change, Counted, Find, Flags, Seed, Way, selection_of};
use kangentic_diff_editor::view::pane::{Font, Pane, PaneOptions};
use kangentic_diff_editor::view::text::Text;
use kangentic_port_fixtures::load;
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
    Selects(IgnoredAny, Vec<[usize; 4]>),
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
fn recorded(recording: &str) -> Vec<Vec<Value>> {
    let recording: Value = serde_json::from_str(recording).unwrap_or_default();
    let cases = recording["cases"].as_array().cloned().unwrap_or_default();
    let read = cases
        .into_iter()
        .map(|mut case| serde_json::from_value(case["output"].take()));
    read.collect::<serde_json::Result<_>>().unwrap_or_default()
}

/// What a step for several cursors leads to beside the match that is gone to.
#[derive(Default)]
struct Also {
    shows_flags: bool,
    told: Option<String>,
}

fn select_several(
    find: &mut Find,
    pane: &mut Pane,
    name: &str,
    is_in_text: bool,
) -> (Option<Range>, Also) {
    let before = pane.cursors().clone();
    let found = match name {
        "addNext" => find.add_next(pane, is_in_text),
        _ => find.select_same(pane, is_in_text),
    };
    find.select_found(pane, found.selections);
    let also = Also {
        shows_flags: found.shows_flags,
        told: pane.cursors().added_since(&before),
    };
    (found.shown, also)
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
        Step::Selects(_, several) => {
            let selection = |[anchor_line, anchor, line, column]: [usize; 4]| Selection {
                anchor: place(anchor_line, anchor),
                cursor: place(line, column),
            };
            pane.select_several(several.into_iter().map(selection));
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
            let flags = Some(find.toggled(match name.as_str() {
                "case" => Toggle::Case,
                "words" => Toggle::WholeWords,
                _ => Toggle::Pattern,
            }));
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

pub const FONT: Font = Font {
    half: 7.0,
    full: 14.0,
    space: 7.0,
    digit: 7.0,
    is_monospace: true,
    space_signs: SpaceSigns {
        dot: 0xB7,
        half_arrow: true,
        each_by_itself: false,
        space_width: None,
    },
    is_linux: false,
};

/// What there is to see after a step, as the recording has it.
fn answer(find: &Find, pane: &Pane, found: Option<Range>, is_in_text: bool) -> Value {
    let [marks, others] = marks(find, pane);
    let Flags {
        matching,
        is_pattern,
    } = find.flags();
    let same = find.same_texts(pane, is_in_text);
    let mut same_texts = vec![json!(same.len())];
    same_texts.extend(same.into_iter().take(20).map(|range| json!(numbers(range))));
    json!({
        "inText": is_in_text,
        "same": same_texts,
        "text": find.text(),
        "open": find.is_open(),
        "flags": [matching.case, matching.whole_words, is_pattern],
        "scope": find.scopes().first().copied().map(numbers),
        "pressed": find.is_in_selection,
        "place": find.place(),
        "current": find.current().map(numbers),
        "selection": ends(pane.selection()),
        "revealed": found.map(numbers),
        "marks": marks,
        "others": others,
    })
}

fn ends(selection: Selection) -> [usize; 4] {
    let Selection { anchor, cursor } = selection;
    [anchor.line, anchor.column, cursor.line, cursor.column]
}

fn say(wrong: &[String]) {
    let first: Vec<_> = wrong.iter().take(6).cloned().collect();
    assert!(
        wrong.is_empty(),
        "{} differ\n{}",
        wrong.len(),
        first.join("\n")
    );
}

#[test]
fn tells_how_many_it_found_as_monaco_does() {
    for case in load(FOLDER, "told-counts") {
        let text = Text::new(&case.argument::<String>(0));
        let current = case.argument::<Option<[usize; 4]>>(4);
        let current = current.map(|[line, column, end_line, end_column]| {
            Range::new(
                Position::new(line, column),
                Position::new(end_line, end_column),
            )
        });
        let place = (case.argument(2), case.argument(3));
        case.assert_returns(&Counted::new(
            place,
            &case.argument::<String>(1),
            current,
            &text,
        ));
    }
}

#[test]
fn finds_with_several_cursors_as_monaco_does() {
    let mut wrong = Vec::new();
    let cases = load(FOLDER, "finds-of-several");
    let recorded = recorded(include_str!("../../fixtures/finds-of-several.json"));
    assert_eq!(cases.len(), recorded.len());
    for (index, (case, recorded)) in cases.into_iter().zip(recorded).enumerate() {
        let text = Text::new(&case.argument::<String>(0));
        let mut pane = Pane::new(text, coloring(), FONT, PaneOptions::default());
        pane.set_size(600, case.argument(1));
        let mut find = Find::new(Flags::default(), compile);
        let steps: Vec<Step> = case.argument(2);
        let names: Vec<Value> = case.argument(2);
        let mut was_in_text = true;
        for ((step, name), recorded) in steps.into_iter().zip(names).zip(recorded) {
            let own = name[0].as_str().unwrap_or_default().to_owned();
            let is_in_text = recorded["inText"] == true;
            let was_open = find.is_open();
            let mut also = Also::default();
            let found = match own.as_str() {
                "addNext" | "selectSame" => {
                    let (found, more) = select_several(&mut find, &mut pane, &own, was_in_text);
                    also = more;
                    found
                }
                "selectMatches" => {
                    pane.select_several(find.all_matches(&pane));
                    None
                }
                _ => {
                    let found = take(&mut find, &mut pane, step);
                    if let Some(found) = found {
                        pane.select(selection_of(found));
                    }
                    also.shows_flags =
                        matches!(own.as_str(), "case" | "words" | "pattern") && !was_open;
                    found
                }
            };
            find.see_selections(&pane);
            if was_in_text && !is_in_text {
                find.end_session(&pane);
            }
            was_in_text = is_in_text;
            let mut answer = answer(&find, &pane, found, is_in_text);
            let Flags {
                matching,
                is_pattern,
            } = find.own_flags();
            let scopes: Vec<_> = find.scopes().iter().copied().map(numbers).collect();
            let selections: Vec<_> = pane.cursors().selections().map(ends).collect();
            answer["scopes"] = json!(scopes);
            answer["selections"] = json!(selections);
            answer["own"] = json!([matching.case, matching.whole_words, is_pattern]);
            answer["lit"] = json!(also.shows_flags);
            answer["told"] = json!(also.told);
            if answer != recorded {
                wrong.push(format!(
                    "case {index}, {name}:\n  is     {answer}\n  should {recorded}"
                ));
                break;
            }
        }
    }
    say(&wrong);
}

#[test]
fn finds_as_monaco_does() {
    let mut wrong = Vec::new();
    let cases = load(FOLDER, "finds");
    let recorded = recorded(include_str!("../../fixtures/finds.json"));
    assert_eq!(cases.len(), recorded.len());
    for (index, (case, recorded)) in cases.into_iter().zip(recorded).enumerate() {
        let text = Text::new(&case.argument::<String>(0));
        let mut pane = Pane::new(text, coloring(), FONT, PaneOptions::default());
        pane.set_size(600, case.argument(1));
        let mut find = Find::new(Flags::default(), compile);
        let steps: Vec<Step> = case.argument(2);
        let names: Vec<Value> = case.argument(2);
        for ((step, name), recorded) in steps.into_iter().zip(names).zip(recorded) {
            let found = take(&mut find, &mut pane, step);
            if let Some(found) = found {
                pane.select(selection_of(found));
            }
            let answer = answer(&find, &pane, found, recorded["inText"] == true);
            if answer != recorded {
                wrong.push(format!(
                    "case {index}, {name}:\n  is     {answer}\n  should {recorded}"
                ));
                break;
            }
        }
    }
    say(&wrong);
}

/// Also a range that starts or ends inside of a match.
#[test]
fn finds_in_a_range_what_monaco_finds() {
    for case in load(FOLDER, "matches-in-ranges") {
        let text = Text::new(&case.argument::<String>(0));
        let [line, column, end_line, end_column]: [usize; 4] = case.argument(1);
        let range = Range::new(
            Position::new(line, column),
            Position::new(end_line, end_column),
        );
        let searched: String = case.argument(2);
        let [is_pattern, in_case, whole_words] =
            [3, 4, 5].map(|index| case.argument::<bool>(index));
        let search = if is_pattern {
            compile(&searched, in_case, goes_over_lines(&searched))
                .map(|pattern| Search::by_pattern(&searched, pattern, whole_words))
        } else {
            Search::new(&searched, in_case, whole_words)
        };
        let found = search.map(|search| search.within(&text, range, MOST_MATCHES));
        let found: Vec<_> = found.unwrap_or_default().into_iter().map(numbers).collect();
        case.assert_returns(&found);
    }
}

/// The marks of a search with more matches than the ruler takes one by one, in a selection.
#[test]
fn marks_what_it_found_as_monaco_does() {
    let mut pane = Pane::new(
        Text::new(&"a\n".repeat(1200)),
        coloring(),
        FONT,
        PaneOptions::default(),
    );
    pane.set_size(600, 400);
    let mut find = Find::new(Flags::default(), compile);
    find.open(&pane, Seed::Line);
    pane.select(Selection {
        anchor: Position::new(1, 1),
        cursor: Position::new(1100, 2),
    });
    find.toggle_scope(&pane);
    let change = Change {
        text: Some("a".to_owned()),
        ..Change::default()
    };
    find.change(&pane, change, true);
    for _ in 0..2 {
        let found = find.go_by_key(&pane, Way::Next);
        pane.select(selection_of(found.unwrap()));
    }
    let marks = find.marks(&pane);
    for case in load(FOLDER, "find-looks") {
        let name: String = case.argument(0);
        let shown = |class: &str, in_ruler: Option<bool>| {
            let mut looks = marks.iter().map(|mark| &mark.look);
            looks.find(|look| {
                look.class.as_deref().unwrap_or_default() == class
                    && in_ruler.is_none_or(|in_ruler| look.ruler.is_some() == in_ruler)
            })
        };
        let look = match name.as_str() {
            "_FIND_MATCH_DECORATION" => shown("findMatch", Some(true)),
            "_CURRENT_FIND_MATCH_DECORATION" => shown("currentFindMatch", None),
            "_FIND_MATCH_NO_OVERVIEW_DECORATION" => shown("findMatch", Some(false)),
            "_RANGE_HIGHLIGHT_DECORATION" => shown("rangeHighlight", None),
            "_FIND_SCOPE_DECORATION" => shown("findScope", None),
            _ => shown("", None),
        };
        let look = look.unwrap_or_else(|| panic!("no mark for {name}"));
        case.assert_returns(&json!({
            "class": look.class.as_deref(),
            "inlineClass": look.inline_class.as_deref(),
            "isWholeLine": look.is_whole_line,
            "showsEmpty": look.shows_empty,
            "order": look.order,
            "isInRuler": look.ruler.is_some(),
        }));
    }
}
