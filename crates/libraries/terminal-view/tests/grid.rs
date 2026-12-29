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

fn buffer_text(buffer: &Buffer, content: &Content) -> Value {
    json!({
        "cursor": [buffer.x, buffer.y],
        "saved": [buffer.saved_x, buffer.saved_y],
        "base": buffer.base,
        "top": buffer.display_top,
        "margins": [buffer.scroll_top, buffer.scroll_bottom],
        "lines": buffer.lines.iter().map(|line| line_text(line, content.columns(), content)).collect::<Vec<_>>(),
    })
}

fn state(terminal: &mut Terminal) -> Value {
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
    let mut state = json!({
        "size": [content.columns(), content.rows()],
        "modes": on.join(" "),
        "cursorStyle": format!("{style} {}", modes.cursor_blink.map_or(String::new(), |blink| blink.to_string())),
        "mouse": format!("{protocol} {encoding}"),
        "replies": replies,
        "titles": titles,
        "bells": bells,
        "normal": buffer_text(content.normal_buffer(), content),
        "alternate": if content.is_alternate() { buffer_text(content.buffer(), content) } else { Value::Null },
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

fn session(name: &str, scrollback: usize, sizes: &[[usize; 2]]) -> Value {
    let file = format!(
        "{}/../../../tests/captures/fixtures/demo/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let recorded: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
    let size =
        ["cols", "rows"].map(|side| usize::try_from(recorded[side].as_u64().unwrap()).unwrap());
    let mut terminal = open(size, scrollback);
    for chunk in recorded["stream"].as_array().unwrap() {
        terminal.write(chunk["data"].as_str().unwrap());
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
