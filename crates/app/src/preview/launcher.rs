//! Starts a preview and returns: `scripts/worktree-preview.js` without a flag. With `--live` it starts the app that somebody works in,
//! and stays with it as `npm start` does.

use std::fs::File;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

use kangentic_core_link::start_detached;
use kangentic_run_guard::RunGuard;

use super::agents::{PreviewAgents, without_the_session};
use super::data::TASK_TAG;
use super::files::{Files, Running, is_alive, running_previews, turn_to_start};
use super::follow::follow;
use super::kept_page::Found;
use super::kept_program;
use super::options::{Kind, NO_ACTIVITY_HOLD, Open};
use crate::core::{build_of, copy_of, plain_path};
use crate::dev::IS_DEV;
use crate::error::AppError;
use crate::live::{Tools, beside_build, finish, missing_beside, plain};
use crate::only_window::{self, Start};
use crate::place::{
    COPIED_FROM, DATA_DIR, Place, comparable, folder_in, named_data_dir, original_program,
    runs_from_copies,
};

/// How the commands of a preview are typed. The script starts a program that was kept, or builds one with the tools for
/// developers.
pub const COMMAND: &str = "node scripts/port-preview.mjs";
/// The word that starts the supervisor.
pub const SUPERVISOR: &str = "preview-server";

/// Where the worktrees of a project are.
const WORKTREES: [&str; 2] = [".kangentic", "worktrees"];

const PORTS: std::ops::RangeInclusive<u16> = 5174..=5273;
/// A preview on its way out takes no longer.
const SHUTDOWN: Duration = Duration::from_secs(45);
/// The supervisor says its number before it does anything else.
const START: Duration = Duration::from_secs(30);
const LOOK_AGAIN: Duration = Duration::from_millis(250);

/// What the script gets when the app that somebody works in does not start. It takes a 1 for the word of a program that was kept
/// before there was `--live`, and builds one that knows it.
const LIVE_DID_NOT_START: u8 = 2;

pub fn open(place: &Place, open: &Open) -> Result<ExitCode, AppError> {
    let opened = open_from_here(place, open);
    match opened {
        Err(error) if open.kind.is_live() => {
            eprintln!("kangentic-app: {error}");
            Ok(ExitCode::from(LIVE_DID_NOT_START))
        }
        opened => opened,
    }
}

fn open_from_here(place: &Place, open: &Open) -> Result<ExitCode, AppError> {
    let is_live = open.kind.is_live();
    let in_background = open.kind.opens_in_background();
    let (what, command) = if is_live {
        ("The app with live updates", format!("{COMMAND} --live"))
    } else {
        ("A preview", COMMAND.to_owned())
    };
    if !IS_DEV {
        // Its core would take itself for the app of a user.
        return Err(AppError::Preview(format!(
            "{what} needs the tools for developers, and this program was built without them. Run: {command}"
        )));
    }
    if !runs_from_copies() {
        return Err(AppError::Preview(format!(
            "{what} runs from copies of a debug build, and this program is a release. Run: {command}"
        )));
    }
    let worktree = place.checkout()?;
    if is_live {
        println!("[preview] Checkout:     {}", worktree.display());
        if is_open_already(place, in_background)? {
            println!(
                "[preview] The app of this checkout is open already, and its window came to the front."
            );
            return Ok(ExitCode::SUCCESS);
        }
    } else {
        let project = project_of(worktree).ok_or_else(|| {
            AppError::Preview(format!(
                "A preview belongs to a worktree in .kangentic/worktrees/, and this checkout is {}",
                worktree.display()
            ))
        })?;
        println!("[preview] Root project: {}", project.display());
        println!("[preview] Worktree:     {}", worktree.display());
    }
    // Before anything is built: one that runs can hold Cargo for minutes, and this would only refuse after that.
    wait_for_the_last_one(worktree)?;
    // Said here and not only in the log.
    Tools::find(place)?;
    let app = original_program().map_err(AppError::io("cannot tell where this program is"))?;
    let this =
        std::env::current_exe().map_err(AppError::io("cannot tell where this program is"))?;
    let is_kept = comparable(&this) != comparable(&app);
    let kept = if is_kept {
        kept_one(place, &app, is_live)?
    } else {
        None
    };
    let from = kept.unwrap_or_else(|| {
        // Cargo has built the app alone. An older one of these is better than none, so a failure does not end it.
        if let Err(error) = finish(beside_build(worktree), "cargo") {
            println!("[preview] What the app starts from beside itself did not build: {error}");
        }
        this
    });
    wait_for_the_last_one(worktree)?;
    // Until this function ends, and with it the wait for the supervisor.
    let _turn = turn_to_start().map_err(AppError::io("cannot take a turn to start the preview"))?;
    // Whoever had the turn before may have started one of this worktree.
    wait_for_the_last_one(worktree)?;
    if open.kind.is_fresh() {
        println!("[preview] Fresh mode: launching without a project (Welcome Screen)");
    }

    let port = free_port(worktree)?;
    let files = Files::new(worktree, port);
    files
        .make_folders()
        .map_err(AppError::io("cannot make the folders of the preview"))?;
    files.clear_stale();
    files.clear_record();
    File::create(files.log()).map_err(AppError::io("cannot write the log of the preview"))?;

    let program = program_of_supervisor(place, &from)?;
    println!(
        "{}",
        if is_live {
            "[preview] Starting the app. It goes on with this checkout: see docs/contributing/rust-app.md."
        } else {
            "[preview] Starting the preview in the background (no terminal; the window opens minimized)..."
        }
    );
    let mut supervisor = plain(&program, &std::env::temp_dir());
    // The app whose terminal this is has set some for its own agent.
    without_the_session(&mut supervisor);
    for (name, _) in std::env::vars_os() {
        // Windows does not tell capital letters apart.
        let is_of_the_app = name
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("KANGENTIC_");
        if name != TASK_TAG && is_of_the_app {
            supervisor.env_remove(name);
        }
    }
    supervisor
        .arg(SUPERVISOR)
        .arg(format!("--port={port}"))
        .args(open.kind.arguments())
        .arg(NO_ACTIVITY_HOLD)
        .envs(open.env.iter().map(|(name, value)| (name, value)))
        .env(COPIED_FROM, &app);
    if let Some(named) = named_data_dir().filter(|_| is_live) {
        supervisor.env(DATA_DIR, named);
    }
    let started = start_detached(&mut supervisor)
        .map_err(AppError::io("cannot start the preview's supervisor"))?;

    println!("[preview]   Port:    {port}");
    if !open.env.is_empty() {
        let named: Vec<String> = open
            .env
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        println!("[preview]   Env:     {}", named.join(" "));
    }
    if matches!(
        open.kind,
        Kind::Preview {
            agents: PreviewAgents::Real,
            ..
        }
    ) {
        println!("[preview]   Agents:  real ones, on the cheapest model at the lowest effort");
    }
    if let Some(missing) = missing_beside(&app) {
        println!("[preview]   {missing}");
    }
    let log = files.log();
    println!("[preview]   Log:     {}", log.display());
    let pid = wait_for_pid(&files, started.pid);
    match pid {
        Some(pid) => println!("[preview]   PID:     {pid}"),
        None => println!(
            "[preview]   PID:     unknown (the supervisor did not report one within {}s - check {})",
            START.as_secs(),
            log.display()
        ),
    }
    if !started.free_of_job {
        println!(
            "[preview]   It ends together with the program that started it, which lets nothing out."
        );
    }
    if let Some(pid) = pid.filter(|_| is_live && is_kept) {
        println!("[preview]   Stop:    Ctrl+C, or close the window");
        return Ok(follow(&files, pid));
    }
    if !open.without_watcher && !is_live {
        // From the copy, so cargo can build this program while somebody watches.
        println!("[preview]   Watch:   {}", watch_with(&program, port));
    }
    println!("[preview]   Stop:    {COMMAND} --stop");
    // Without a number too, as in the original: the preview can still come.
    Ok(ExitCode::SUCCESS)
}

/// Whether the window of this checkout's app is open. It comes to the front then, unless nobody wants to look.
fn is_open_already(place: &Place, in_background: bool) -> Result<bool, AppError> {
    let failed = AppError::io("cannot tell whether a window is open");
    let guard = RunGuard::new(&place.data_dir)?;
    if in_background {
        let free = only_window::claim(guard.data_dir()).map_err(failed)?;
        return Ok(free.is_none());
    }
    let started =
        tauri::async_runtime::block_on(only_window::start(&guard, None)).map_err(failed)?;
    // The window that is started next takes the place that this one gives back.
    Ok(matches!(started, Start::IsOpen))
}

/// The command that waits for the end of a preview.
pub fn watch_with(program: &Path, port: u16) -> String {
    format!(
        "{} preview --wait --port={port} {NO_ACTIVITY_HOLD}",
        as_typed(program)
    )
}

/// As every shell takes it. PowerShell starts nothing that begins with a quote, and a POSIX shell eats a `\` without one.
fn as_typed(program: &Path) -> String {
    let path = plain_path(program).display().to_string();
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path
    };
    let is_plain = |letter: char| letter.is_alphanumeric() || "/:._-".contains(letter);
    if path.chars().all(is_plain) {
        path
    } else {
        format!("\"{path}\"")
    }
}

/// The project a worktree belongs to.
fn project_of(worktree: &Path) -> Option<PathBuf> {
    let worktrees = worktree.parent()?;
    let kangentic = worktrees.parent()?;
    let is = |folder: &Path, name: &str| folder.file_name().is_some_and(|found| found == name);
    let [outer, inner] = WORKTREES;
    (is(worktrees, inner) && is(kangentic, outer))
        .then(|| kangentic.parent().map(Path::to_owned))?
}

/// The best of the programs that were kept, with what the app needs beside itself.
fn kept_one(place: &Place, app: &Path, is_live: bool) -> Result<Option<PathBuf>, AppError> {
    // One from before there was `--live` knows no code either, and ends without a word when it is started with that.
    let knows_its_kind = |found: &Found| !is_live || found.made_from.knows_code();
    let Some(found) = kept_program::best(place)?.filter(knows_its_kind) else {
        return Ok(None);
    };
    match found.differs.first() {
        None => println!("[preview] Program:      the newest one, from an earlier preview"),
        Some(name) => println!(
            "[preview] Program:      an EARLIER one, because {name} differs in it. The new one is built behind the window."
        ),
    }
    if let Err(error) = kept_program::put_beside(&found, app) {
        println!("[preview] What the app starts from beside itself is not all there: {error}");
    }
    Ok(Some(found.folder.join(kept_program::PROGRAM)))
}

/// The checkout's own data folder keeps the copy, because the preview's goes with it.
fn program_of_supervisor(place: &Place, from: &Path) -> Result<PathBuf, AppError> {
    let guard = RunGuard::new(&place.data_dir)?;
    let copy = || {
        let part = format!("part-{}", std::process::id());
        copy_of(
            from,
            &build_of(from)?,
            &folder_in(&guard, "preview")?,
            &part,
        )
    };
    copy().map_err(AppError::io("cannot copy this program for the preview"))
}

/// A worktree has one preview. One on its way out is waited for.
fn wait_for_the_last_one(worktree: &Path) -> Result<(), AppError> {
    wait_for(running_previews(worktree), worktree, is_alive, SHUTDOWN)
}

fn wait_for(
    others: Vec<Running>,
    worktree: &Path,
    is_alive: impl Fn(u32) -> bool,
    patience: Duration,
) -> Result<(), AppError> {
    for Running {
        port,
        pid,
        is_ending,
    } in others
    {
        let files = Files::new(worktree, port);
        if !is_ending {
            return Err(AppError::Preview(format!(
                "A preview of this worktree is already running on port {port}, and two would share one data folder or one build. Stop it first: {COMMAND} --stop. If process {pid} is no preview, delete {}",
                files.pid().display()
            )));
        }
        println!(
            "[preview] Waiting for the preview on port {port} (PID {pid}) to finish shutting down..."
        );
        let end = Instant::now() + patience;
        while files.runs(pid, &is_alive) {
            if Instant::now() > end {
                return Err(AppError::Preview(format!(
                    "The preview on port {port} (PID {pid}) is still shutting down after {}s. Look in {}. If that process is no preview, delete {}",
                    patience.as_secs(),
                    files.log().display(),
                    files.pid().display()
                )));
            }
            thread::sleep(LOOK_AGAIN);
        }
    }
    Ok(())
}

/// `None` when the supervisor ended before it said its number, or never said one.
fn wait_for_pid(files: &Files, started: u32) -> Option<u32> {
    let end = Instant::now() + START;
    while Instant::now() < end {
        if let Some(pid) = files.read_pid() {
            return Some(pid);
        }
        if !is_alive(started) {
            // It can have written the number just before.
            return files.read_pid();
        }
        thread::sleep(LOOK_AGAIN);
    }
    None
}

fn free_port(worktree: &Path) -> Result<u16, AppError> {
    for port in PORTS {
        // A preview that has only just started does not listen yet.
        let held = Files::new(worktree, port).hold_port();
        if held
            .map_err(AppError::io("cannot look for a free port"))?
            .is_some()
            && !answers(port)
        {
            return Ok(port);
        }
    }
    Err(AppError::Preview(format!(
        "No available port found in range {}-{}",
        PORTS.start(),
        PORTS.end()
    )))
}

/// Whether some program listens there. A server can have taken only one of the two addresses.
fn answers(port: u16) -> bool {
    [
        SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        SocketAddr::from((Ipv6Addr::LOCALHOST, port)),
    ]
    .iter()
    .any(|address| TcpStream::connect_timeout(address, Duration::from_millis(200)).is_ok())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use std::net::TcpListener;

    use super::*;

    #[test]
    fn a_preview_belongs_to_a_worktree() {
        let project = Path::new("repo");
        let worktree = project.join(".kangentic").join("worktrees").join("7");
        assert_eq!(project_of(&worktree).as_deref(), Some(project));
        assert_eq!(project_of(project), None);
        assert_eq!(project_of(&project.join("worktrees").join("7")), None);
    }

    #[test]
    fn the_command_to_watch_with_can_be_typed_anywhere() {
        let path = Path::new("data").join("7-ab12").join("app-1-2.exe");
        assert_eq!(as_typed(&path), "data/7-ab12/app-1-2.exe");
        assert_eq!(as_typed(Path::new("my data")), "\"my data\"");
    }

    #[test]
    fn a_port_with_a_listener_is_taken() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(answers(port));
        drop(listener);
        assert!(!answers(port));
    }

    // runs-here: it asks whether a process is there, and starts and ends none.
    #[test]
    fn a_running_preview_refuses_the_next_one() {
        let worktree = tempfile::tempdir().unwrap();
        wait_for_the_last_one(worktree.path()).unwrap();
        let other = |is_ending| {
            vec![Running {
                port: 5174,
                pid: 77,
                is_ending,
            }]
        };
        let refused = wait_for(other(false), worktree.path(), |_| true, SHUTDOWN);
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("already running on port 5174")
        );
        let refused = wait_for(other(true), worktree.path(), |_| true, Duration::ZERO);
        assert!(
            refused
                .unwrap_err()
                .to_string()
                .contains("still shutting down")
        );
        wait_for(other(true), worktree.path(), |_| false, SHUTDOWN).unwrap();
        let files = Files::new(worktree.path(), 5174);
        fs::create_dir_all(files.pid().parent().unwrap()).unwrap();
        // Of its own process, so it counts as no other one.
        files.write_pid().unwrap();
        wait_for_the_last_one(worktree.path()).unwrap();
        assert_eq!(
            wait_for_pid(&files, std::process::id()),
            Some(std::process::id())
        );
    }
}
