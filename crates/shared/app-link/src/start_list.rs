//! What may run before the board can be used. Everything else waits for it.
//!
//! Both programs read this one file. The core answers every message in [`FIRST_BOARD`] in one piece of work, and the page's link (`first_link.rs`) lets nothing else through until the board is on the screen.
//! How to add to it: `.claude/rules/rust-start.md`.

use kangentic_core_link::Request;
use kangentic_window_api::messages::{
    app, automations, board_config, config, project_groups, projects, swimlanes, tasks,
};

/// The questions of the first board. The one message answers each of them once. Asked again, it goes to the core.
pub const FIRST_BOARD: [&str; 12] = [
    config::Get::NAME,
    config::GetGlobal::NAME,
    // The content area stays empty without it, because a start after an update opens the Updates page.
    app::GetVersion::NAME,
    projects::List::NAME,
    projects::GetCurrent::NAME,
    project_groups::List::NAME,
    tasks::List::NAME,
    tasks::ListArchivedPreview::NAME,
    swimlanes::List::NAME,
    automations::List::NAME,
    board_config::GetBoardProfiles::NAME,
    board_config::GetShortcuts::NAME,
];

/// Where the window's program and the core start another program, or work that goes on by itself, how often, and why.
/// Everything else of that kind belongs in `SERVICES` of `core/src/startup/services.rs`, and a test there compares this with the code.
pub const OWN_WORK: &[(&str, usize, &str)] = &[
    (
        "app/src/window/bridge.rs",
        6,
        "the way to the core: finding it, passing questions on, each answer, each state and terminal the page follows, and what the core asks of the window",
    ),
    (
        "app/src/tooling/compiler.rs",
        1,
        "the compiler, while live updates build the page",
    ),
    (
        "app/src/tooling/compiler/side_by_side.rs",
        3,
        "the compilers of a logic edit and what waits for each, under the same live updates",
    ),
    (
        "main/core/src/startup/app_program.rs",
        15,
        "what the program does after its start, which `SERVICES` starts: its own work, the memory it measures, how long it runs, the notice of a crash, a signal, what Windows or systemd tells every program, a wake, a shutdown, the languages of the system when a page asks, a restart, and the end for an installer that waits",
    ),
    (
        "main/core/src/artifacts.rs",
        2,
        "the wait for who asks for a held message, and the read of a pasted picture after a question",
    ),
    (
        "main/core/src/ipc/background_answers.rs",
        1,
        "what the search asks of the app's own runs, which waits for a question",
    ),
    (
        "main/core/src/browser/browsers.rs",
        2,
        "the look for cookies of tasks that are gone, which `SERVICES` starts, and a wait of a page that an agent asked for",
    ),
    (
        "main/core/src/pty/command_terminals.rs",
        1,
        "what comes back after the program with the terminals ended",
    ),
    (
        "main/core/src/db/database_dialog.rs",
        3,
        "the question when the list of projects cannot be read, the end that a person picks there, and the word that a \
         folder is gone for the page that loads again",
    ),
    (
        "main/core/src/artifacts/design_agents.rs",
        1,
        "what other threads ask of the Design agents, which waits for a question",
    ),
    (
        "main/core/src/artifacts/design_app.rs",
        5,
        "a start of a Design agent, the wait for each answer, and a look at its worktree, each after a question",
    ),
    (
        "main/core/src/artifacts/design_serves.rs",
        1,
        "a build that a design is looked at in, after a question",
    ),
    (
        "main/window/src/desktop.rs",
        1,
        "the wait for a click on a notice",
    ),
    (
        "main/core/src/developer/here.rs",
        3,
        "what other threads ask the desk, which waits for a question, and the starts that the tools for developers time. Only a build for developers has it",
    ),
    (
        "main/core/src/developer/inspected.rs",
        1,
        "the end of the app, once a tool asks for it. Only a build for developers has it",
    ),
    (
        "main/core/src/developer/page.rs",
        1,
        "the way to the page of a window that opened. Only a build for developers has it",
    ),
    (
        "main/core/src/developer/sessions.rs",
        1,
        "the wait for an answer of the sessions, after a question. Only a build for developers has it",
    ),
    (
        "main/core/src/dictation.rs",
        1,
        "whether the worker of the speech may start. Dictation asks it when a model is made ready or a key is pressed",
    ),
    (
        "main/core/src/git/folder_check.rs",
        1,
        "the look at the folder of a message, before the turn of that message",
    ),
    (
        "main/core/src/git.rs",
        1,
        "the sign-ins, which `SERVICES` starts",
    ),
    (
        "main/git/worktrees/src/git/only_git.rs",
        2,
        "git, which a question or a service asks for, and the wait for its end",
    ),
    (
        "main/git/worktrees/src/worktree_copy/worktree_copies_here.rs",
        1,
        "each copy into a new worktree",
    ),
    (
        "main/core/src/remote/hosts.rs",
        6,
        "the connections to the hosts, which `SERVICES` starts, and what a host or a page asks of the desk",
    ),
    (
        "main/remote/live/src/relay.rs",
        1,
        "what a host says of its sessions, which waits for a host",
    ),
    (
        "main/core/src/remote/hosts/takes_back.rs",
        2,
        "an agent that a host still runs, once the host is connected",
    ),
    (
        "main/remote/live/src/updates.rs",
        2,
        "what an update of a host's program asks of the sessions, once a host is connected",
    ),
    (
        "main/ipc/handlers/src/issue_links.rs",
        1,
        "a read for the titles of issues, after the project opened",
    ),
    (
        "main/core/src/pty/live.rs",
        1,
        "what other threads ask of the sessions, which waits for a question",
    ),
    (
        "main/pty/session-access/src/monitor.rs",
        2,
        "the end of a terminal's output for the Agent Monitor, and what the sessions print while a page shows it",
    ),
    (
        "main/pty/session-access/src/sessions.rs",
        7,
        "two starts of a session, two reads of one and the wait for the shell of an import, each after a question. The end of a program \
         that kept a worktree from being removed. And a start of a session that the open project had, after the board",
    ),
    (
        "main/pty/session-access/src/typing.rs",
        1,
        "what the engine does after a move or a turn",
    ),
    (
        "main/core/src/transition_engine/moves.rs",
        1,
        "the end of the own turn that a move waits for",
    ),
    (
        "main/core/src/agent/naming.rs",
        3,
        "the wait for what the namer asks, and the name of a terminal after its first prompt",
    ),
    (
        "main/browser/window-panes/src/popups.rs",
        4,
        "a window that a page opens, and what is left to do once it is there or gone",
    ),
    (
        "main/browser/window-panes/src/shown.rs",
        9,
        "a page held ready for the window in front, and its end, once the app's page asks for it after the board. And of a page \
         that a view opened: its keys and buttons, the frames of a live link, what is left to do when it \
         closed itself, with a view or without one, and the wait for the next window of a page that was let go",
    ),
    (
        "main/core/src/transition_engine/parts.rs",
        1,
        "the wait for what the windows say of themselves",
    ),
    (
        "main/core/src/agent/plan_approvals.rs",
        3,
        "what the approval of a plan is read from, for a session that runs, and each look at one",
    ),
    (
        "main/agent/preview-limits/src/programs.rs",
        2,
        "passes on the start of git or the agent that somebody else asked for",
    ),
    (
        "main/core/src/projects.rs",
        3,
        "what brings an open project in order, which `SERVICES` starts, and the word of another thread that a board's \
         file was applied, which reads nothing before a window asked for the boards",
    ),
    (
        "main/core/src/git/removed_worktrees.rs",
        1,
        "telling the agents' own settings of a worktree that was removed",
    ),
    (
        "main/core/src/reports.rs",
        2,
        "the error reports: the service of the program starts them, and the core does so at once only when an earlier run wrote a failure down",
    ),
    (
        "main/core/src/startup/services.rs",
        1,
        "the wait for the board itself",
    ),
    (
        "main/core/src/ipc/session_messages.rs",
        1,
        "what other threads ask of the app's sessions, which waits for a question",
    ),
    (
        "main/core/src/pty/session_side.rs",
        2,
        "the terminal host, ahead of the first terminal as in the original, and a look at the network after a start failed",
    ),
    (
        "main/core/src/shared.rs",
        2,
        "what a handler or a service leaves for later, of which a start has four that wait for other threads, and the wait for a change of a board",
    ),
    (
        "main/core/src/pty/shells.rs",
        3,
        "a start of a plain shell, and its two waits, each after a question",
    ),
    ("main/core/src/startup/start.rs", 1, "the core"),
    (
        "main/core/src/agent/steering.rs",
        1,
        "a read of a terminal that an agent's tool asks for",
    ),
    (
        "main/core/src/startup/system.rs",
        1,
        "the wait for a change of the list of agents",
    ),
    (
        "main/core/src/startup/system_events.rs",
        1,
        "the window that hears what Windows tells every program, which the service of the program starts",
    ),
    (
        "main/core/src/startup/update_proof.rs",
        1,
        "on Windows, once for each version and after the board: the copies of the programs that go on while an update replaces the app",
    ),
    (
        "main/core/src/thread.rs",
        2,
        "the thread of the databases, which the first board needs, and the rest of each answer",
    ),
    (
        "main/core/src/agent/tools.rs",
        3,
        "two waits for a question of an agent, and the server, which `SERVICES` starts",
    ),
    (
        "main/core/src/agent/tools_here.rs",
        2,
        "a project that an agent adds, and its ignore entries",
    ),
    (
        "main/window/src/waiting_window.rs",
        5,
        "the window for the next start and the wait for it, 3 s after the last window was closed, and a look at the settings when a start asks for it",
    ),
    (
        "main/program/src/failures.rs",
        1,
        "on Windows, in a build that reports: the wait for the end of the core, which has no other way to tell of some crashes",
    ),
    (
        "main/program/src/failures/on_purpose.rs",
        2,
        "in a build for developers that reports to a stand-in: the look for a file that says how to fail, and a thread that panics",
    ),
    (
        "main/program/src/relauncher.rs",
        2,
        "the app itself, once the Electron app that this one replaced on Linux has ended. Such a start opens no window of its own",
    ),
    (
        "app/src/window/last_word.rs",
        3,
        "the wait for the last messages of a window that closes, and for the browser pages in it",
    ),
    (
        "app/src/tooling/live.rs",
        3,
        "the programs of live updates and the lines of their log, which a release start never runs",
    ),
    (
        "app/src/window/mac_app.rs",
        2,
        "the window that comes back from the Dock of a Mac, after a click there",
    ),
    (
        "app/src/window/own_browser.rs",
        1,
        "a part cut out of the picture of a page, after a question",
    ),
    (
        "app/src/tooling/package/libraries.rs",
        1,
        "the search for Visual Studio, in the same command",
    ),
    (
        "app/src/tooling/page_linker.rs",
        1,
        "what writes a page down while it is linked, under the same live updates",
    ),
    (
        "app/src/page/log.rs",
        1,
        "a warning or an error of the page on its way to the log, whenever it comes",
    ),
    (
        "app/src/window/page_recovery.rs",
        1,
        "the end of a page that panicked, which waits for the core to read its last words",
    ),
    (
        "app/src/window/pages.rs",
        1,
        "what waits for the core's answer once the browser has lost a part of itself",
    ),
    (
        "app/src/tooling/preview/children.rs",
        1,
        "Git, Cargo, the server of the page and its styles, which only the preview command runs",
    ),
    (
        "port-tools/preview/src/follow.rs",
        1,
        "the wait for Ctrl+C, in the command that stays in the terminal beside the app",
    ),
    (
        "port-tools/preview/src/front.rs",
        4,
        "the server that a preview's window takes its page from, in the same command",
    ),
    (
        "app/src/tooling/preview/kept_page.rs",
        1,
        "the reading of all sources of a page that was kept, in the same command",
    ),
    (
        "app/src/tooling/preview/page_builder.rs",
        1,
        "the start of the server that builds the page, in the same command",
    ),
    (
        "app/src/tooling/preview/supervisor.rs",
        7,
        "the wait for a stop of the preview or for a signal, its window, the search for what an earlier one has built, the reading of all sources, the copy for the next, and the wait for a new core, in the same command",
    ),
    (
        "app/src/tooling/preview/window.rs",
        1,
        "the wait for the word that closes the window of a preview",
    ),
    (
        "app/src/window/unpacked.rs",
        1,
        "the screens, which the page loads first",
    ),
    (
        "app/src/window.rs",
        2,
        "the program of the core, which a preview copies when there is a newer one, and the restart that a preview is asked for",
    ),
    (
        "app/src/window/waiting.rs",
        1,
        "a window that waits for the next start: hearing the core",
    ),
    (
        "app/src/window/calls.rs",
        6,
        "what the core asks of the window that takes a while, once the page has loaded, and the app itself for a restart",
    ),
    (
        "app/src/window/calls/system.rs",
        3,
        "a notice on macOS and Linux, and its click. Two are in the test of it, which only Linux has",
    ),
    (
        "main/agent/common/src/elsewhere.rs",
        3,
        "a start of git away from the thread of the core, when a question or a service asks for it",
    ),
    (
        "main/agent/core/src/agent_ahead.rs",
        1,
        "the version of the project's agent, which `SERVICES` starts",
    ),
    (
        "main/pty/lifecycle/src/wsl.rs",
        1,
        "in the test container alone, a wait for the first run in a WSL distro",
    ),
];

/// How many finished tasks a board asks for: `ARCHIVED_PREVIEW_LIMIT` of `ui-stores-board`, which the core does not
/// have in it. `first_link.rs` checks that they are equal.
pub const FINISHED_ON_FIRST_BOARD: u32 = 15;

/// Whether a page may ask this before its board can be used.
pub fn may_ask_early(name: &str) -> bool {
    FIRST_BOARD.contains(&name)
}
