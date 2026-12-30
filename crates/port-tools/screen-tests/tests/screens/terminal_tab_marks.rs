//! The tabs of the terminal panel say the same of an agent as its card on the board: one mark, one name, one reason. Without this the
//! two can tell the user different things, or a tab with a badge makes the whole row higher.
use crate::app::{WINDOW, load_app, mock_page};
use crate::expect::{expect, poll};
use crate::locator::{Find, Locator, Role, pattern};
use crate::page::{Open, Page};
use crate::runner::File;

pub const FILE: File = File::free(&[
    (
        "TerminalPanel: session tabs follow the board card > each tab draws its card's mark, at 14px in a 28px tab, with no pulse",
        same_mark,
    ),
    (
        "TerminalPanel: session tabs follow the board card > a tab's tip leads with the card's reason, with the shell below it",
        tip_with_the_reason,
    ),
    (
        "TerminalPanel: session tabs follow the board card > a tab's mark is named like its card's mark, and a waiting tab keeps its clock",
        same_name,
    ),
]);

/// The sessions of the seed, and the mark that each has.
const MARKS: [(&str, &str); 7] = [
    ("working", "agent-working"),
    ("question", "agent-question"),
    ("approval", "agent-approval"),
    ("finished", "agent-idle"),
    ("stopped", "agent-stopped"),
    ("isolated", "agent-working"),
    ("bare", "agent-working"),
];
const WAITING: [&str; 4] = ["question", "approval", "finished", "stopped"];

/// The board on a clock that goes on by itself and that a test can move.
#[track_caller]
fn open() -> Page {
    let how = Open {
        size: Some(WINDOW),
        ..Open::default()
    };
    let page = mock_page(&how, &[], &[include_str!("seeds/terminal_tab_marks.js")]);
    page.install_clock(None);
    load_app(&page);
    page.locator(r#"[data-swimlane-name="Executing"]"#)
        .wait_visible(15_000);
    page.get_by_test_id("terminal-session-tab")
        .nth(MARKS.len() - 1)
        .wait_attached(15_000);
    page
}

fn tab(page: &Page, key: &str) -> Locator {
    page.locator(&format!(
        r#"[data-testid="terminal-session-tab"][data-session-id="sess-tab-{key}"]"#
    ))
}

fn tab_mark(page: &Page, key: &str) -> Locator {
    tab(page, key).locator("svg[data-mark]")
}

fn card_mark(page: &Page, key: &str) -> Locator {
    page.locator(&format!(
        r#"[data-swimlane-name="Executing"] [data-task-id="task-tab-{key}"] svg[data-mark]"#
    ))
    .first()
}

fn same_mark() {
    let page = open();
    for (key, mark) in MARKS {
        expect(&tab_mark(&page, key)).to_have_attribute("data-mark", mark);
        expect(&card_mark(&page, key)).to_have_attribute("data-mark", mark);
    }

    // One that works is green, and each that waits is amber.
    expect(&tab_mark(&page, "working")).to_have_class(pattern("text-active", ""));
    for key in WAITING {
        expect(&tab_mark(&page, key)).to_have_class(pattern("text-attention", ""));
    }

    // The badge of an isolated one must not make its tab higher.
    for (key, _) in MARKS {
        expect(&tab_mark(&page, key)).to_have_attribute("width", "14");
    }
    expect(&tab(&page, "isolated").get_by_test_id("terminal-tab-isolated-badge")).to_be_visible();
    let heights = || -> Vec<f64> {
        page.read(
            r#"() => {
              const tabs = document.querySelectorAll('[data-testid="terminal-session-tab"], [data-testid="terminal-activity-tab"]');
              return [...tabs].map((tab) => Math.round(tab.getBoundingClientRect().height * 2) / 2);
            }"#,
            (),
        )
    };
    poll(heights).to_be(vec![28.0; MARKS.len() + 1]);
    expect(&page.locator(r#"[data-testid="terminal-session-tab"] .animate-pulse"#))
        .to_have_count(0);
}

fn tip_with_the_reason() {
    let page = open();
    // The reason and how long it has been, and the shell after it.
    let question = tab(&page, "question");
    question.hover();
    expect(&question)
        .to_have_accessible_description(pattern(r"^Asking you a question for 2m\b.*\bbash$", "i"));

    question.hover();
    let tips = page.get_by_role(&Role::of("tooltip"));
    let tip = tips.having_text("Asking you a question");
    expect(&tip).to_be_visible();
    let mark = tip.locator("svg[data-mark]");
    expect(&mark).to_have_count(1);
    expect(&mark).to_have_attribute("data-mark", "agent-question");
    expect(&mark).to_have_attribute("width", "12");

    // The card of a stopped one has no tip, so there is only the shell.
    let stopped = tab(&page, "stopped");
    stopped.hover();
    expect(&stopped).to_have_accessible_description(pattern("^(Git )?bash$", "i"));
    expect(&tips.having_text(pattern("bash", "i"))).to_be_visible();
    expect(&tips.locator("svg[data-mark]")).to_have_count(0);
}

fn same_name() {
    let page = open();
    let question = tab_mark(&page, "question");
    expect(&question).to_have_attribute(
        "aria-label",
        pattern(r"^Asking you a question for 2m\b", ""),
    );
    // Without a reason the name is that of the state.
    expect(&tab_mark(&page, "bare")).to_have_attribute("aria-label", "Thinking");

    for key in WAITING.into_iter().chain(["bare"]) {
        let are_same = || {
            let name = tab_mark(&page, key).get_attribute("aria-label");
            name.is_some() && name == card_mark(&page, key).get_attribute("aria-label")
        };
        poll(are_same).to_be(true);
    }

    // The time of a tab that waits goes on.
    expect(&question).to_have_attribute("aria-label", pattern(r"for 2m\b", ""));
    page.fast_forward(60_000);
    expect(&question).to_have_attribute("aria-label", pattern(r"for 3m\b", ""));
    let tab = tab(&page, "question");
    tab.hover();
    expect(&tab).to_have_accessible_description(pattern(r"^Asking you a question for 3m\b", ""));
}
