//! Links, searches, selections and Alt with a click, at the places where a user noticed that xterm gets them wrong. `view.rs` and
//! `draw.rs` name the recorded cases that differ because of it.

use kangentic_terminal_view::input::Platform;
use serde_json::{Value, json};

use super::view::run;

fn link(text: &str) -> String {
    format!("\x1b]8;;http://a.test\x07{text}\x1b]8;;\x07")
}

/// The mouse rests on a cell, counted from 0.
fn hover(column: u32, row: u32) -> Value {
    json!({
        "mouse": "mousemove", "at": [column * 10 + 4, row * 20 + 5], "button": 0, "buttons": 0, "clicks": 1,
        "held": "", "time": 0, "outside": false,
    })
}

fn alt_click(column: u32, row: u32) -> [Value; 2] {
    ["mousedown", "mouseup"].map(|name| {
        json!({
            "mouse": name, "at": [column * 10 + 4, row * 20 + 5], "button": 0,
            "buttons": u32::from(name == "mousedown"), "clicks": 1, "held": "a", "time": 0, "outside": false,
        })
    })
}

/// What each step answers.
fn play(size: [usize; 2], scrollback: usize, steps: &[Value]) -> Vec<Value> {
    let Value::Array(answers) = run(size, scrollback, Platform::Windows, steps) else {
        panic!("no list of answers");
    };
    answers
}

/// The lines of a step's log that begin with a word.
fn told(answer: &Value, word: &str) -> Vec<String> {
    let log = answer["log"].as_array().into_iter().flatten();
    log.filter_map(Value::as_str)
        .filter(|line| line.starts_with(word))
        .map(str::to_owned)
        .collect()
}

/// Whether the mouse is on a link at a cell, in six columns.
fn is_link(text: &str, column: u32, row: u32) -> bool {
    let answers = play([6, 4], 5, &[json!({ "write": text }), hover(column, row)]);
    !told(&answers[1], "enter").is_empty()
}

#[test]
fn finds_a_link_that_starts_on_the_last_letter_of_a_row() {
    let text = format!("abcde{}", link("f"));
    assert!(is_link(&text, 5, 0));
    assert!(!is_link(&text, 4, 0));
    // Its second row has one letter, and that one is the link too.
    let text = format!("abcde{}", link("fg"));
    assert!(is_link(&text, 5, 0));
    assert!(is_link(&text, 0, 1));
}

#[test]
fn a_wrapped_link_ends_with_its_last_letter() {
    let text = format!("{}ij", link("abcdefgh"));
    for (column, row, is_part) in [(0, 0, true), (5, 0, true), (1, 1, true), (2, 1, false)] {
        assert_eq!(is_link(&text, column, row), is_part, "{column},{row}");
    }
    // Its last letter is the last of the row, and the text goes on.
    let text = format!("{}gh", link("abcdef"));
    let answers = play([6, 4], 5, &[json!({ "write": text }), hover(2, 0)]);
    let found = told(&answers[1], "enter").concat();
    assert_eq!(found, "enter http://a.test 1,1 to 6,1");
}

/// The link began above the oldest row, and goes on to the newest one. Neither end goes round to the other.
#[test]
fn a_link_that_fills_every_row_ends_with_the_last() {
    let found = |history: usize, rows: usize| {
        let text = link(&"x".repeat(6 * rows));
        let answers = play([6, 4], history, &[json!({ "write": text }), hover(2, 0)]);
        told(&answers[1], "enter").concat()
    };
    assert_eq!(found(0, 8), "enter http://a.test 1,1 to 6,4");
    assert_eq!(found(5, 12), "enter http://a.test 1,1 to 6,9");
}

/// However many rows went before, also where the ring of lines starts over in the middle of the screen.
#[test]
fn a_word_whose_start_left_the_screen_begins_with_the_first_row() {
    let press = json!({
        "mouse": "mousedown", "at": [24, 5], "button": 0, "buttons": 1, "clicks": 2, "held": "", "time": 0,
        "outside": false,
    });
    for rows in 5..=12 {
        let text: Vec<String> = ('a'..)
            .take(rows)
            .map(|letter| letter.to_string().repeat(6))
            .collect();
        let answers = play(
            [6, 4],
            0,
            &[json!({ "write": text.concat() }), press.clone()],
        );
        assert_eq!(answers[1]["text"], text[rows - 4..].concat(), "{rows} rows");
    }
}

/// A click opens the link under the mouse, also when another follows it without a gap.
#[test]
fn two_links_side_by_side_are_two() {
    let text = format!("{}\x1b]8;;http://b.test\x07cd\x1b]8;;\x07", link("ab"));
    let steps = [json!({ "write": text }), hover(1, 0), hover(2, 0)];
    let answers = play([6, 4], 5, &steps);
    for (answer, address) in [
        (&answers[1], "http://a.test"),
        (&answers[2], "http://b.test"),
    ] {
        let entered = told(answer, "enter");
        assert!(
            entered.len() == 1 && entered[0].contains(address),
            "{entered:?}"
        );
    }
}

#[test]
fn a_new_search_leaves_no_mark_of_the_one_before() {
    let find = |term: &str| json!({ "find": term, "older": false });
    let steps = [
        json!({ "write": "word one\r\nword two\r\nword one" }),
        find("word"),
        find("one"),
        find("word"),
        find("two"),
    ];
    let answers = play([12, 4], 5, &steps);
    assert_eq!(answers[2]["marks"], "0:5+3 0:5+3* 2:5+3");
    assert_eq!(answers[4]["marks"], "1:5+3 1:5+3*");
}

/// The text of a wrapped line is found although its start left the history, however far xterm's ring of lines is.
#[test]
fn finds_text_in_a_line_whose_start_left_the_history() {
    for rows in 4..12 {
        let text = format!("{}ab", "abcd".repeat(rows));
        let steps = [
            json!({ "write": text }),
            json!({ "find": "cd", "older": false }),
        ];
        let answers = play([4, 2], 2, &steps);
        assert_eq!(told(&answers[1], "found"), ["found 0 of 3"], "{rows} rows");
    }
}

#[test]
fn another_width_drops_the_selection() {
    let steps = [
        json!({ "write": "one two three" }),
        json!({ "select": [4, 0, 3] }),
        json!({ "size": [6, 3] }),
        json!({ "size": [9, 3] }),
    ];
    let answers = play([14, 3], 5, &steps);
    assert_eq!(answers[1]["text"], "two");
    assert_eq!(answers[2]["text"], "");
    assert_eq!(told(&answers[2], "selection").len(), 1);
    // Nothing was selected any more, so nobody hears of it again.
    assert!(told(&answers[3], "selection").is_empty());
}

/// The find bar keeps its place in the count when the window gets another width.
#[test]
fn a_search_goes_on_from_its_match_at_another_width() {
    let steps = [
        json!({ "write": "ab\r\nab\r\nab\r\nab" }),
        json!({ "find": "ab", "older": false }),
        json!({ "find": "ab", "older": false }),
        json!({ "size": [9, 5] }),
        json!({ "wait": 300 }),
    ];
    let answers = play([14, 5], 5, &steps);
    assert_eq!(told(&answers[2], "found"), ["found 1 of 4"]);
    assert_eq!(told(&answers[4], "found"), ["found 1 of 4"]);
}

/// A program with a screen of its own gets as many arrow keys to the left as letters lie between.
#[test]
fn alt_and_a_click_go_left_on_the_second_screen() {
    let keys = |text: &str, column: u32, row: u32| {
        let mut steps = vec![json!({ "write": format!("\x1b[?1049h\x1b[H{text}") })];
        steps.extend(alt_click(column, row));
        let answers = play([6, 4], 5, &steps);
        told(&answers[2], "data").concat()
    };
    let left = |count: usize| format!("data {}", "\x1b[D".repeat(count));
    assert_eq!(keys("hello", 1, 0), left(4));
    // Over the end of a row that goes on in the next one.
    assert_eq!(keys("abcdefghi", 2, 0), left(7));
    // An emoji is one letter, and has two cells.
    assert_eq!(keys("a😀b", 1, 0), left(2));
    // Up to the row above, and then to the left.
    assert_eq!(keys("hello\r\nabcd", 1, 0), "data \x1b[A\x1b[D\x1b[D\x1b[D");
    assert_eq!(keys("hello\x1b[1;2H", 4, 0), "data \x1b[C\x1b[C\x1b[C");
}
