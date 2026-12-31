//! A person who closes the program and opens it again finds the same work: the window of the task, and each terminal that ran in its place
//! with its conversation. When that breaks, the conversations are lost or begin anew, or one that the person stopped comes back.
//!
//! The second case ends the process that holds the terminals, as a crash of it does.
use std::cell::RefCell;
use std::path::PathBuf;

use crate::agents::settings;
use crate::board::{
    column_id, create_project, create_task, dismiss_onboarding, move_task, project_id, task_id,
    wait_for_board,
};
use crate::expect::{expect, poll};
use crate::folders::{Data, Project};
use crate::locator::Find;
use crate::page::Page;
use crate::processes::{Left, command_of, end, is_running, parent_of};
use crate::program::{App, Start};
use crate::runner::{File, shared};
use crate::sessions::{wait_for_running_session, wait_for_task_session};
use crate::steps::set_timeout;
use crate::terminals::{
    Terminal, earlier, press_panel_keys, start_first_terminal, start_next_terminal, stop,
    terminals, wait_until_it_goes_on, windows, write_in,
};

/// The second case starts from what the first one leaves.
pub const FILE: File = File::in_order(&[
    (
        "Command Terminal restart > a relaunch brings back the task, its window, and the running terminals in their slots",
        comes_back_after_a_restart,
    ),
    (
        "Command Terminal restart > a real pty host crash brings the terminal back in its slot, under its tag",
        comes_back_after_a_crash,
    ),
]);

const TITLE: &str = "Comes back";

/// Waits until this many terminals run.
#[track_caller]
fn wait_for_terminals(page: &Page, count: usize, limit: u64) {
    poll(|| terminals(page).len()).timeout(limit).to_be(count);
}

/// What the first case leaves on the board for the second.
#[derive(Clone)]
struct Board {
    task: String,
    project: String,
}

/// The folders that all three starts of the program work on.
struct Workspace {
    board: RefCell<Option<Board>>,
    project: Project,
    /// The user's home, with what Claude keeps. The program looks for a conversation there, wherever Claude's own folder is.
    home: Data,
    data: Data,
    /// Where the mock writes what it left behind.
    left: PathBuf,
}

impl Workspace {
    fn new() -> Self {
        let data = Data::new("command-terminal-restart");
        data.write_settings(&settings(&["claude"], "default"));
        Self {
            board: RefCell::default(),
            project: Project::new("command-terminal-restart"),
            home: Data::home("command-terminal-restart"),
            left: data.path().join("survivor.json"),
            data,
        }
    }

    /// Starts the program on what the last one kept. The settings stay as they are, because they hold which panel was open.
    #[track_caller]
    fn start(&self) -> App {
        let folder = self.project.claude_folder();
        let left = self.left.display().to_string();
        let home = self.home.path().display().to_string();
        let claude = self.home.path().join(".claude").display().to_string();
        let environment = [
            ("HOME", home.as_str()),
            ("CLAUDE_CONFIG_DIR", claude.as_str()),
            ("MOCK_CLAUDE_TRANSCRIPT_FOLDER", folder.as_str()),
            ("MOCK_CLAUDE_FAST_DETACH_RESULT_FILE", left.as_str()),
            ("MOCK_CLAUDE_FAST_DETACH_COMMAND_TERMINAL", "1"),
        ];
        let how = Start {
            environment: &environment,
            ..Start::default()
        };
        App::start_with(&self.data, &how)
    }

    /// The same, and the project is open again.
    #[track_caller]
    fn start_again(&self) -> App {
        let app = self.start();
        // A page that loads again before its windows are back saves that there are none, in both programs.
        app.page()
            .locator("[data-testid=\"task-detail-dialog\"]")
            .wait_visible(20_000);
        create_project(&app, &self.project);
        app
    }
}

/// What there was before the program closed.
struct Before {
    board: Board,
    /// Two that ran, and the one that was stopped.
    terminals: [Terminal; 3],
    left: Left,
}

/// Opens a task in its window and starts three terminals. The last of them is stopped.
#[track_caller]
fn fill(workspace: &Workspace, app: &App) -> Before {
    create_project(app, &workspace.project);
    let page = &app.page();
    create_task(page, TITLE, "Comes back with the terminals");
    let task = task_id(page, TITLE);
    move_task(page, &task, &column_id(page, "Planning"));
    page.reload();
    dismiss_onboarding(page);
    wait_for_board(page);
    wait_for_running_session(page);
    page.locator("[data-swimlane-name=\"Planning\"]")
        .locator(&format!("text={TITLE}"))
        .first()
        .click();
    page.locator("[data-testid=\"task-detail-dialog\"]")
        .wait_visible(10_000);

    start_first_terminal(page);
    wait_for_terminals(page, 1, 30_000);
    // The next terminal would leave a second process, if it started before the first one was written down.
    let left = Left::wait(&workspace.left, 20_000);
    start_next_terminal(page);
    wait_for_terminals(page, 2, 30_000);
    start_next_terminal(page);
    wait_for_terminals(page, 3, 30_000);

    poll(|| terminals(page).iter().all(|row| row.conversation.is_some()))
        .timeout(30_000)
        .to_be(true);
    let all = terminals(page);
    let slots: Vec<Option<&str>> = all.iter().map(|row| row.slot.as_deref()).collect();
    assert_eq!(slots, [Some("slot-1"), Some("slot-2"), Some("slot-3")]);
    for terminal in &all {
        write_in(page, &terminal.id);
    }
    assert_eq!(Some(&all[0].tag), left.tag.as_ref());
    stop(page, &all[2].id);
    wait_for_terminals(page, 2, 30_000);
    Before {
        board: Board {
            task,
            project: project_id(page),
        },
        terminals: all.try_into().expect("three terminals"),
        left,
    }
}

fn comes_back_after_a_restart() {
    set_timeout(240_000);
    let workspace = shared(Workspace::new);
    let app = workspace.start();
    let before = fill(&workspace, &app);
    app.close_until_gone();

    let app = workspace.start_again();
    has_come_back(&app, &before);
    app.close_until_gone();
    workspace.board.replace(Some(before.board));
}

#[track_caller]
fn has_come_back(app: &App, before: &Before) {
    let page = &app.page();
    let Before {
        board,
        terminals: [first, second, stopped],
        left,
    } = before;
    // A home of Claude that is new can make the first agents wait.
    wait_for_task_session(page, &board.task, 60_000);
    wait_for_terminals(page, 2, 60_000);
    // Each agent says a moment after its start which conversation it has.
    let places = || -> Vec<_> {
        let rows = terminals(page).into_iter();
        rows.map(|row| (row.slot, row.conversation)).collect()
    };
    poll(places).timeout(20_000).to_be(vec![
        (Some("slot-1".to_owned()), first.conversation.clone()),
        (Some("slot-2".to_owned()), second.conversation.clone()),
    ]);
    let restored = terminals(page);
    for (terminal, conversation) in restored.iter().zip([first, second]) {
        let conversation = conversation.conversation.as_deref();
        wait_until_it_goes_on(
            page,
            &terminal.id,
            conversation.expect("a conversation before the restart"),
        );
    }

    // The panel was open, so it is again, with these two and no third.
    expect(&windows(page)).timeout(15_000).to_have_count(2);
    expect(&page.locator("[data-testid=\"task-detail-dialog\"]"))
        .timeout(15_000)
        .to_be_visible();
    assert_eq!(terminals(page).len(), 2);
    // Only the one that was stopped waits under Earlier.
    assert_eq!(
        earlier(page, &board.project),
        std::slice::from_ref(&stopped.conversation)
    );

    // Closing the program ends nothing that a terminal has started. The terminal still knows it as its own, so stopping it does.
    assert!(is_running(left.survivor_pid));
    assert_eq!(Some(&restored[0].tag), left.tag.as_ref());
    stop(page, &restored[0].id);
    poll(|| is_running(left.survivor_pid))
        .timeout(30_000)
        .to_be(false);
}

/// The process that holds the terminals of 0.74.0. It is the parent of what runs in one of them. The port holds them in another way, and
/// this fails there before anything is ended.
#[track_caller]
fn holder_of(terminal: &Terminal) -> u32 {
    let shell = terminal.process.expect("the process of the terminal");
    let holder = parent_of(shell).expect("the parent of the terminal's process");
    let command = command_of(holder);
    assert!(
        command.iter().any(|word| word.contains("--type=utility")),
        "the terminal belongs to {command:?}"
    );
    holder
}

fn comes_back_after_a_crash() {
    set_timeout(180_000);
    let workspace = shared(Workspace::new);
    let board = workspace.board.borrow().clone();
    let board = board.expect("what the case before this one leaves");
    let app = workspace.start_again();
    let page = app.page();
    wait_for_task_session(&page, &board.task, 60_000);
    wait_for_terminals(&page, 1, 60_000);
    poll(|| terminals(&page).into_iter().next()?.conversation)
        .timeout(20_000)
        .until(Option::is_some);
    let before = terminals(&page).swap_remove(0);
    let conversation = before.conversation.clone().expect("its conversation");

    end(holder_of(&before));

    poll(|| {
        let terminal = terminals(&page).into_iter().next()?;
        (terminal.id != before.id).then_some((terminal.slot, terminal.tag))
    })
    .timeout(45_000)
    .to_be(Some((before.slot.clone(), before.tag.clone())));
    wait_for_terminals(&page, 1, 30_000);
    let after = terminals(&page).swap_remove(0);
    wait_until_it_goes_on(&page, &after.id, &conversation);

    // Its window went with the crash and the panel closed. It is there when the panel opens again.
    expect(&windows(&page)).timeout(15_000).to_have_count(0);
    press_panel_keys(&page);
    expect(&windows(&page)).timeout(15_000).to_have_count(1);
    assert_eq!(terminals(&page).len(), 1);
    assert!(!earlier(&page, &board.project).contains(&Some(conversation)));

    drop(page);
    app.close();
}
