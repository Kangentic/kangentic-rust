//! The app's window, and the root of the screens in it.
//!
//! - `cargo run -p kangentic-app` opens the window with the screens that are inside the program.
//! - `node scripts/port-preview.mjs --live` opens it with live updates, for somebody who works in it: save a screen and it
//!   changes, and a restart is offered for the rest.
//! - `cargo run -p kangentic-app -- live --pages <crate>` shows the example pages of one screen crate.
//! - `node scripts/port-preview.mjs` opens it in the background with live updates, on data that goes when it
//!   ends. `preview --stop` ends it. See `preview.rs`.
//! - `cargo run -p kangentic-app -- screens` builds the screens a program holds, to look at and to check.
//! - `cargo run -p kangentic-app -- screens --small` builds them as a package has them. It takes minutes longer.
//! - `cargo run -p kangentic-app -- screens --names` keeps the names of their functions, for a profile.
//! - `cargo run -p kangentic-app -- package` builds the installer of this system, with those screens. See `package.rs`.
//! - `cargo run -p kangentic-app -- clean` gives back the disk that builds take, in all worktrees. `--dry-run` only says
//!   how much, and `--here` takes only this worktree. See `clean.rs`.
//! - `cargo run -p kangentic-app -- stop` asks the core to end. It goes on when the window closes.
//!
//! With `--features devtools` each of them has the tools for developers, `package` left out.
//!
//! `--unfocused` opens the window without taking the keyboard from the program in front.
//! `--like-a-person` is for a script that names a data folder and still wants one window at a time, and one that waits
//! for the next start.
//! `--minimized` opens it minimized. Only a build with the tools for developers knows that one.

// A release window opens no terminal beside it.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod menu_click;
mod opened_later;

#[cfg(target_family = "wasm")]
use kangentic_app_link::page_logged;
#[cfg(any(target_family = "wasm", test))]
use kangentic_app_link::start_list;
#[cfg(not(target_family = "wasm"))]
use kangentic_app_link::window_messages;
use kangentic_app_link::{dev, messages, pane_messages, window_arguments};
#[cfg(not(target_family = "wasm"))]
use kangentic_program::{failures, marks, place, shipped};

#[cfg(any(target_family = "wasm", test))]
mod first_link;
#[cfg(any(target_family = "wasm", test))]
mod nothing_to_see;

#[cfg(target_family = "wasm")]
mod first_board;
#[cfg(target_family = "wasm")]
mod page_log;
#[cfg(target_family = "wasm")]
mod root;
#[cfg(target_family = "wasm")]
mod screen;

#[cfg(target_family = "wasm")]
fn main() {
    page_log::install();
    first_board::mark("program");
    kangentic_ui_kit::make_room_for_patches();
    opened_later::when_open(&window_arguments::window_arguments(), || {
        first_board::mark("opens");
        root::launch(root::Root);
    });
}

#[cfg(not(target_family = "wasm"))]
mod bridge;
#[cfg(not(target_family = "wasm"))]
mod clean;
#[cfg(not(target_family = "wasm"))]
mod command;
#[cfg(not(target_family = "wasm"))]
mod compiler;
#[cfg(not(target_family = "wasm"))]
mod displays;
#[cfg(not(target_family = "wasm"))]
mod error;
#[cfg(windows)]
mod first_look;
#[cfg(not(target_family = "wasm"))]
mod held_file;
#[cfg(not(target_family = "wasm"))]
mod last_word;
#[cfg(not(target_family = "wasm"))]
mod left_out;
#[cfg(not(target_family = "wasm"))]
mod live;
#[cfg(target_os = "macos")]
mod mac_app;
#[cfg(not(target_family = "wasm"))]
mod only_window;
#[cfg(own_browser)]
mod own_browser;
#[cfg(not(target_family = "wasm"))]
mod package;
#[cfg(not(target_family = "wasm"))]
mod page_linker;
#[cfg(not(target_family = "wasm"))]
mod page_recovery;
#[cfg(not(target_family = "wasm"))]
mod page_step;
#[cfg(not(target_family = "wasm"))]
mod pages;
#[cfg(not(target_family = "wasm"))]
mod preview;
#[cfg(target_os = "linux")]
mod relauncher;
#[cfg(test)]
#[path = "../tests/rules.rs"]
mod rules;
#[cfg(not(target_family = "wasm"))]
mod shell;
#[cfg(windows)]
mod taskbar;
#[cfg(not(target_family = "wasm"))]
mod terminal_host;
#[cfg(not(target_family = "wasm"))]
mod unpacked;
#[cfg(webkit)]
mod webkit;
#[cfg(not(target_family = "wasm"))]
mod window;
#[cfg(not(target_family = "wasm"))]
mod window_calls;
#[cfg(windows)]
mod window_closes;
#[cfg(not(target_family = "wasm"))]
mod window_crashes;
#[cfg(not(target_family = "wasm"))]
mod window_files;
#[cfg(not(target_family = "wasm"))]
mod window_menu;
#[cfg(not(target_family = "wasm"))]
mod window_panes;

#[cfg(not(target_family = "wasm"))]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    // Under the name of a tool it opens nothing of the app, so there is nothing to guard.
    if compiler::is_called_as_compiler() {
        return compiler::run();
    }
    if page_linker::is_called_as_linker() {
        return page_linker::link_page();
    }
    if page_step::is_called() {
        return page_step::run();
    }
    if let Some(code) = failures::helped() {
        return code;
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = relauncher::helped() {
        return code;
    }
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("kangentic-app: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn run() -> Result<std::process::ExitCode, error::AppError> {
    use command::Command;

    // `args` would panic on a text that is not Unicode.
    let arguments = std::env::args_os().skip(1);
    let command =
        Command::parse(arguments.map(|argument| argument.to_string_lossy().into_owned()))?;
    let flag = match &command {
        Command::Open { named, .. } => named.data_dir.as_deref(),
        _ => None,
    };
    let place = place::Place::find(flag)?;
    let guard = kangentic_run_guard::RunGuard::new(&place.data_dir)?;
    // The window of a preview does it once it is let in.
    if !matches!(&command, Command::PreviewWindow(preview) if !preview.is_live()) {
        kangentic_run_guard::Fence::enter(&guard);
    }
    if let Some(program) = command.program() {
        failures::hear(program, &guard);
    }
    let ended = carry_out(command, &place, &guard);
    failures::end();
    ended
}

/// What the core cannot know by itself, because it lies in this program.
#[cfg(not(target_family = "wasm"))]
fn for_the_core() -> kangentic_core::FromApp {
    #[cfg(feature = "devtools")]
    let page_behind: Option<kangentic_core::AsksThePreview> =
        Some(|restart_file| Box::new(preview::page_behind(restart_file)));
    #[cfg(not(feature = "devtools"))]
    let page_behind = None;
    #[cfg(windows)]
    let browser_arguments: Option<kangentic_core::BrowserArguments> =
        Some(window::browser_arguments_now);
    #[cfg(not(windows))]
    let browser_arguments = None;
    kangentic_core::FromApp {
        page_number: option_env!("KANGENTIC_PAGE_NUMBER"),
        page_behind,
        browser_arguments,
    }
}

#[cfg(not(target_family = "wasm"))]
fn carry_out(
    command: command::Command,
    place: &place::Place,
    guard: &kangentic_run_guard::RunGuard,
) -> Result<std::process::ExitCode, error::AppError> {
    use command::Command;

    match command {
        Command::Open {
            unfocused,
            minimized,
            like_a_person,
            named,
        } => {
            marks::mark("window-runs");
            window::open(
                guard,
                &window::Shows::Inside,
                (unfocused, minimized),
                like_a_person,
                named,
            )
        }
        Command::WaitingWindow { unfocused } => window::wait_to_open(guard, unfocused),
        Command::Empty => {
            marks::mark("window-runs");
            let named = command::Named::default();
            window::open(guard, &window::Shows::Nothing, (true, false), false, named)
        }
        Command::Preview(asked) => preview::run(asked),
        Command::PreviewServer { port, kind } => preview::supervise(port, kind),
        Command::PreviewSweep => preview::sweep(),
        Command::PreviewWindow(preview) => window::open_preview(guard, &preview),
        Command::Core { build } => {
            marks::mark("core-runs");
            let ended = kangentic_core::run(guard, build, for_the_core());
            if let Err(error) = &ended {
                kangentic_core::write_failure(guard, error);
            }
            Ok(ended?)
        }
        Command::Terminals => {
            terminal_host::run(kangentic_core::MayStart::here(guard)?, guard, place)
        }
        Command::SearchWorker => Ok(kangentic_core::become_search_worker(guard)?),
        Command::EmbedWorker => kangentic_core::become_embed_worker(),
        Command::DictationWorker => Ok(kangentic_core::become_dictation_worker()?),
        Command::Stop => {
            let was_there = tauri::async_runtime::block_on(kangentic_core::stop_core(guard))?;
            println!(
                "{}",
                if was_there {
                    "The core has stopped."
                } else {
                    "No core is running."
                }
            );
            Ok(std::process::ExitCode::SUCCESS)
        }
        Command::Live {
            pages: Some(pages),
            unfocused,
        } => live::run(place, guard, &pages, unfocused),
        // The app itself, which the preview's parts hold together.
        Command::Live {
            pages: None,
            unfocused,
        } => preview::run(preview::Asked::Open(preview::Open {
            kind: preview::Kind::Live {
                in_background: unfocused,
            },
            ..preview::Open::default()
        })),
        Command::Screens(how) => live::build_pages(place, how),
        Command::Package {
            without_runtime,
            built_screens,
            signed,
        } => package::run(place, without_runtime, built_screens, signed),
        Command::Clean { dry_run, only_here } => clean::run(dry_run, only_here),
    }
}
