//! A saved prompt runs in the project it was picked in, once, and its agent gets all of its text.
//!
//! Two projects here have a prompt with the same id. If the program took the other one, an agent would work in the wrong repository. If the
//! page sent it again as it finds its terminal after a reload, two agents would do the same work.
//!
//! The prompts are saved in the older form, among a project's own settings. `board_prompt_runs_once.rs` has the form of today.
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::settings;
use crate::board::{create_project, dismiss_onboarding, wait_for_board};
use crate::expect::{expect, poll};
use crate::folders::{Data, Project};
use crate::locator::{Find, pattern};
use crate::page::Page;
use crate::program::{App, Start};
use crate::runner::File;
use crate::steps::pause;

pub const FILE: File = File::free(&[(
    "a saved prompt opens in its board, and reattaching does not submit it again",
    runs_in_its_own_project,
)]);

const PROMPT: &str = "e2e-board-prompt";
const TEXT_ONE: &str = "Keep \"quoted words\" and a $42 budget.\nCheck the résumé and café.";
const TEXT_TWO: &str = "Use the second board.\nKeep this second line.";

/// What the mock writes down about each of its starts.
#[derive(Debug, Deserialize)]
struct Launch {
    cwd: PathBuf,
    prompt: Option<String>,
    resumed: bool,
}

/// The starts with this prompt.
fn launches(file: &Path, text: &str) -> Vec<Launch> {
    let lines = fs::read_to_string(file).expect("the starts of the agent");
    // The agent may be in the middle of a line.
    lines
        .lines()
        .filter_map(|line| serde_json::from_str::<Launch>(line).ok())
        .filter(|launch| launch.prompt.as_deref() == Some(text))
        .collect()
}

/// The folder behind all links. The port keeps a link where a test made its project.
fn real(folder: &Path) -> PathBuf {
    fs::canonicalize(folder).expect("a folder that is there")
}

/// Whether there was one start, a new one, in this project.
fn is_one_in(launches: &[Launch], project: &Project) -> bool {
    matches!(launches, [only] if !only.resumed && real(&only.cwd) == real(project.path()))
}

/// Saves the prompt with this text for the project that is open, and gives back what the program says of it.
fn save_prompt(page: &Page, project: &Project, text: &str) -> Value {
    page.evaluate_with(
        "async ({ folder, id, text }) => {
          const project = await window.electronAPI.projects.getCurrent();
          if (!project) throw new Error('no project is open');
          await window.electronAPI.projects.setDefaultAgent(project.id, 'claude');
          const overrides = await window.electronAPI.config.getProjectOverridesByPath(folder);
          return window.electronAPI.config.setProjectOverridesByPath(folder, {
            ...overrides,
            boardPrompts: { custom: [{ id, name: 'Review this board', body: text, icon: 'workflow' }] },
          });
        }",
        json!({ "folder": project.path(), "id": PROMPT, "text": text }),
    )
}

fn pick_prompt(page: &Page) {
    page.get_by_test_id("board-prompts-picker").click();
    page.get_by_test_id(&format!("board-prompt-option-{PROMPT}"))
        .click();
}

fn runs_in_its_own_project() {
    let data = Data::new("board-prompts");
    let (one, two) = (
        Project::new("board-prompts-one"),
        Project::new("board-prompts-two"),
    );
    let file = data.path().join("claude-launches.jsonl");
    fs::write(&file, "").expect("a file for the starts");
    let record = file.display().to_string();
    data.write_settings(&settings(&["claude"], "default"));
    let how = Start {
        environment: &[("MOCK_CLAUDE_LAUNCH_RECORD", record.as_str())],
        ..Start::default()
    };
    let app = App::start_with(&data, &how);
    let page = app.page();
    for (project, text) in [(&two, TEXT_TWO), (&one, TEXT_ONE)] {
        create_project(&app, project);
        let saved = save_prompt(&page, project, text);
        assert_eq!(saved["persisted"], true);
    }

    pick_prompt(&page);
    let terminal = page.get_by_test_id("command-terminal-window");
    expect(&terminal).to_have_count(1);
    poll(|| launches(&file, TEXT_ONE)).until(|launches| is_one_in(launches, &one));
    let pane = terminal.get_by_test_id("command-bar-terminal-pane");
    expect(&pane).to_have_attribute("data-session-id", pattern(r"\S", ""));
    let first = pane.get_attribute("data-session-id").unwrap_or_default();

    page.reload();
    dismiss_onboarding(&page);
    wait_for_board(&page);
    expect(&pane).to_have_attribute("data-session-id", &first);
    // Long enough for a second start to have written its line.
    pause(2_000);
    assert_eq!(launches(&file, TEXT_ONE).len(), 1);

    app.open_by_path(two.path());
    page.reload();
    wait_for_board(&page);
    pick_prompt(&page);
    poll(|| launches(&file, TEXT_TWO)).until(|launches| is_one_in(launches, &two));
    expect(&terminal).to_have_count(1);
    expect(&pane)
        .not()
        .to_have_attribute("data-session-id", &first);
}
