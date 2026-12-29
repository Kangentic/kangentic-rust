//! The grid against what the original terminal held after the same output.

use std::fmt::Write as _;
use std::fs;

use kangentic_port_fixtures::{Case, load};
use kangentic_terminal_view::model::buffer::Buffer;
use kangentic_terminal_view::model::line::{Line, bg_flag, content};
use kangentic_terminal_view::model::{
    Content, CursorStyle, Event, MouseEncoding, MouseProtocol, Options, Terminal,
};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

/// The same text `lineText` in `fixtures/drive.ts` writes.
fn line_text(line: &Line, columns: usize, content: &Content) -> String {
    let mut text = String::from(if line.is_wrapped { ">" } else { " " });
    if line.len() != columns {
        write!(text, "({})", line.len()).unwrap();
    }
    text.push('|');
    let mut last = "0 0".to_owned();
    for (column, cell) in line.cells().enumerate() {
        let mut attributes = format!("{:x} {:x}", cell.fg, cell.bg);
        if cell.bg & bg_flag::HAS_EXTENDED != 0 {
            let extended = line.extended(column);
            write!(attributes, " {:x}", extended.underline).unwrap();
            if extended.link != 0 {
                let link = content.link(extended.link);
                let id = link.and_then(|link| link.id.as_deref()).unwrap_or_default();
                write!(
                    attributes,
                    " {id}@{}",
                    link.map_or("", |link| link.uri.as_str())
                )
                .unwrap();
            }
        }
        if attributes != last {
            write!(text, "{{{attributes}}}").unwrap();
        }
        last = attributes;
        let mut letters = String::new();
        line.push_text(column, &mut letters);
        if cell.content & content::IS_COMBINED != 0 {
            write!(text, "{letters}+").unwrap();
        } else {
            text.push_str(if letters.is_empty() { "␀" } else { &letters });
        }
        if line.width(column) != 1 {
            write!(text, "{}", line.width(column)).unwrap();
        }
    }
    text.trim_end_matches('␀').to_owned()
}

fn buffer_text(buffer: &Buffer, content: &Content, from: usize) -> Value {
    let lines = buffer.lines.iter().skip(from);
    json!({
        "cursor": [buffer.x, buffer.y],
        "saved": [buffer.saved_x, buffer.saved_y],
        "base": buffer.base,
        "top": buffer.display_top,
        "margins": [buffer.scroll_top, buffer.scroll_bottom],
        "lines": lines.map(|line| line_text(line, content.columns(), content)).collect::<Vec<_>>(),
    })
}

fn state(terminal: &mut Terminal) -> Value {
    state_from(terminal, |_| 0)
}

/// What it holds from a line on, and what it said since it was asked last.
fn state_from(terminal: &mut Terminal, from: impl Fn(&Buffer) -> usize) -> Value {
    let (mut replies, mut titles, mut bells) = (String::new(), Vec::new(), 0);
    let mut clipboard = Vec::new();
    for event in terminal.take_events() {
        match event {
            Event::Reply(text) => replies.push_str(&text),
            Event::Title(title) => titles.push(title),
            Event::Bell => bells += 1,
            Event::Clipboard(data) => clipboard.push(data),
            _ => {}
        }
    }
    let content = terminal.content();
    let modes = content.modes();
    let on = [
        ("insert", modes.insert),
        ("cursorKeys", modes.application_cursor_keys),
        ("keypad", modes.application_keypad),
        ("paste", modes.bracketed_paste),
        ("origin", modes.origin),
        ("reverseWrap", modes.reverse_wraparound),
        ("focus", modes.send_focus),
        ("sync", modes.synchronized_output),
        ("wrap", modes.wraparound),
        ("hidden", content.is_cursor_hidden()),
    ];
    let on: Vec<&str> = on
        .iter()
        .filter(|(_, value)| *value)
        .map(|(name, _)| *name)
        .collect();
    let style = modes.cursor_style.map_or("", |style| match style {
        CursorStyle::Block => "block",
        CursorStyle::Underline => "underline",
        CursorStyle::Bar => "bar",
    });
    let (protocol, encoding) = content.mouse();
    let protocol = match protocol {
        MouseProtocol::None => "NONE",
        MouseProtocol::X10 => "X10",
        MouseProtocol::Vt200 => "VT200",
        MouseProtocol::Drag => "DRAG",
        MouseProtocol::Any => "ANY",
    };
    let encoding = match encoding {
        MouseEncoding::Default => "DEFAULT",
        MouseEncoding::Sgr => "SGR",
        MouseEncoding::SgrPixels => "SGR_PIXELS",
    };
    let text_of = |buffer: &Buffer| buffer_text(buffer, content, from(buffer));
    let mut state = json!({
        "size": [content.columns(), content.rows()],
        "modes": on.join(" "),
        "cursorStyle": format!("{style} {}", modes.cursor_blink.map_or(String::new(), |blink| blink.to_string())),
        "mouse": format!("{protocol} {encoding}"),
        "replies": replies,
        "titles": titles,
        "bells": bells,
        "normal": text_of(content.normal_buffer()),
        "alternate": if content.is_alternate() { text_of(content.buffer()) } else { Value::Null },
    });
    if !clipboard.is_empty() {
        state["clipboard"] = json!(clipboard);
    }
    state
}

pub(super) fn open([columns, rows]: [usize; 2], scrollback: usize) -> Terminal {
    Terminal::new(
        columns,
        rows,
        Options {
            scrollback,
            ..Options::default()
        },
    )
}

fn run(size: [usize; 2], scrollback: usize, steps: &[Value]) -> Value {
    let mut terminal = open(size, scrollback);
    for step in steps {
        if let Some(text) = step.as_str() {
            terminal.write(text);
        } else if let Some(count) = step.get("scroll").and_then(Value::as_i64) {
            terminal.scroll_lines(i32::try_from(count).unwrap());
        } else if let Some(count) = step.get("history").and_then(Value::as_u64) {
            terminal.set_scrollback(usize::try_from(count).unwrap());
        } else if let Some(cursor) = step.get("cursor") {
            let style = match cursor[0].as_str().unwrap() {
                "underline" => CursorStyle::Underline,
                "bar" => CursorStyle::Bar,
                _ => CursorStyle::Block,
            };
            terminal.set_cursor(style, cursor[1].as_bool().unwrap());
        } else {
            let [columns, rows] = serde_json::from_value(step["size"].clone()).unwrap();
            terminal.resize(columns, rows);
        }
    }
    state(&mut terminal)
}

/// Runs every case before it fails, so one look shows how many differ.
fn compare(cases: &[Case], act: impl Fn(&Case) -> Value + std::panic::RefUnwindSafe) {
    let failed = cases
        .iter()
        .filter(|case| std::panic::catch_unwind(|| case.assert_returns(&act(case))).is_err())
        .count();
    assert_eq!(failed, 0, "of {} cases", cases.len());
}

#[test]
fn keeps_every_habit_of_the_original() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "grid-habits");
    compare(&cases, |case| {
        run(
            case.argument(1),
            case.argument(2),
            &case.argument::<Vec<Value>>(3),
        )
    });
}

#[test]
fn holds_the_same_after_random_programs() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "grid-random");
    compare(&cases, |case| {
        run(
            case.argument(0),
            case.argument(1),
            &case.argument::<Vec<Value>>(2),
        )
    });
}

/// Broken and rare codes, each stream in one piece and cut.
#[test]
fn reads_broken_output_the_same_way() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "grid-hostile");
    compare(&cases, |case| {
        run(
            case.argument(0),
            case.argument(1),
            &case.argument::<Vec<Value>>(2),
        )
    });
}

/// Parts of codes, so that a few of them in a row often make a whole one, with a number as large as they get.
pub(super) fn output() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        3 => select(vec!["\x1b", "\x1b[", "\u{9b}", "\x1b]", "\u{9d}", "\x1bP", "\x1bP$q", "\x1b_", "\x1bX", "\x1b(", "\x1b[?"])
            .prop_map(str::to_owned),
        3 => select(vec!["2147483647", "99999999999", "4", "38", "1049", ";", ":", "$", " ", "'", "0;", "8;;"]).prop_map(str::to_owned),
        3 => "[@-~]",
        1 => select(vec!["\x07", "\x18", "\u{9c}", "\x7f", "\r\n", "\t", "日", "e\u{301}", "\u{feff}"]).prop_map(str::to_owned),
        1 => any::<char>().prop_map(String::from),
    ];
    vec(part, 0..40).prop_map(|parts| parts.concat())
}

proptest! {
    /// No recording can have these numbers in every code: xterm takes minutes over some of them, or throws.
    #[test]
    fn nothing_stops_it_or_makes_it_grow(pieces in vec(output(), 1..8), columns in 2_usize..30, rows in 1_usize..9) {
        let mut terminal = open([columns, rows], 20);
        for piece in &pieces {
            terminal.write(piece);
            terminal.take_events();
        }
        // The next program finds a terminal that works.
        terminal.write("\x18\x1b\\\x1bcok");
        let buffer = terminal.content().buffer();
        prop_assert!(buffer.lines.len() <= rows + 20);
        prop_assert_eq!(buffer.lines[0].text(true, 0, None), "ok");
    }
}

/// Every last byte of a control sequence with every mark and byte before it, and the largest number twice.
#[test]
fn no_code_stops_at_the_largest_number() {
    let mut terminal = open([30, 8], 20);
    for mark in ["", "<", "=", ">", "?"] {
        for before in ["", " ", "!", "\"", "$", "'"] {
            for last in '@'..='~' {
                terminal.write(&format!("a\x1b[{mark}2147483647;2147483647{before}{last}b"));
                terminal.take_events();
            }
        }
    }
    terminal.write("\x18\x1b\\\x1bcok");
    let buffer = terminal.content().buffer();
    assert!(buffer.lines.len() <= 28);
    assert_eq!(buffer.lines[0].text(true, 0, None), "ok");
}

/// xterm adds every mark it is asked for. Here one short code after the other must not fill the memory.
#[test]
fn repeated_marks_stay_small() {
    let marks = "\u{301}".repeat(500);
    for (setup, code) in [
        ("", "e\u{301}\x1b[2147483647b".to_owned()),
        ("", format!("a{marks}\x1b[2147483647b")),
        ("\x1b[?7lab", "日\u{301}\x1b[2147483647b".to_owned()),
    ] {
        let mut terminal = open([6, 3], 2);
        terminal.write(setup);
        for _ in 0..200 {
            terminal.write(&code);
        }
        for line in &terminal.content().buffer().lines {
            let units: usize = (0..line.len()).map(|column| line.units(column)).sum();
            assert!(units < 100_000, "{units}");
        }
    }
}

/// A recorded session: the size of its window, and its output in pieces.
fn recorded(name: &str) -> ([usize; 2], Vec<String>) {
    let file = format!(
        "{}/../../../tests/captures/fixtures/demo/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let recorded: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let size =
        ["cols", "rows"].map(|side| usize::try_from(recorded[side].as_u64().unwrap()).unwrap());
    let pieces = recorded["stream"].as_array().unwrap();
    let text = |piece: &Value| piece["data"].as_str().unwrap().to_owned();
    (size, pieces.iter().map(text).collect())
}

fn session(name: &str, scrollback: usize, sizes: &[[usize; 2]]) -> Value {
    let (size, pieces) = recorded(name);
    let mut terminal = open(size, scrollback);
    for piece in &pieces {
        terminal.write(piece);
    }
    for [columns, rows] in sizes {
        terminal.resize(*columns, *rows);
    }
    state(&mut terminal)
}

#[test]
fn holds_the_same_after_recorded_agent_sessions() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "grid-sessions");
    compare(&cases, |case| {
        session(
            &case.argument::<String>(0),
            case.argument(1),
            &case.argument::<Vec<[usize; 2]>>(2),
        )
    });
}

/// A value as `String` of JavaScript writes it.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(plain).collect::<Vec<_>>().join(","),
        value => value.to_string(),
    }
}

/// The same text `stateText` in `fixtures/drive.ts` writes.
fn state_text(state: &Value) -> String {
    let is_buffer = |name: &str| name == "normal" || name == "alternate";
    let state_fields = state.as_object().unwrap();
    let mut names: Vec<&String> = state_fields
        .keys()
        .filter(|name| !is_buffer(name))
        .collect();
    names.sort();
    let mut parts: Vec<String> = names
        .iter()
        .map(|name| format!("{name} {}", plain(&state[name.as_str()])))
        .collect();
    for buffer in ["normal", "alternate"].map(|name| &state[name]) {
        if !buffer.is_null() {
            let place =
                ["cursor", "saved", "base", "top", "margins"].map(|name| plain(&buffer[name]));
            parts.push(place.join(" "));
            parts.extend(buffer["lines"].as_array().unwrap().iter().map(plain));
        }
    }
    parts.join("\n")
}

/// FNV-1a over the UTF-16 units, as `digest` in `fixtures/drive.ts`.
fn digest(text: &str) -> String {
    let hash = text.encode_utf16().fold(0x811c_9dc5_u32, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    });
    format!("{hash:x}")
}

fn lines_digest(buffer: &Value) -> Value {
    if buffer.is_null() {
        return Value::Null;
    }
    let lines: Vec<String> = buffer["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(plain)
        .collect();
    json!(digest(&lines.join("\n")))
}

/// An agent that ended leaves its own screen, its margins and its colors. A recording can stop before that.
const SHELL_AGAIN: &str = "\x1b[?1049l\x1b[r\x1b[0m\r\n";

/// Hours of work: the history is full several times over, and the window changes its size on the way.
#[test]
fn holds_the_same_through_one_long_run() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "grid-long");
    compare(&cases, |case| {
        let mut terminal = open([80, 24], case.argument(0));
        let every: usize = case.argument(1);
        let play = |name: &String| {
            let ([columns, rows], pieces) = recorded(name);
            let sizes = if case.argument(2) {
                [[columns, rows], [61, 20], [columns, rows], [200, 50]]
            } else {
                [[154, 37]; 4]
            };
            let quarter = pieces.len().div_ceil(4);
            let (mut screens, mut steps) = (Vec::new(), 0);
            let mut done = |terminal: &mut Terminal| {
                steps += 1;
                if steps % every == 0 {
                    let shown =
                        state_from(terminal, |buffer| usize::try_from(buffer.base).unwrap());
                    screens.push(digest(&state_text(&shown)));
                }
            };
            for (index, piece) in pieces.iter().enumerate() {
                if index % quarter == 0 {
                    let [columns, rows] = sizes[index / quarter];
                    terminal.resize(columns, rows);
                    done(&mut terminal);
                }
                terminal.write(piece);
                done(&mut terminal);
            }
            terminal.write(SHELL_AGAIN);
            done(&mut terminal);
            let whole = state(&mut terminal);
            json!({
                "screens": screens.join(" "),
                "lines": whole["normal"]["lines"].as_array().unwrap().len(),
                "normal": lines_digest(&whole["normal"]),
                "alternate": lines_digest(&whole["alternate"]),
            })
        };
        let names: Vec<String> = case.argument(3);
        names.iter().map(play).collect()
    });
}
