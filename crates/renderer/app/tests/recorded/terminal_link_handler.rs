//! What a link that a program wrote into the terminal does on a click and on a hover.

use std::rc::Rc;

use kangentic_shared_types::LinkClickTarget;
use kangentic_ui_app::hooks::use_terminal::terminal_link_handler::TerminalLinkHandler;
use kangentic_ui_utils_board::input::keybindings::ClickModifiers;
use kangentic_ui_utils_text::page::Timers;
use kangentic_ui_utils_text::terminal::terminal_links::buffer_line_text::{CellPoint, CellRange};
use kangentic_ui_utils_text::terminal::terminal_links::link_gesture::{
    LinkPress, TerminalLinkGesture,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_targets::{
    TerminalLinkBrowser, TerminalLinkTargets,
};
use kangentic_ui_utils_text::terminal::terminal_links::link_tip::{
    LinkHover, LinkTip, TerminalLinkKind,
};
use serde_json::json;

use crate::cases;
use crate::page::{FakeTimers, Log};

const PLAIN: ClickModifiers = ClickModifiers {
    ctrl_key: false,
    meta_key: false,
    alt_key: false,
    shift_key: false,
};
const CONTROL: ClickModifiers = ClickModifiers {
    ctrl_key: true,
    ..PLAIN
};
const SHIFT: ClickModifiers = ClickModifiers {
    shift_key: true,
    ..PLAIN
};

fn hover_of(kind: TerminalLinkKind) -> LinkHover {
    LinkHover {
        client_y: 5.0,
        range: CellRange {
            start: CellPoint { x: 1, y: 1 },
            end: CellPoint { x: 4, y: 1 },
        },
        kind,
        osc8_uri: None,
    }
}

fn targets(log: &Log, click_opens: LinkClickTarget, has_browser: bool) -> Rc<TerminalLinkTargets> {
    struct LoggedBrowser(Log);
    impl TerminalLinkBrowser for LoggedBrowser {
        fn open(&self, url: &str) {
            self.0.add(format!("kangentic {url}"));
        }
    }
    let (browser_log, log) = (log.clone(), log.clone());
    Rc::new(TerminalLinkTargets {
        get_browser: Box::new(move || {
            has_browser
                .then(|| Rc::new(LoggedBrowser(browser_log.clone())) as Rc<dyn TerminalLinkBrowser>)
        }),
        open_external: Box::new(move |url| log.add(format!("default {url}"))),
        read_click_target: Box::new(move || click_opens),
        is_mac: false,
    })
}

/// Writes down what a hover says, as the recorder does.
struct LoggedHovers(Log);

impl LinkTip for LoggedHovers {
    fn show(&self, hover: LinkHover) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the recorder's places are whole"
        )]
        let mut said =
            json!({ "clientY": hover.client_y as i64, "range": hover.range, "kind": hover.kind });
        if let Some(uri) = hover.osc8_uri {
            said["osc8Uri"] = uri.into();
        }
        self.0.add(format!("hover {said}"));
    }

    fn leave(&self) {
        self.0.add("leave");
    }
}

#[test]
fn opens_a_link_that_a_program_wrote() {
    for case in cases("terminal-link-handler") {
        let log = Log::default();
        let timers = FakeTimers::new();
        let gesture = TerminalLinkGesture::new(
            Rc::clone(&timers) as Rc<dyn Timers>,
            false,
            Some(Box::new(|_, _| true)),
        );
        // A press that is down and claimed lets a plain release open the link.
        if case.argument(2) {
            gesture.note_link_hover(Some(hover_of(TerminalLinkKind::Url)));
            gesture.pressed(&LinkPress {
                button: 0,
                modifiers: PLAIN,
                client_x: 0.0,
                client_y: 0.0,
                held_keyboard: true,
            });
        }
        gesture.set_tip(Rc::new(LoggedHovers(log.clone())));
        let handler = TerminalLinkHandler {
            targets: targets(&log, case.argument(0), case.argument(1)),
            gesture: Some(gesture),
        };
        let clicks = [PLAIN, CONTROL, SHIFT];
        for uri in [
            "https://example.com/x",
            "file:///etc/hosts",
            "nothing",
            "javascript:alert(1)",
            "vscode://file/etc/hosts",
            "https://",
            "",
        ] {
            clicks.iter().for_each(|click| handler.activate(click, uri));
        }
        let range = CellRange {
            start: CellPoint { x: 1, y: 2 },
            end: CellPoint { x: 3, y: 4 },
        };
        handler.hover(7.0, "https://example.com/x", range);
        handler.leave();
        case.assert_returns(&log.take());
    }
}
