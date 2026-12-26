//! Runs for as long as a preview does: the part of `scripts/dev.js`.
//!
//! It has no terminal, so all that it and its programs say goes to the log. The window and its core are asked to end, and
//! only the builders are ended (`children.rs`).

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use kangentic_app_core::start::DEV_RESTART_BACKGROUND_LINE;
use kangentic_run_guard::RunGuard;

use super::children::Builder;
use super::core_updates::{CoreUpdates, Found};
use super::data;
use super::files::{Files, forget, now_iso};
use super::options::PreviewWindow;
use super::window::{NEW_CORE, QUIT, WINDOW};
use crate::core::{build_of, copy_of, stop_core};
use crate::error::AppError;
use crate::live::{self, FOLDER, Styles, Tools, cargo, page_server, plain, say_to, viewer_build};
use crate::page_step;
use crate::place::{COPIED_FROM, DATA_DIR, Place, folder_in, original_program};
use crate::shipped::{VIEWER_FOLDER, beside_this_program};

/// The app of the task gives a preview 1500 ms to say that it heard the stop.
const LOOK_FOR_STOP: Duration = Duration::from_millis(250);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// As long as the original gives its app to quit.
const WINDOW_ENDS: Duration = Duration::from_secs(8);

const CEILING: &str = "GIT_CEILING_DIRECTORIES";

pub fn run(place: &Place, port: u16, fresh: bool) -> Result<ExitCode, AppError> {
    let checkout = place.checkout()?;
    let files = Files::new(checkout, port);
    files
        .make_folders()
        .map_err(AppError::io("cannot make the folders of the preview"))?;
    let log = OpenOptions::new().create(true).append(true).open(files.log());
    let log = Log(log.map_err(AppError::io("cannot write the log of the preview"))?);
    let held = files
        .hold_port()
        .map_err(AppError::io("cannot take the port of the preview"))?;
    let Some(_port) = held else {
        log.say(&format!("Port {port} belongs to another preview."));
        return Ok(ExitCode::FAILURE);
    };
    // Early, because the launcher waits for it.
    files
        .write_pid()
        .map_err(AppError::io("cannot say which process this is"))?;
    let stop = Stop::watch(files.clone());
    let data = place.preview_data_dir();
    log.say(&format!("Data: {}", data.display()));

    let ended = Preview::prepare(place, port, fresh, &files, &log, &stop).and_then(|mut preview| {
        let ended = preview.run();
        preview.end();
        ended
    });
    let exit_code = match ended {
        Ok(exit_code) => exit_code,
        Err(error) => {
            log.say(&error.to_string());
            1
        }
    };
    // A preview that ends by itself says so too, so a new one waits for it.
    say_stopping(&files);
    if let Err(error) = files.write_record(exit_code) {
        log.say(&format!("cannot write how it ended: {error}"));
    }
    let started = Instant::now();
    match data::take_away(&data) {
        Ok(()) => log.say(&format!(
            "The data is out of the way, after {} ms.",
            started.elapsed().as_millis()
        )),
        Err(error) => log.say(&format!(
            "a part of the data stays until the next preview: {error}"
        )),
    }
    if let Err(error) = data::start_sweeper() {
        log.say(&format!("the data stays until the next preview: {error}"));
    }
    log.say(&format!("Ended with {exit_code}."));
    files.clear_stale();
    Ok(if exit_code == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

struct Log(File);

impl Log {
    /// A full disk is no reason to end a preview.
    fn say(&self, line: &str) {
        let _ = writeln!(&self.0, "[preview] {line}");
    }

    fn start(&self, command: Command, program: &'static str) -> Result<Builder, AppError> {
        Builder::start(command, &self.0).map_err(AppError::io(format!("{program} did not start")))
    }
}

/// Hears the stop on a thread of its own, because the app of the task does not wait for a build.
struct Stop(Arc<AtomicBool>);

impl Stop {
    fn watch(files: Files) -> Self {
        let asked = Arc::new(AtomicBool::new(false));
        let heard = Arc::clone(&asked);
        thread::spawn(move || {
            while !files.stop().exists() {
                thread::sleep(LOOK_FOR_STOP);
            }
            say_stopping(&files);
            heard.store(true, Ordering::Relaxed);
        });
        Self(asked)
    }

    fn is_asked(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Without it, whoever asked for the stop takes the preview for one that does not hear.
fn say_stopping(files: &Files) {
    let _ = fs::write(files.stopping(), std::process::id().to_string());
}

struct Preview<'a> {
    checkout: &'a Path,
    files: &'a Files,
    log: &'a Log,
    stop: &'a Stop,
    tools: Tools,
    guard: RunGuard,
    /// What the builds of the page keep from one preview to the next.
    build_folder: PathBuf,
    port: u16,
    fresh: bool,
    builders: Option<Running>,
}

/// The programs that build the page while somebody edits it.
struct Running {
    server: Builder,
    _styles: Builder,
    since: SystemTime,
}

impl<'a> Preview<'a> {
    fn prepare(
        place: &'a Place,
        port: u16,
        fresh: bool,
        files: &'a Files,
        log: &'a Log,
        stop: &'a Stop,
    ) -> Result<Self, AppError> {
        let checkout = place.checkout()?;
        let own = RunGuard::new(&place.data_dir)?;
        let build_folder = folder_in(&own, FOLDER).map_err(AppError::io("cannot use the live folder"))?;
        let data = place.preview_data_dir();
        let guard = RunGuard::new(&data)?;
        data::make_empty(&data).map_err(AppError::io("cannot empty the data folder of the preview"))?;
        Ok(Self {
            checkout,
            files,
            log,
            stop,
            tools: Tools::find(place)?,
            guard,
            build_folder,
            port,
            fresh,
            builders: None,
        })
    }

    /// The exit code, once the window is closed or somebody asked for the end.
    fn run(&mut self) -> Result<i32, AppError> {
        // Another preview that starts now looks for a free port, and the server takes this one only later.
        let reserved = TcpListener::bind((Ipv4Addr::LOCALHOST, self.port))
            .map_err(AppError::io(format!("port {} is not free", self.port)))?;
        let mut clones = if self.fresh { Vec::new() } else { self.fill()? };
        if self.start_builders(Some(reserved))?.is_none() {
            return Ok(0);
        }
        // The core takes a clone as it is, so a half one would stay half.
        for clone in &mut clones {
            match self.until_ended(clone)? {
                None => return Ok(0),
                // The core tries it once more, and shows the Welcome screen when that fails too.
                Some(ended) if !ended.success() => self.log.say("A copy of the worktree was not made."),
                Some(_) => {}
            }
        }
        // It ends with this, whichever way.
        let _viewer = self.build_viewer();

        let mut in_background = true;
        loop {
            let mut window = self.open_window(in_background)?;
            let Some(ended) = self.keep_open(&mut window)? else {
                self.close(window);
                return Ok(0);
            };
            self.stop_core();
            let Some(asked) = self.take_restart() else {
                self.log.say(&format!("The window is closed ({ended})."));
                return Ok(i32::from(!ended.success()));
            };
            in_background = asked.lines().any(|line| line == DEV_RESTART_BACKGROUND_LINE);
            self.log.say("The app asked for a restart.");
            if self.build_again()?.is_none() {
                return Ok(0);
            }
        }
    }

    /// Until the window is closed, a change behind the page reaches it.
    fn keep_open(&self, window: &mut Child) -> Result<Option<ExitStatus>, AppError> {
        let program = original_program().map_err(AppError::io("cannot tell where this program is"))?;
        // A build that still runs ends with this.
        let mut updates = CoreUpdates::watch(self.checkout, program)
            .inspect_err(|error| {
                self.log
                    .say(&format!("a change of the core needs a restart: {error}"))
            })
            .ok();
        self.until(|_| {
            if let Some(updates) = &mut updates {
                self.update_core(updates, window)?;
            }
            window
                .try_wait()
                .map_err(AppError::io("cannot wait for the window"))
        })
    }

    fn update_core(&self, updates: &mut CoreUpdates, window: &mut Child) -> Result<(), AppError> {
        match updates.look(|| self.build_program())? {
            Found::Nothing => {}
            Found::Building(changed) => {
                let changed = changed.file_name().unwrap_or_default().to_string_lossy();
                self.log
                    .say(&format!("Building the program, because {changed} was saved."));
            }
            Found::Failed => self
                .log
                .say("The program did not build, so the core stays as it is."),
            Found::NewProgram => {
                self.log.say("A core of the new program takes over.");
                let told = window.stdin.as_mut().map(|input| writeln!(input, "{NEW_CORE}"));
                if let Some(Err(error)) = told {
                    self.log.say(&format!("the window does not listen: {error}"));
                }
            }
        }
        Ok(())
    }

    fn build_program(&self) -> Result<Builder, AppError> {
        let mut build = cargo(self.checkout);
        build.args(["build", "-p", live::APP]).stdin(Stdio::null());
        self.log.start(build, "cargo")
    }

    /// Asks until there is an answer. `None` when somebody asked for the end first.
    fn until<T>(
        &self,
        mut ask: impl FnMut(&Self) -> Result<Option<T>, AppError>,
    ) -> Result<Option<T>, AppError> {
        loop {
            if self.stop.is_asked() {
                return Ok(None);
            }
            if let Some(answer) = ask(self)? {
                return Ok(Some(answer));
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    fn until_ended(&self, builder: &mut Builder) -> Result<Option<ExitStatus>, AppError> {
        self.until(|_| builder.ended().map_err(AppError::io("cannot wait for a builder")))
    }

    /// The seeds of the original, and the copies of the worktree that are its two projects.
    fn fill(&self) -> Result<Vec<Builder>, AppError> {
        let seeded = data::seed(
            self.guard.data_dir(),
            self.checkout,
            env!("CARGO_PKG_VERSION"),
            &now_iso(),
        );
        if let Err(error) = seeded {
            self.log.say(&format!("the settings are not all there: {error}"));
        }
        fs::create_dir_all(data::projects_folder(&self.guard))
            .map_err(AppError::io("cannot make the folder of the projects"))?;
        let clones = data::clones(&self.guard).into_iter().map(|clone| {
            let mut git = plain(Path::new("git"), self.checkout);
            git.args(["clone", "--no-checkout", "--local"]);
            git.arg(self.checkout).arg(clone).stdin(Stdio::null());
            self.log.start(git, "git")
        });
        clones.collect()
    }

    /// Starts them, and waits until the page's server answers.
    fn start_builders(&mut self, reserved: Option<TcpListener>) -> Result<Option<()>, AppError> {
        self.builders = None;
        // Before the server, so the first page has its styles.
        let once = self.tools.tailwind(self.checkout, Styles::Once);
        let mut once = self.log.start(once, "tailwindcss")?;
        let log = self.files.log();
        let server = page_server(
            &self.tools,
            self.checkout,
            &self.build_folder,
            &log,
            self.port,
            None,
        )?;
        match self.until_ended(&mut once)? {
            None => return Ok(None),
            Some(ended) if !ended.success() => {
                return Err(AppError::ToolFailed {
                    program: "tailwindcss",
                });
            }
            Some(_) => {}
        }
        drop(reserved);
        let since = SystemTime::now();
        let server = self.log.start(server, "dx")?;
        let styles = self.tools.tailwind(self.checkout, Styles::Always);
        let mut running = Running {
            server,
            _styles: self.log.start(styles, "tailwindcss")?,
            since,
        };
        let address = self.address();
        let answers = self.until(|_| {
            let answers = TcpStream::connect_timeout(&address, Duration::from_millis(300)).is_ok();
            // Asked after it: another program can have taken the port, and then `dx` ends.
            if !running.server.runs() {
                return Err(AppError::ToolFailed { program: "dx" });
            }
            Ok(answers.then_some(()))
        });
        self.builders = Some(running);
        if answers.as_ref().is_ok_and(Option::is_some) {
            self.log.say(&format!("The page comes from http://{address}/."));
        }
        answers
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    /// The page that shows an artifact. Without it the rest of the app runs, as in the original.
    fn build_viewer(&self) -> Option<Builder> {
        let folder = beside_this_program().ok()?.join(VIEWER_FOLDER);
        if folder.exists() {
            return None;
        }
        self.log.say("Building the page that shows an artifact.");
        let started = self.log.start(viewer_build(self.checkout, &folder), "build-page");
        if let Err(error) = &started {
            self.log
                .say(&format!("the page that shows an artifact is missing: {error}"));
        }
        started.ok()
    }

    /// The window runs from a copy of the newest build, the one that its core is started from too.
    fn open_window(&self, in_background: bool) -> Result<Child, AppError> {
        let failed = || AppError::io("cannot open the window of the preview");
        let this = original_program().map_err(failed())?;
        let copy = || {
            let part = format!("part-{}", std::process::id());
            copy_of(&this, &build_of(&this)?, &folder_in(&self.guard, "core")?, &part)
        };
        let folder = (!self.fresh).then(|| self.checkout.to_string_lossy());
        let restart_file = self.files.restart();
        let window = PreviewWindow::new(
            self.address(),
            folder.as_deref(),
            &restart_file.to_string_lossy(),
            in_background,
        );
        let mut command = plain(&copy().map_err(failed())?, &std::env::temp_dir());
        command
            .arg(WINDOW)
            .args(window.arguments())
            .env(DATA_DIR, self.guard.data_dir())
            .env(COPIED_FROM, &this)
            .env(CEILING, self.ceiling()?)
            // How it hears this program, and that this program is gone.
            .stdin(Stdio::piped());
        say_to(&mut command, &self.log.0).map_err(failed())?;
        let window = command.spawn().map_err(failed())?;
        self.log.say(&format!("The window is process {}.", window.id()));
        Ok(window)
    }

    /// A project of the preview lies in no repository of somebody else, so git looks no further up than its folder.
    fn ceiling(&self) -> Result<OsString, AppError> {
        let before = std::env::var_os(CEILING).unwrap_or_default();
        let folders = std::env::split_paths(&before).filter(|folder| !folder.as_os_str().is_empty());
        let own = std::iter::once(data::projects_folder(&self.guard));
        std::env::join_paths(folders.chain(own))
            .map_err(|error| AppError::io("cannot tell git where to stop")(std::io::Error::other(error)))
    }

    /// Asks the window to close, and keeps to that. Only one that does not hear it is ended, by the handle it has had
    /// since it was started.
    fn close(&self, mut window: Child) {
        self.log.say("Closing the window.");
        if let Some(input) = &mut window.stdin
            && let Err(error) = writeln!(input, "{QUIT}")
        {
            self.log.say(&format!("the window does not listen: {error}"));
        }
        let end = Instant::now() + WINDOW_ENDS;
        while matches!(window.try_wait(), Ok(None)) {
            if Instant::now() > end {
                self.log
                    .say("The window did not close by itself, so it was ended.");
                let _ = window.kill();
                let _ = window.wait();
                break;
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    /// The window has asked it already, unless it crashed.
    fn stop_core(&self) {
        if let Err(error) = tauri::async_runtime::block_on(stop_core(&self.guard)) {
            self.log.say(&format!("the core may still run: {error}"));
        }
    }

    /// What the app wrote when it asked for a restart. It counts once, and a stop comes before it.
    fn take_restart(&self) -> Option<String> {
        let file = self.files.restart();
        let asked = fs::read_to_string(&file).ok();
        forget(&file);
        asked.filter(|_| !self.files.stop().exists())
    }

    /// Before the window opens again. A build that fails leaves the last program, and the preview goes on with it.
    fn build_again(&mut self) -> Result<Option<()>, AppError> {
        let is_whole = self.builders.as_mut().is_some_and(|running| {
            running.server.runs() && !has_newer_manifest(self.checkout, running.since)
        });
        if !is_whole {
            self.log.say("Starting the page's server again.");
            if self.start_builders(None)?.is_none() {
                return Ok(None);
            }
        }
        let ended = self.until_ended(&mut self.build_program()?)?;
        if ended.is_some_and(|ended| !ended.success()) {
            self.log
                .say("The program did not build, so the last one opens again.");
        }
        Ok(ended.map(drop))
    }

    /// Whatever happened before, nothing that it started stays.
    fn end(&mut self) {
        self.stop_core();
        self.builders = None;
        page_step::end_turn(&self.build_folder);
    }
}

/// `dx` reads what a crate depends on only when it starts.
fn has_newer_manifest(checkout: &Path, since: SystemTime) -> bool {
    let crates = fs::read_dir(checkout.join("crates"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path().join("Cargo.toml"));
    ["Cargo.toml", "Cargo.lock"]
        .map(|name| checkout.join(name))
        .into_iter()
        .chain(crates)
        .filter_map(|file| fs::metadata(file).and_then(|about| about.modified()).ok())
        .any(|written| written > since)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_answered_before_anything_else_is_done() {
        let worktree = tempfile::tempdir().unwrap();
        let files = Files::new(worktree.path(), 5174);
        files.make_folders().unwrap();
        let stop = Stop::watch(files.clone());
        assert!(!stop.is_asked());
        fs::write(files.stop(), "worktree-removal").unwrap();
        let end = Instant::now() + Duration::from_millis(1500);
        while !stop.is_asked() && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(stop.is_asked());
        let said = fs::read_to_string(files.stopping()).unwrap();
        assert_eq!(said, std::process::id().to_string());
    }

    #[test]
    fn a_new_dependency_starts_the_server_again() {
        let checkout = tempfile::tempdir().unwrap();
        let folder = checkout.path().join("crates").join("one");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("Cargo.toml"), "").unwrap();
        let later = SystemTime::now() + Duration::from_secs(60);
        assert!(!has_newer_manifest(checkout.path(), later));
        assert!(has_newer_manifest(checkout.path(), SystemTime::UNIX_EPOCH));
    }
}
