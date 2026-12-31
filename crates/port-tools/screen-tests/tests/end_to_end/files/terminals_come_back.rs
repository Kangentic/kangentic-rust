//! A person loses work when a running Command Terminal or a task window does not come back after a restart, comes back twice, or comes back
//! as a new conversation in place of the one they had.
use std::fs;

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::agents::settings;
use crate::board::{
    column_id, create_project, create_task, dismiss_onboarding, move_task, project_id, task_id,
    wait_for_board,
};
use crate::expect::{expect, poll};
use crate::folders::{Data, Project, git};
use crate::locator::{Find, Locator};
use crate::page::Page;
use crate::processes::{all, command_of, end, is_running, variables_of};
use crate::program::{App, Start, is_port};
use crate::recorder::{Launch, Recorder};
use crate::runner::File;
use crate::sessions::wait_for_task_session;
use crate::steps::set_timeout;
use crate::terminals::{
    Terminal, earlier, press_panel_keys, start_next_terminal, terminals, wait_until_it_goes_on,
    windows, write_in,
};

pub const FILE: File = File::free(&[
    (
        "a killed app brings its running terminal back as it was, and starts nothing for a conversation that is gone",
        comes_back_after_a_hard_end,
    ),
    (
        "the panel opens after a restart only when it was showing and a terminal came back",
        opens_the_panel_only_when_it_was_open,
    ),
    (
        "a picked prompt is sent once to a terminal of its own, with the panel hidden before the next pick too",
        sends_a_prompt_once,
    ),
    (
        "picking another branch ends the agent of the terminal and starts one new one in its place",
        starts_anew_on_another_branch,
    ),
    (
        "the task windows of a project come back after a switch away and after a restart",
        keeps_the_task_windows,
    ),
]);

/// What a terminal may take to run, once the program does.
const A_START: u64 = 30_000;
/// The same after a restart. A home of Claude that is new can make the first agents wait.
const A_RESTART: u64 = 60_000;

/// Waits until this many terminals run and each agent has said which conversation it has.
#[track_caller]
fn wait_for_terminals(page: &Page, count: usize, limit: u64) -> Vec<Terminal> {
    poll(|| {
        let rows = terminals(page);
        rows.len() == count && rows.iter().all(|row| row.conversation.is_some())
    })
    .timeout(limit)
    .to_be(true);
    terminals(page)
}

#[track_caller]
fn wait_for_terminal(page: &Page, limit: u64) -> Terminal {
    wait_for_terminals(page, 1, limit).swap_remove(0)
}

/// Waits until the program has brought back what it can.
#[track_caller]
fn wait_for_the_restore(page: &Page, project: &str) {
    page.evaluate_with(
        "(id) => {
          window.__isRestored = false;
          window.electronAPI.sessions.waitForCommandTerminalRestore(id).then(() => { window.__isRestored = true; });
        }",
        project,
    );
    page.wait_for_function("() => window.__isRestored === true", Value::Null, A_RESTART);
}

/// Starts the first terminal, and nothing more opens with it.
#[track_caller]
fn start_first_terminal(page: &Page) {
    crate::terminals::start_first_terminal(page);
    expect(&windows(page)).timeout(20_000).to_have_count(1);
}

/// The conversation of a terminal, once `wait_for_terminals` has seen that it has one.
#[track_caller]
fn conversation_of(terminal: &Terminal) -> &str {
    let conversation = terminal.conversation.as_deref();
    conversation.expect("the conversation of a terminal")
}

/// A task window as the settings keep it: its task, where it is, and its state.
type Window = (String, Value, Value);

/// The folders of a case, and an agent that writes down its starts. A restart works on the same ones.
struct Run {
    recorder: Recorder,
    project: Project,
    /// The user's home, with what Claude keeps. The program looks for a conversation there, wherever Claude's own folder is.
    home: Data,
    data: Data,
}

impl Run {
    fn new(name: &str) -> Self {
        let data = Data::new(name);
        let recorder = Recorder::new(&data, "claude", true);
        let mut settings = settings(&["claude"], "default");
        settings["agent"]["cliPaths"]["claude"] = json!(recorder.program);
        data.write_settings(&settings);
        Self {
            recorder,
            project: Project::new(name),
            home: Data::home(name),
            data,
        }
    }

    /// Takes away what Claude kept of a conversation.
    #[track_caller]
    fn forget(&self, conversation: &str) {
        let folder = self.home.path().join(".claude/projects");
        let file = folder
            .join(self.project.claude_folder())
            .join(format!("{conversation}.jsonl"));
        fs::remove_file(file).expect("what Claude kept of the conversation");
    }

    #[track_caller]
    fn start(&self) -> App {
        let folder = self.project.claude_folder();
        let home = self.home.path().display().to_string();
        let claude = self.home.path().join(".claude").display().to_string();
        let how = Start {
            environment: &[
                ("HOME", home.as_str()),
                ("CLAUDE_CONFIG_DIR", claude.as_str()),
                ("MOCK_CLAUDE_TRANSCRIPT_FOLDER", folder.as_str()),
            ],
            ..Start::default()
        };
        App::start_with(&self.data, &how)
    }

    /// Starts the program for the first time, and opens the project.
    #[track_caller]
    fn first_start(&self) -> App {
        let app = self.start();
        create_project(&app, &self.project);
        app
    }

    /// Starts it on what the last one kept. The settings stay as they are, because they hold which windows were open.
    #[track_caller]
    fn start_again(&self) -> App {
        let app = self.start();
        create_project(&app, &self.project);
        app
    }

    /// Each start of an agent in a terminal, in order. The program also starts it to ask for its version, and to have a text written.
    fn launches(&self) -> Vec<Launch> {
        let mut launches = self.recorder.launches();
        launches.retain(|launch| {
            let has = |flag: &str| launch.args.iter().any(|argument| argument == flag);
            has("--settings") && !has("--print") && !has("-p")
        });
        launches
    }

    /// The settings on disk. The program can be in the middle of writing them.
    fn kept_settings(&self) -> Option<Value> {
        let text = fs::read_to_string(self.data.path().join("config.json")).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// The project whose panel opens after a restart.
    fn open_panel(&self) -> Option<String> {
        let settings = self.kept_settings()?;
        settings["commandTerminalOpenProjectId"]
            .as_str()
            .map(ToOwned::to_owned)
    }

    /// The task windows that are kept for a project: the task, where the window is, and its state.
    fn kept_windows(&self, project: &str) -> Vec<Window> {
        let settings = self.kept_settings().unwrap_or_default();
        let windows = settings["workspaceByProject"][project]["windows"].as_array();
        let mut windows: Vec<Window> = windows
            .into_iter()
            .flatten()
            .map(|window| {
                let task = window["taskId"].as_str().unwrap_or_default().to_owned();
                (task, window["geometry"].clone(), window["state"].clone())
            })
            .collect();
        windows.sort_by(|one, other| one.0.cmp(&other.0));
        windows
    }

    /// Asks the project's database, as long as it is there and has the answer.
    fn ask<T>(
        &self,
        project: &str,
        question: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Option<T> {
        let file = self
            .data
            .path()
            .join("projects")
            .join(format!("{project}.db"));
        let database = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        question(&database).ok()
    }

    /// The conversations that somebody used and nobody ended, by their names: what a restart has to bring back.
    fn open_conversations(&self, project: &str) -> Option<Vec<String>> {
        self.ask(project, |database| {
            let mut rows = database.prepare(
                "SELECT agent_session_id FROM command_terminal_history
                 WHERE touched_at IS NOT NULL AND ended_at IS NULL ORDER BY agent_session_id",
            )?;
            rows.query_map([], |row| row.get(0))?.collect()
        })
    }

    /// The name, the model and the effort of a conversation on disk.
    fn kept_choices(&self, project: &str, conversation: &str) -> Option<[Option<String>; 3]> {
        self.ask(project, |database| {
            database.query_row(
                "SELECT label, model, effort FROM command_terminal_history WHERE agent_session_id = ?1",
                [conversation],
                |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
            )
        })
    }

    /// The processes of the program. Those of the port are its core and what holds its terminals, and each is known by the data folder of
    /// this case that it was started with. The window that stands in for the real one is not among them.
    fn processes(&self, app: &App) -> Vec<u32> {
        if !is_port() {
            return vec![app.process()];
        }
        let own = format!("KANGENTIC_DATA_DIR={}", self.data.path().display());
        let is_own = |process: &u32| {
            let command = command_of(*process);
            let is_part = |part: &String| part == "core" || part == "terminals";
            command.get(1).is_some_and(is_part) && variables_of(*process).contains(&own)
        };
        all().into_iter().filter(is_own).collect()
    }

    /// Ends the program with no chance to save anything, and waits until its agents are gone too. No page of it may be left.
    #[track_caller]
    fn end_hard(&self, app: App) {
        let program = self.processes(&app);
        if program.is_empty() {
            panic!("no process of the program was found");
        }
        for process in &program {
            // The one that holds the terminals can end by itself once the core has. The claim below says whether all are gone.
            end(*process);
        }
        let agents = self.launches().into_iter().map(|launch| launch.pid);
        let ended: Vec<u32> = program.into_iter().chain(agents).collect();
        let still_there = || -> Vec<u32> {
            let ended = ended.iter().copied();
            ended.filter(|process| is_running(*process)).collect()
        };
        poll(still_there).timeout(30_000).to_be(Vec::<u32>::new());
        app.close();
    }
}

/// What stands behind this flag.
fn value_after<'a>(arguments: &'a [String], flag: &str) -> Option<&'a str> {
    let place = arguments.iter().position(|argument| argument == flag)?;
    arguments.get(place + 1).map(String::as_str)
}

fn comes_back_after_a_hard_end() {
    set_timeout(240_000);
    let run = Run::new("terminals-killed");
    let app = run.first_start();
    let page = app.page();
    let project = project_id(&page);
    start_first_terminal(&page);
    wait_for_terminal(&page, A_START);
    start_next_terminal(&page);
    let both = wait_for_terminals(&page, 2, A_START);
    let (gone, kept) = (&both[0], &both[1]);
    for terminal in &both {
        write_in(&page, &terminal.id);
    }
    page.evaluate_with(
        "(id) => window.electronAPI.sessions.renameTransient(id, 'Release notes')",
        &kept.id,
    );
    page.evaluate_with(
        "(id) => window.electronAPI.sessions.injectSettings({ sessionId: id, agent: 'claude', model: 'sonnet', effort: 'high' })",
        &kept.id,
    );
    let mut open = vec![
        conversation_of(gone).to_owned(),
        conversation_of(kept).to_owned(),
    ];
    open.sort();
    poll(|| run.open_conversations(&project))
        .timeout(15_000)
        .to_be(Some(open));
    let choices = ["Release notes", "sonnet", "high"].map(|choice| Some(choice.to_owned()));
    poll(|| run.kept_choices(&project, conversation_of(kept)))
        .timeout(15_000)
        .to_be(Some(choices));
    poll(|| run.open_panel())
        .timeout(15_000)
        .to_be(Some(project.clone()));
    drop(page);
    run.end_hard(app);
    run.forget(conversation_of(gone));
    let before = run.launches().len();

    let app = run.start_again();
    let page = app.page();
    let restored = wait_for_terminal(&page, A_RESTART);
    assert_eq!(
        (
            &restored.slot,
            &restored.conversation,
            restored.label.as_deref()
        ),
        (&kept.slot, &kept.conversation, Some("Release notes"))
    );
    wait_until_it_goes_on(&page, &restored.id, conversation_of(kept));
    // The panel opens once all that can come back is there. A start for the conversation that is gone would be written down by now.
    expect(&windows(&page)).timeout(20_000).to_have_count(1);
    let started = run.launches().split_off(before);
    assert_eq!(started.len(), 1);
    let arguments = &started[0].args;
    assert_eq!(
        value_after(arguments, "--resume"),
        Some(conversation_of(kept))
    );
    assert_eq!(value_after(arguments, "--model"), Some("sonnet"));
    assert_eq!(value_after(arguments, "--effort"), Some("high"));
    // Earlier drops a conversation that Claude has no more, and never lists one that runs.
    let earlier = earlier(&page, &project);
    assert!(earlier.is_empty(), "{earlier:?}");
}

fn opens_the_panel_only_when_it_was_open() {
    set_timeout(330_000);
    let run = Run::new("terminals-panel-reopen");
    let app = run.first_start();
    let page = app.page();
    let project = project_id(&page);
    start_first_terminal(&page);
    let terminal = wait_for_terminal(&page, A_START);
    write_in(&page, &terminal.id);
    press_panel_keys(&page);
    expect(&windows(&page)).to_have_count(0);
    drop(page);
    app.close_until_gone();

    comes_back_behind_a_closed_panel(&run, &project, &terminal);

    // The panel was open, so it opens over the terminal.
    let app = run.start_again();
    let page = app.page();
    wait_for_terminal(&page, A_RESTART);
    expect(&windows(&page)).timeout(20_000).to_have_count(1);
    drop(page);
    app.close_until_gone();
    assert_eq!(run.open_panel().as_deref(), Some(project.as_str()));

    run.forget(conversation_of(&terminal));
    stays_closed_over_nothing(&run, &project);
}

/// The panel was closed, so the terminal comes back and nobody sees it until the panel opens. It is left open.
#[track_caller]
fn comes_back_behind_a_closed_panel(run: &Run, project: &str, terminal: &Terminal) {
    let app = run.start_again();
    let page = app.page();
    let restored = wait_for_terminal(&page, A_RESTART);
    wait_for_the_restore(&page, project);
    wait_until_it_goes_on(&page, &restored.id, conversation_of(terminal));
    expect(&windows(&page)).to_have_count(0);
    press_panel_keys(&page);
    expect(&windows(&page)).timeout(15_000).to_have_count(1);
    poll(|| run.open_panel())
        .timeout(15_000)
        .to_be(Some(project.to_owned()));
    drop(page);
    app.close_until_gone();
}

/// The panel was open, and no conversation can come back. It stays closed and starts nothing.
#[track_caller]
fn stays_closed_over_nothing(run: &Run, project: &str) {
    let before = run.launches().len();
    let app = run.start_again();
    let page = app.page();
    wait_for_the_restore(&page, project);
    let rows = terminals(&page);
    assert!(rows.is_empty(), "{rows:?}");
    expect(&windows(&page)).to_have_count(0);
    // What the keys open comes later than a panel that would open by itself, and it is empty.
    press_panel_keys(&page);
    expect(&page.get_by_test_id("command-terminal-start-new"))
        .timeout(15_000)
        .to_be_visible();
    assert_eq!(run.launches().len(), before);
}

/// Saves a prompt for the whole team, and gives back the id that the program gave it.
#[track_caller]
fn save_prompt(run: &Run, page: &Page, name: &str, body: &str) -> String {
    page.read(
        "async ({ folder, name, body }) => {
          const saved = await window.electronAPI.boardConfig.applyPromptChange(folder, {
            kind: 'create', scope: 'team', prompt: { id: 'p', name, body, icon: 'workflow' },
          });
          if (!saved.ok) throw new Error(`The prompt was not saved: ${JSON.stringify(saved)}`);
          const prompt = saved.files.team.find((prompt) => 'id' in prompt && prompt.name === name);
          if (!prompt?.id) throw new Error('The saved prompt has no id');
          return prompt.id;
        }",
        json!({ "folder": run.project.path(), "name": name, "body": body }),
    )
}

fn sends_a_prompt_once() {
    set_timeout(150_000);
    let run = Run::new("terminals-prompt-once");
    let app = run.first_start();
    let page = app.page();
    let body = "Read the changes.\nThen say what is left.";
    let prompt = save_prompt(&run, &page, "What is left", body);
    let sent = || {
        let launches = run.launches().into_iter();
        let with_it = launches.filter(|launch| launch.args.iter().any(|argument| argument == body));
        with_it.count()
    };
    let pick = || {
        page.get_by_test_id("board-prompts-picker").click();
        page.get_by_test_id(&format!("board-prompt-option-{prompt}"))
            .click();
    };

    pick();
    let first = wait_for_terminal(&page, A_START);
    poll(sent).timeout(30_000).to_be(1);
    press_panel_keys(&page);
    expect(&windows(&page)).to_have_count(0);

    pick();
    let both = wait_for_terminals(&page, 2, A_START);
    expect(&windows(&page)).timeout(15_000).to_have_count(2);
    poll(sent).timeout(30_000).to_be(2);
    assert!(both.iter().any(|row| row.id == first.id));
    // The page that loads again takes both terminals over. What is typed into the second one comes later than a prompt sent again.
    page.reload();
    dismiss_onboarding(&page);
    wait_for_board(&page);
    write_in(&page, &both[1].id);
    assert_eq!(sent(), 2);
    assert_eq!(run.launches().len(), 2);
}

fn starts_anew_on_another_branch() {
    set_timeout(150_000);
    let run = Run::new("terminals-branch-pick");
    git(run.project.path(), &["branch", "develop"]);
    let app = run.first_start();
    let page = app.page();
    let project = project_id(&page);
    start_first_terminal(&page);
    let before = wait_for_terminal(&page, A_START);
    write_in(&page, &before.id);
    poll(|| run.launches().len()).timeout(30_000).to_be(1);
    let old_agent = run.launches()[0].pid;

    page.get_by_test_id("branch-picker-chip").click();
    page.locator("button:has-text(\"develop\")").click();

    // One terminal, and it is another one.
    poll(|| -> Vec<bool> {
        let rows = terminals(&page).into_iter();
        rows.map(|row| row.id != before.id).collect()
    })
    .timeout(30_000)
    .to_be(vec![true]);
    let after = wait_for_terminal(&page, A_START);
    assert_eq!(after.slot, before.slot);
    assert_ne!(after.conversation, before.conversation);
    poll(|| git(run.project.path(), &["branch", "--show-current"])).to_be("develop\n".to_owned());
    poll(|| is_running(old_agent)).timeout(30_000).to_be(false);
    expect(&page.get_by_test_id("command-bar-terminal-pane"))
        .to_have_attribute("data-session-id", after.id.as_str());
    write_in(&page, &after.id);
    poll(|| run.launches().len()).timeout(30_000).to_be(2);
    // The conversation of the agent that was ended can still go on.
    assert_eq!(earlier(&page, &project), [before.conversation]);
}

fn dialogs(page: &Page) -> Locator {
    page.get_by_test_id("task-detail-dialog")
}

const TITLES: [&str; 2] = ["Window one", "Window two"];

/// Where the two task windows are, side by side: left, top, width and height of the first, and then of the second.
#[track_caller]
fn places(page: &Page) -> Vec<f64> {
    TITLES
        .iter()
        .map(|title| dialogs(page).having_text(*title).bounding_box())
        .flat_map(|area| [area.x, area.y, area.width, area.height])
        .collect()
}

/// Waits until the windows stand still, and gives back where they are. They move as they come.
#[track_caller]
fn wait_for_places(page: &Page) -> Vec<f64> {
    let mut last = Vec::new();
    poll(|| {
        let before = std::mem::replace(&mut last, places(page));
        before == last
    })
    .pauses(&[500])
    .to_be(true);
    last
}

/// Makes the two tasks and opens the window of each. Gives back their ids in the order of the alphabet.
#[track_caller]
fn open_task_windows(page: &Page) -> Vec<String> {
    let planning = column_id(page, "Planning");
    let mut tasks = Vec::new();
    for title in TITLES {
        create_task(page, title, "Keeps its window");
        let task = task_id(page, title);
        move_task(page, &task, &planning);
        wait_for_task_session(page, &task, 30_000);
        tasks.push(task);
    }
    page.reload();
    dismiss_onboarding(page);
    wait_for_board(page);
    let column = page.locator("[data-swimlane-name=\"Planning\"]");
    for (count, title) in (1..).zip(TITLES) {
        // The first window can lie over the second card, so the card gets its click directly.
        column
            .get_by_text(title)
            .first()
            .dispatch_event("click", &json!({}));
        expect(&dialogs(page)).to_have_count(count);
    }
    tasks.sort();
    tasks
}

/// Opens another project, goes back, and does both once more by the sidebar, where the page stays.
#[track_caller]
fn switch_there_and_back(app: &App, project: &str, other: &Project) {
    create_project(app, other);
    let page = app.page();
    let other = project_id(&page);
    let button = |project: &str| page.get_by_test_id(&format!("project-name-{project}"));
    expect(&dialogs(&page)).to_have_count(0);
    button(project).click();
    expect(&dialogs(&page)).timeout(20_000).to_have_count(2);
    button(&other).dispatch_event("click", &json!({}));
    expect(&dialogs(&page)).to_have_count(0);
    button(project).click();
    expect(&dialogs(&page)).timeout(20_000).to_have_count(2);
}

fn keeps_the_task_windows() {
    set_timeout(240_000);
    let run = Run::new("terminals-workspace");
    let other = Project::new("terminals-workspace-other");
    let app = run.first_start();
    let page = app.page();
    let project = project_id(&page);
    let tasks = open_task_windows(&page);
    poll(|| -> Vec<String> {
        let windows = run.kept_windows(&project).into_iter();
        windows.map(|(task, _, _)| task).collect()
    })
    .timeout(15_000)
    .to_be(tasks.clone());
    let layout = run.kept_windows(&project);

    switch_there_and_back(&app, &project, &other);
    let shown = wait_for_places(&page);
    drop(page);
    app.close_until_gone();

    let app = run.start();
    // A page that loads again before its windows are back saves that there are none, in both programs.
    dialogs(&app.page()).nth(1).wait_visible(20_000);
    create_project(&app, &run.project);
    let page = app.page();
    for task in &tasks {
        wait_for_task_session(&page, task, A_RESTART);
    }
    expect(&dialogs(&page)).timeout(20_000).to_have_count(2);
    for title in TITLES {
        expect(&dialogs(&page).having_text(title)).to_have_count(1);
    }
    expect(&dialogs(&page).locator(".xterm"))
        .timeout(20_000)
        .to_have_count(2);
    // A pixel or two can go when the program works out where the windows are.
    poll(|| {
        let now = places(&page).into_iter().zip(&shown);
        now.map(|(now, before)| (now - before).abs())
            .fold(0.0, f64::max)
    })
    .until(|moved| *moved <= 3.0);
    assert_eq!(run.kept_windows(&project), layout);
}
