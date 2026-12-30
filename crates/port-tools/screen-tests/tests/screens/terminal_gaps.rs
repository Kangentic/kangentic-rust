//! Copy, paste and dragged files in a terminal. Without these a user can paste a command twice or in pieces, copy one that is broken over
//! two lines, or have the words for a drop lie over the terminal for good.
use serde_json::json;

use crate::app::{open_app, written_to_session};
use crate::expect::{expect, poll};
use crate::locator::{Click, Find, Locator};
use crate::page::{Open, Page, TERMINAL_TEXT};
use crate::runner::File;
use crate::terminal::fire_session_data;

pub const FILE: File = File::free(&[
    (
        "Ctrl+V and the menu paste the clipboard once, in brackets only when the program asked for them",
        pastes_once,
    ),
    (
        "an empty clipboard pastes nothing, not even the brackets",
        pastes_nothing,
    ),
    (
        "copying a selection takes a wrapped line whole, and Ctrl+C interrupts only with nothing selected",
        copies_a_wrapped_line,
    ),
    (
        "wide characters are copied as printed, with no spaces put between them",
        copies_wide_letters,
    ),
    (
        "on macOS Cmd+C copies the selection and Ctrl+C still interrupts",
        copies_on_macos,
    ),
    (
        "dragged files show the drop hint until they leave or drop, and dragged text shows none",
        shows_the_hint_for_files,
    ),
]);

/// What Ctrl+C sends to the program.
const INTERRUPT: &str = "\u{3}";

/// A Command Terminal that has the keyboard, on an empty screen.
struct Terminal {
    page: Page,
    session: String,
    columns: usize,
}

impl Terminal {
    #[track_caller]
    fn open() -> Self {
        Self::open_with("")
    }

    /// `after` is one more seed.
    #[track_caller]
    fn open_with(after: &str) -> Self {
        let how = Open {
            switches: TERMINAL_TEXT,
            ..Open::default()
        };
        let page = open_app(&how, &[include_str!("seeds/terminal_gaps.js"), after]);
        page.wait_for_selector("text=Kangentic", 15_000);
        page.get_by_test_id("board-command-terminal").click();
        page.get_by_test_id("command-terminal-start-new").click();
        let its_session = || {
            page.read::<String>(
                "async () => (await window.electronAPI.sessions.list()).find((session) => session.transient)?.id ?? ''",
                (),
            )
        };
        let session = poll(its_session).until(|id| !id.is_empty());
        page.evaluate_with("(id) => { window.__mockFireFirstOutput(id); }", &session);

        let mut terminal = Self {
            page,
            session,
            columns: 0,
        };
        let keys = terminal.inside(".xterm-helper-textarea");
        expect(&keys).to_be_attached();
        keys.focus();

        let rows = terminal.inside(".xterm-rows");
        // What comes while the terminal still loads is dropped, so it is said again until it shows.
        let mark = "ready-mark";
        let text = || {
            terminal.say(&format!("{mark}\r\n"));
            rows.inner_text()
        };
        poll(text).until(|text| text.contains(mark));
        terminal.say("\u{1b}[2J\u{1b}[3J\u{1b}[H");
        expect(&rows).not().to_contain_text(mark);

        let columns = || {
            terminal.page.read::<usize>(
                "(id) => window.electronAPI.sessions.__resizeCalls.filter((call) => call.sessionId === id).at(-1)?.cols ?? 0",
                &terminal.session,
            )
        };
        terminal.columns = poll(columns).until(|columns| *columns > 0);
        terminal
    }

    fn inside(&self, selector: &str) -> Locator {
        self.page
            .get_by_test_id("command-terminal-window")
            .locator(selector)
    }

    /// Lets the program write this.
    #[track_caller]
    fn say(&self, text: &str) {
        fire_session_data(&self.page, &self.session, text);
    }

    /// Lets it ask for brackets around what is pasted.
    #[track_caller]
    fn ask_for_brackets(&self) {
        self.say("\u{1b}[?2004hbrackets-on\r\n");
        expect(&self.inside(".xterm-rows")).to_contain_text("brackets-on");
    }

    #[track_caller]
    fn written(&self) -> String {
        written_to_session(&self.page, &self.session)
    }

    #[track_caller]
    fn copied(&self) -> Vec<String> {
        self.page
            .read("() => window.electronAPI.clipboard.__writeTextCalls", ())
    }

    #[track_caller]
    fn set_clipboard(&self, text: &str) {
        self.page
            .evaluate_with("(text) => { window.__clipboardText = text; }", text);
    }

    /// Three clicks on the first row select the whole line that begins there.
    #[track_caller]
    fn select_first_line(&self) {
        let row = self.inside(".xterm-rows > div").first();
        let middle = row.bounding_box().height / 2.0;
        row.click_with(Click {
            count: 3,
            position: Some((20.0, middle)),
            force: true,
            ..Click::default()
        });
    }

    /// What the menu of a right click tells the page, for the middle of the terminal.
    #[track_caller]
    fn choose_in_menu(&self, entry: &str) {
        let (x, y) = self.inside(".xterm").bounding_box().middle();
        self.page.evaluate_with(
            "([entry, x, y]) => { window.dispatchEvent(new CustomEvent(entry, { detail: { x, y } })); }",
            json!([entry, x, y]),
        );
    }
}

fn pastes_once() {
    let terminal = Terminal::open();
    let page = &terminal.page;
    let written = || terminal.written();

    terminal.set_clipboard("echo one\necho two");
    page.press("Control+v");
    let mut so_far = String::from("echo one\recho two");
    poll(written).to_be(so_far.as_str());

    // The browser tells of the same paste, and that must add nothing.
    terminal.inside(".xterm-helper-textarea").evaluate(
        "(textarea) => {
          const clipboardData = new DataTransfer();
          clipboardData.setData('text/plain', 'from the browser');
          textarea.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
        }",
    );
    page.type_text("z");
    so_far.push('z');
    poll(written).to_be(so_far.as_str());

    terminal.choose_in_menu("terminal-paste");
    so_far.push_str("echo one\recho two");
    poll(written).to_be(so_far.as_str());

    // One pair of brackets around all of it, also when it is large.
    terminal.ask_for_brackets();
    let large = "a line of a large paste\n".repeat(20_000);
    terminal.set_clipboard(&large);
    page.press("Control+v");
    let sent = large.replace('\n', "\r");
    so_far.push_str(&format!("\u{1b}[200~{sent}\u{1b}[201~"));
    poll(|| written().len()).to_be(so_far.len());
    assert!(
        written() == so_far,
        "it is as long as it should be, and not the same"
    );
}

fn pastes_nothing() {
    let terminal = Terminal::open();
    terminal.ask_for_brackets();
    terminal.page.press("Control+v");
    // Without a text it looks for an image, and there is none.
    poll(|| terminal.page.evaluate("() => window.__imageReads")).to_be(1);
    terminal.page.type_text("z");
    poll(|| terminal.written()).to_be("z");
}

fn copies_a_wrapped_line() {
    let terminal = Terminal::open();
    let page = &terminal.page;
    let copied = || terminal.copied();
    let flags = "--flag ".repeat(terminal.columns.div_ceil(5));
    let command = format!("run {flags}end-of-command");
    let command = command.as_str();
    terminal.say(&format!("{command}\r\n"));
    // It is longer than a row, so its end is on the second one.
    expect(&terminal.inside(".xterm-rows > div").nth(1)).to_contain_text("end-of-command");

    page.press("Control+c");
    poll(|| terminal.written()).to_be(INTERRUPT);
    assert_eq!(copied(), [""; 0]);

    terminal.select_first_line();
    page.press("Control+c");
    poll(copied).to_be([command]);

    terminal.select_first_line();
    page.press("Control+Shift+C");
    poll(copied).to_be([command; 2]);
    terminal.choose_in_menu("terminal-copy");
    poll(copied).to_be([command; 3]);
    assert_eq!(terminal.written(), INTERRUPT);
}

fn copies_wide_letters() {
    let terminal = Terminal::open();
    let line = "日本語のパス ✅ 🔥 done";
    terminal.say(&format!("{line}\r\n"));
    expect(&terminal.inside(".xterm-rows")).to_contain_text("done");
    terminal.select_first_line();
    terminal.page.press("Control+c");
    poll(|| terminal.copied()).to_be([line]);
}

fn copies_on_macos() {
    let terminal = Terminal::open_with("window.__mockPlatform = 'darwin';");
    terminal.say("copy me\r\n");
    expect(&terminal.inside(".xterm-rows")).to_contain_text("copy me");
    terminal.page.press("Control+c");
    poll(|| terminal.written()).to_be(INTERRUPT);
    terminal.select_first_line();
    terminal.page.press("Meta+c");
    poll(|| terminal.copied()).to_be(["copy me"]);
    assert_eq!(terminal.written(), INTERRUPT);
}

/// Something that is dragged over the middle of the terminal.
struct Drag<'a> {
    terminal: &'a Terminal,
    has_files: bool,
}

impl Drag<'_> {
    /// Sends one event of a drag to what lies under the mouse now, or to the element that got the last one.
    #[track_caller]
    fn send(&self, event: &str, to_the_last: bool) {
        let place = self.terminal.inside(".xterm").bounding_box().middle();
        self.terminal.page.evaluate_with(
            "([name, hasFiles, toTheLast, [x, y]]) => {
              const element = toTheLast ? window.__dragTarget : document.elementFromPoint(x, y);
              const dataTransfer = new DataTransfer();
              if (hasFiles) dataTransfer.items.add(new File(['x'], 'notes.txt'));
              else dataTransfer.setData('text/plain', 'just words');
              element.dispatchEvent(new DragEvent(name, { dataTransfer, bubbles: true, cancelable: true }));
              window.__dragTarget = element;
            }",
            json!([event, self.has_files, to_the_last, place]),
        );
    }

    /// Comes over the terminal. That wakes a layer over it, and what is dragged is over that one next, as in a browser.
    #[track_caller]
    fn enter(&self) {
        let page = &self.terminal.page;
        self.send("dragenter", false);
        page.evaluate("() => { window.__firstTarget = window.__dragTarget; }");
        self.send("dragenter", false);
        page.evaluate(
            "() => {
              const first = window.__firstTarget;
              if (first !== window.__dragTarget) first.dispatchEvent(new DragEvent('dragleave', { bubbles: true }));
            }",
        );
    }
}

fn shows_the_hint_for_files() {
    let terminal = Terminal::open();
    let hint = terminal.page.get_by_text("Drop files to insert path");
    let drag = |has_files: bool| {
        let drag = Drag {
            terminal: &terminal,
            has_files,
        };
        drag.enter();
        drag
    };

    let words = drag(false);
    expect(&hint).to_have_count(0);
    words.send("dragleave", true);

    let files = drag(true);
    expect(&hint).to_be_visible();
    files.send("dragleave", true);
    expect(&hint).to_have_count(0);

    let files = drag(true);
    expect(&hint).to_be_visible();
    files.send("drop", true);
    expect(&hint).to_have_count(0);
    poll(|| terminal.written()).until(|written| written.contains("file.txt"));
}
