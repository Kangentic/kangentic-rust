//! How large a terminal is, in the page and for the agent that runs in it.
//!
//! The program tells every window of each real change of a terminal's size. These are the echoes. The grid of a terminal in the page says how
//! wide it is drawn, and an agent that fills its terminal writes down the width it drew at. A user sees whole lines only when all agree.
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

use crate::agents::{Desk, settings};
use crate::board::column_id;
use crate::expect::poll;
use crate::folders::Data;
use crate::locator::Find;
use crate::page::Page;
use crate::sessions::{scrollback, wait_for_task_session};

/// Keeps each width that a terminal in a task's window is drawn at. The terminal writes its width as a style with each change, so one that
/// lasts for less than a frame is kept too. A new terminal comes with its first width.
const WATCH_WIDTHS: &str = "() => {
  window.__windowWidths = [];
  window.__windowWidthObserver?.disconnect();
  const record = (screen) => {
    if (!screen.closest('#window-layer-root')) return;
    const width = Math.round(parseFloat(screen.style.width || '0'));
    if (width) window.__windowWidths.push(width);
  };
  const observer = new MutationObserver((changes) => {
    for (const { target, addedNodes } of changes) {
      if (target.classList?.contains('xterm-screen')) record(target);
      for (const added of addedNodes) {
        if (!(added instanceof HTMLElement)) continue;
        const screen = added.classList.contains('xterm-screen') ? added : added.querySelector('.xterm-screen');
        if (screen) record(screen);
      }
    }
  });
  observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['style'] });
  window.__windowWidthObserver = observer;
}";

/// Keeps each size that the program tells of this session.
const KEEP_ECHOES: &str = "(session) => {
  window.__ptyEchoes = [];
  window.__ptyEchoUnsubscribe?.();
  window.__ptyEchoUnsubscribe = window.electronAPI.sessions.onPtyResized((from, cols, rows, origin) => {
    if (from === session) window.__ptyEchoes.push({ cols, rows, origin });
  });
}";

/// A size that a terminal's process got.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Echo {
    pub cols: u32,
    pub rows: u32,
    /// Who asked for it, such as `desktop`.
    pub origin: String,
}

impl Echo {
    pub fn size(&self) -> (u32, u32) {
        (self.cols, self.rows)
    }
}

/// Begins to keep the echoes of a session. Those from before are forgotten.
#[track_caller]
pub fn keep_echoes(page: &Page, session: &str) {
    page.evaluate_with(KEEP_ECHOES, session);
}

/// All echoes so far, in their order.
#[track_caller]
pub fn echoes(page: &Page) -> Vec<Echo> {
    page.read("() => window.__ptyEchoes ?? []", Value::Null)
}

/// Waits until there are echoes and half a second brings no more of them.
#[track_caller]
pub fn settled_echoes(page: &Page, limit: u64) -> Vec<Echo> {
    let mut before = 0;
    poll(|| {
        let count = echoes(page).len();
        let state = match count {
            0 => "there is none",
            _ if count == before => "settled",
            _ => "there are more",
        };
        before = count;
        state
    })
    .timeout(limit)
    .pauses(&[500])
    .to_be("settled");
    echoes(page)
}

/// Begins to keep the widths of the terminal in a task's window. Those from before are forgotten.
#[track_caller]
pub fn watch_window_widths(page: &Page) {
    page.evaluate(WATCH_WIDTHS);
}

/// The different widths of the terminal in a task's window, in pixels. A width that comes again costs the agent nothing.
#[track_caller]
pub fn window_widths(page: &Page) -> BTreeSet<u32> {
    page.read("() => window.__windowWidths ?? []", Value::Null)
}

/// The width at which the agent drew last what its terminal shows. It writes it into its picture as `RULER-<columns>-`.
#[track_caller]
pub fn drawn_width(page: &Page, session: &str) -> Option<u32> {
    let text = scrollback(page, session);
    let rulers = text.split("RULER-").skip(1);
    rulers
        .filter_map(|rest| rest.split_once('-')?.0.parse().ok())
        .last()
}

/// Whether the program has seen the agent of this session draw. The program looks for that in what it is about to send to the windows, and
/// who reads the terminal takes that away. Then a cover stays over the terminal. So a test that reads what a terminal shows waits for this
/// before it reads it or opens a window.
#[track_caller]
pub fn has_drawn(page: &Page, session: &str) -> bool {
    page.read(
        "async (session) => Boolean((await window.electronAPI.sessions.getFirstOutput())[session])",
        session,
    )
}

/// A task whose agent fills its whole terminal, and draws it anew some time after each change of its size, as Claude does.
pub struct Drawing {
    pub desk: Desk,
    pub task: String,
    pub session: String,
}

impl Drawing {
    /// Waits until the terminal is in the panel and the agent runs. `delay` is what the agent takes to draw anew, in milliseconds.
    #[track_caller]
    pub fn start(name: &str, delay: &str) -> Self {
        let data = Data::new(name);
        let log = data.path().join("tui-resizes.log");
        let log_name = log.display().to_string();
        let environment = [
            ("MOCK_CLAUDE_TUI_REPAINT", "1"),
            ("MOCK_CLAUDE_TUI_REPAINT_DELAY_MS", delay),
            ("MOCK_CLAUDE_RESIZE_LOG", log_name.as_str()),
        ];
        let desk = Desk::open(data, name, &settings(&["claude"], "default"), &environment);
        let column = column_id(&desk.page, "Executing");
        let task = desk.task_in("Fills its terminal", "", &column);
        desk.page
            .locator("[data-testid=\"terminal-session-pane\"] .xterm-screen")
            .first()
            .wait_visible(30_000);
        // The terminal is there before the agent in it, and until then no change of a size can reach it.
        poll(|| has_begun(&log))
            .timeout(30_000)
            .pauses(&[100])
            .to_be(true);
        let session = wait_for_task_session(&desk.page, &task, 15_000);
        Self {
            desk,
            task,
            session,
        }
    }

    /// Opens the task's window by a click on its card, and waits for the terminal in it.
    #[track_caller]
    pub fn open_window(&self) {
        let page = &self.desk.page;
        page.locator(&format!("[data-task-id=\"{}\"]", self.task))
            .first()
            .click();
        page.locator("#window-layer-root .xterm-screen")
            .first()
            .wait_visible(15_000);
    }
}

/// Whether the agent has written its first line.
fn has_begun(log: &Path) -> bool {
    fs::read_to_string(log).is_ok_and(|text| text.lines().any(|line| line.starts_with("start:")))
}
