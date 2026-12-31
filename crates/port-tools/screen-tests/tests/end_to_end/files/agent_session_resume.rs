//! A task that comes back from Done goes on with the conversation it had, for each agent that can resume one.
//!
//! Each mock says `..._SESSION:<id>` for a new conversation and `..._RESUMED:<id>` for one that goes on. Agents that run hooks also get
//! their file of hooks in the project's folder.
use std::fs;
use std::rc::Rc;

use serde_json::Value;

use crate::agents::Desk;
use crate::board::{column_id, done_column, is_archived, move_task, set_default_agent, unarchive};
use crate::counted::present;
use crate::expect::poll;
use crate::runner::{File, shared};
use crate::sessions::{
    wait_for_scrollback, wait_for_task_scrollback, wait_for_task_session, wait_for_task_to_stop,
};
use crate::terminal_text::id_after;

pub const FILE: File = File::sharing(&[
    (
        "Agent suspend/resume pipeline > codex: moving Planning -> Done -> unarchive resumes with same session ID",
        codex,
    ),
    (
        "Agent suspend/resume pipeline > gemini: moving Planning -> Done -> unarchive resumes with same session ID",
        gemini,
    ),
    (
        "Agent suspend/resume pipeline > kimi: moving Planning -> Done -> unarchive resumes with same session ID",
        kimi,
    ),
    (
        "Agent suspend/resume pipeline > qwen: moving Planning -> Done -> unarchive resumes with same session ID",
        qwen,
    ),
    (
        "Agent suspend/resume pipeline > antigravity: moving Planning -> Done -> unarchive resumes with same session ID",
        antigravity,
    ),
]);

const AGENTS: [&str; 5] = ["codex", "gemini", "kimi", "qwen", "antigravity"];

/// A task whose agent runs.
struct Working {
    desk: Rc<Desk>,
    task: String,
    /// The first part of each word that the mock says.
    mock: &'static str,
    conversation: String,
}

fn start(agent: &str, mock: &'static str) -> Working {
    let desk = shared(|| Desk::start("agent-session-resume", &AGENTS, "acceptEdits"));
    set_default_agent(&desk.page, agent);
    let task = desk.plan(
        &format!("{agent} Resume"),
        &format!("Suspend/resume parity for {agent}"),
    );
    wait_for_task_session(&desk.page, &task, 15_000);
    let marker = format!("{mock}_SESSION:");
    let text = wait_for_task_scrollback(&desk.page, &task, &marker, 15_000).text;
    Working {
        conversation: present(id_after(&text, &marker), "conversation"),
        desk,
        task,
        mock,
    }
}

impl Working {
    /// Claims that this file in the project has our hooks. Without them the real agent would say nothing about its work.
    fn has_hooks(&self, file: &str, key: &str) {
        let file = self.desk.project.path().join(file);
        assert!(file.exists());
        let text = fs::read_to_string(file).expect("the file of hooks");
        let settings: Value = serde_json::from_str(&text).expect("hooks in JSON");
        assert!(settings[key].is_object(), "{settings}");
    }

    fn goes_to_done_and_back(&self) {
        let page = &self.desk.page;
        move_task(page, &self.task, &done_column(page));
        wait_for_task_to_stop(page, &self.task, 15_000);
        // By then the program has kept the conversation's id. Antigravity names it only as it ends.
        poll(|| is_archived(page, &self.task))
            .timeout(15_000)
            .to_be(true);
        unarchive(page, &self.task, &column_id(page, "Planning"));
        wait_for_task_session(page, &self.task, 15_000);
        let marker = format!("{}_RESUMED:", self.mock);
        let text = wait_for_scrollback(page, &marker, 15_000);
        let resumed = present(id_after(&text, &marker), "conversation that goes on");
        assert_eq!(resumed, self.conversation);
    }
}

fn codex() {
    start("codex", "MOCK_CODEX").goes_to_done_and_back();
}

fn gemini() {
    let working = start("gemini", "MOCK_GEMINI");
    working.has_hooks(".gemini/settings.json", "hooks");
    working.goes_to_done_and_back();
}

fn kimi() {
    start("kimi", "MOCK_KIMI").goes_to_done_and_back();
}

fn qwen() {
    let working = start("qwen", "MOCK_QWEN");
    // The mock says this only for a prompt that came with `-i`. A bare one would end Qwen after its first answer.
    let marker = "MOCK_QWEN_PROMPT:";
    let text = wait_for_task_scrollback(&working.desk.page, &working.task, marker, 15_000).text;
    let prompt = text.split_once(marker).map_or("", |(_, rest)| rest);
    assert_ne!(prompt.lines().next().unwrap_or_default(), "");
    working.has_hooks(".qwen/settings.json", "hooks");
    working.goes_to_done_and_back();
}

fn antigravity() {
    let working = start("antigravity", "MOCK_AGY");
    working.has_hooks(".agents/hooks.json", "kangentic-events");
    working.goes_to_done_and_back();
}
