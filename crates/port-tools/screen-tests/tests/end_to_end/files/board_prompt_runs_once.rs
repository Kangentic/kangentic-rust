//! A prompt that a team saved on its board starts one agent, which gets all of its text.
//!
//! If quotes, a dollar sign or a second line got lost on the way to the agent, it would do something else than was asked. If the page
//! sent the prompt again as it loads anew, two agents would do the same work in one folder.
//!
//! The prompt lies in the file that the board shares, `kangentic.json`. `board_prompts.rs` has the same for a prompt in the older form.
use std::fs;

use serde_json::json;

use crate::agents::{Desk, settings};
use crate::board::{dismiss_onboarding, pick_prompt, wait_for_board};
use crate::expect::{expect, poll};
use crate::folders::Data;
use crate::locator::{Find, pattern};
use crate::recorder::starts_with;
use crate::runner::File;
use crate::steps::pause;

pub const FILE: File = File::free(&[(
    "a prompt of the board file runs once in a Command Terminal, after a reload of the page too",
    runs_once,
)]);

const NAME: &str = "Review this board";
const TEXT: &str = "Keep \"quoted words\" and a $42 budget.\nCheck the second line.";

/// Saves the prompt for the whole team, and gives back its id.
fn save_prompt(desk: &Desk) -> String {
    desk.page.read(
        "async ({ folder, name, text }) => {
          const project = await window.electronAPI.projects.getCurrent();
          if (!project) throw new Error('no project is open');
          await window.electronAPI.projects.setDefaultAgent(project.id, 'claude');
          const saved = await window.electronAPI.boardConfig.applyPromptChange(folder, {
            kind: 'create', scope: 'team', prompt: { id: 'p', name, body: text, icon: 'workflow' },
          });
          if (!saved.ok) throw new Error(`the prompt was not saved: ${JSON.stringify(saved)}`);
          return saved.files.team?.find((entry) => 'name' in entry && entry.name === name)?.id ?? '';
        }",
        json!({ "folder": desk.project.path(), "name": NAME, "text": TEXT }),
    )
}

fn runs_once() {
    let name = "board-prompt-runs-once";
    let data = Data::new(name);
    let file = data.path().join("claude-launches.jsonl");
    fs::write(&file, "").expect("a file for the starts");
    let record = file.display().to_string();
    let desk = Desk::open(
        data,
        name,
        &settings(&["claude"], "default"),
        &[("MOCK_CLAUDE_LAUNCH_RECORD", record.as_str())],
    );
    let page = &desk.page;
    let id = save_prompt(&desk);
    assert_ne!(id, "");
    let shared = fs::read_to_string(desk.project.path().join("kangentic.json"));
    assert!(shared.expect("the board's file").contains(NAME));

    pick_prompt(page, &id);
    let terminal = page.get_by_test_id("command-terminal-window");
    expect(&terminal).to_have_count(1);
    poll(|| starts_with(&file, TEXT))
        .until(|starts| matches!(starts.as_slice(), [only] if !only.resumed));
    let pane = terminal.get_by_test_id("command-bar-terminal-pane");
    expect(&pane).to_have_attribute("data-session-id", pattern(r"\S", ""));
    let session = pane.get_attribute("data-session-id").unwrap_or_default();

    page.reload();
    dismiss_onboarding(page);
    wait_for_board(page);
    expect(&pane).to_have_attribute("data-session-id", session);
    // Long enough for a second start to have written its line.
    pause(2_000);
    assert_eq!(starts_with(&file, TEXT).len(), 1);
}
