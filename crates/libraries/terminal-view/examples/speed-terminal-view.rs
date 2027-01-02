//! The port's half of `node scripts/port-speed.mjs terminal-view`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

use std::cell::RefCell;

use kangentic_shared_domain::js;
use kangentic_speed_kit::{Counted, Speed};
use kangentic_terminal_view::model::{Options, Terminal};

#[global_allocator]
static COUNTED: Counted = Counted;

const COLUMNS: usize = 154;
const ROWS: usize = 37;
/// `TERMINAL_SCROLLBACK_LINES` of 0.74.0, so that both sides do the same work.
const SCROLLBACK: usize = 5000;

fn started() -> Terminal {
    let options = Options {
        scrollback: SCROLLBACK,
        ..Options::default()
    };
    Terminal::new(COLUMNS, ROWS, options)
}

fn play(mut terminal: Terminal, chunks: &[String]) -> Terminal {
    for chunk in chunks {
        terminal.write(chunk);
        terminal.take_events();
    }
    terminal
}

fn lines(terminal: &Terminal) -> Vec<String> {
    let lines = &terminal.content().buffer().lines;
    lines.iter().map(|line| line.text(true, 0, None)).collect()
}

fn last(terminal: &Terminal) -> String {
    let lines = lines(terminal);
    let end = serde_json::to_string(&lines[lines.len().saturating_sub(3)..]).unwrap();
    format!("{} {end}", lines.len())
}

/// What the original takes out with `/\x1b\[[0-9;]*m/g`.
fn without_colors(text: &str) -> String {
    let mut parts = text.split("\x1b[");
    let mut plain = parts.next().unwrap().to_owned();
    for part in parts {
        plain.push_str(&part[part.find('m').unwrap() + 1..]);
    }
    plain
}

fn main() {
    let speed = Speed::start();
    let output: serde_json::Value = serde_json::from_str(&speed.read("output.json")).unwrap();
    let [agent, log] = ["agent", "log"]
        .map(|name| serde_json::from_value::<Vec<String>>(output[name].clone()).unwrap());

    speed.case_from(
        "read 1 MB of an agent",
        started,
        |terminal| play(terminal, &agent),
        last,
    );
    speed.case_from(
        "read 1 MB of a build log",
        started,
        |terminal| play(terminal, &log),
        last,
    );
    let words = [without_colors(&log.concat())];
    speed.case_from(
        "read plain text",
        started,
        |terminal| play(terminal, &words),
        last,
    );

    speed.case_from(
        "read 1 MB for 20 terminals",
        || (0..20).map(|_| started()).collect::<Vec<_>>(),
        |mut terminals| {
            for (index, chunk) in agent.iter().enumerate() {
                terminals[index % 20].write(chunk);
                terminals[index % 20].take_events();
            }
            terminals
        },
        |terminals| last(&terminals[7]),
    );

    let full = RefCell::new(play(started(), &log));
    speed.case(
        "make 5,000 lines narrower and wide again",
        || {
            let mut full = full.borrow_mut();
            full.resize(100, ROWS);
            full.resize(COLUMNS, ROWS);
        },
        |()| last(&full.borrow()),
    );
    speed.case(
        "scroll through 5,000 lines",
        || {
            let mut full = full.borrow_mut();
            for _ in 0..1000 {
                full.scroll_lines(-5);
            }
            for _ in 0..1000 {
                full.scroll_lines(5);
            }
            full.content().buffer().display_top
        },
        i32::to_string,
    );
    speed.case(
        "read the text of 5,000 lines",
        || lines(&full.borrow()),
        |texts| js::length(&texts.join("\n")).to_string(),
    );
}
