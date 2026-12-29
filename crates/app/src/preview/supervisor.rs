//! Runs for as long as a preview does: the part of `scripts/dev.js`.
//!
//! It has no terminal, so all that it and its programs say goes to the log. The window and its core are asked to end. What is left
//! of them after that ends with the job that holds them (`together.rs`), and the builders end with theirs (`children.rs`).

use std::cell::RefCell;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use kangentic_run_guard::RunGuard;
use kangentic_startup::start::DEV_RESTART_BACKGROUND_LINE;

use super::agents::{PreviewAgents, write_mock_agent};
use super::children::Builder;
use super::core_updates::{Build, CoreUpdates};
use super::data;
use super::files::{Files, now_iso};
use super::kept_page::START;
use super::kept_program;
use super::launcher::watch_with;
use super::options::PreviewWindow;
use super::page_builder::{KEPT, PageBuilder, Pages};
use super::saves::Saves;
use super::together::Together;
use super::updates::{Next, Updates, Ways};
use super::window::{EARLIER_PAGE, NEW_CORE, NEWEST_PAGE, QUIT, RESTART, WINDOW};
use crate::core::{answers_as, build_of, copy_of, copy_with_time, stop_core};
use crate::error::AppError;
use crate::live::{self, FOLDER, Tools, plain, say_to, viewer_build};
use crate::place::{COPIED_FROM, DATA_DIR, Place, folder_in, original_program};
use crate::shipped::{VIEWER_FOLDER, beside_this_program};

/// The app of the task gives a preview 1500 ms to say that it heard the stop.
const LOOK_FOR_STOP: Duration = Duration::from_millis(250);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// How long a new core may take until it answers. The one before it ends first, which can take 15 s by itself.
const CORE_ANSWERS: Duration = Duration::from_secs(40);
/// As long as the original gives its app to quit.
const WINDOW_ENDS: Duration = Duration::from_secs(8);

const CEILING: &str = "GIT_CEILING_DIRECTORIES";

pub fn run(
    place: &Place,
    port: u16,
    fresh: bool,
    agents: PreviewAgents,
) -> Result<ExitCode, AppError> {
    let checkout = place.checkout()?;
    let files = Files::new(checkout, port);
    files
        .make_folders()
        .map_err(AppError::io("cannot make the folders of the preview"))?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(files.log());
    let log = Log {
        file: Arc::new(log.map_err(AppError::io("cannot write the log of the preview"))?),
        from: Instant::now(),
    };
    // Nobody sees what this program prints.
    hold_together(place, port, (fresh, agents), &files, &log)
        .inspect_err(|error| log.say(&error.to_string()))
}

fn hold_together(
    place: &Place,
    port: u16,
    how: (bool, PreviewAgents),
    files: &Files,
    log: &Log,
) -> Result<ExitCode, AppError> {
    let held = files
        .hold_port()
        .map_err(AppError::io("cannot take the port of the preview"))?;
    let Some(_port) = held else {
        log.say(&format!("Port {port} belongs to another preview."));
        return Ok(ExitCode::FAILURE);
    };
    // Before its number is there to read, or whoever reads it takes this for a dead one.
    let _life = files
        .hold_life()
        .map_err(AppError::io("cannot say that this preview runs"))?;
    // Early, because the launcher waits for it.
    files
        .write_pid()
        .map_err(AppError::io("cannot say which process this is"))?;
    let stop = Stop::watch(files.clone());
    let data = place.preview_data_dir();
    log.say(&format!("Data: {}", data.display()));
    log.say(match how.1 {
        PreviewAgents::Mock => "Agents: the mock one.",
        PreviewAgents::Real => "Agents: real ones, on the cheapest model at the lowest effort.",
    });
    if let Some(missing) = original_program()
        .ok()
        .and_then(|app| live::missing_beside(&app))
    {
        log.say(&missing);
    }
    if let Ok(program) = std::env::current_exe() {
        // For whoever has lost what the launcher said.
        log.say(&format!("Watch: {}", watch_with(&program, port)));
    }

    // The builders end with the preview. What the window started stays until its core has written its last.
    let mut together = None;
    let ended = Preview::prepare(place, port, how, files, log, &stop).and_then(|mut preview| {
        let tools = Tools::find(place)?;
        let held = Together::new(&preview.guard);
        let held = held.map_err(AppError::io(
            "cannot hold the programs of the preview together",
        ))?;
        preview.run(tools, together.insert(held))
    });
    let exit_code = match ended {
        Ok(exit_code) => exit_code,
        Err(error) => {
            log.say(&error.to_string());
            1
        }
    };
    // A preview that ends by itself says so too, so a new one waits for it.
    say_stopping(files);
    let core = end_core(&data);
    #[cfg_attr(
        unix,
        expect(clippy::drop_non_drop, reason = "only Windows has a job to let go of")
    )]
    drop(together);
    if let Err(error) = files.write_record(exit_code) {
        log.say(&format!("cannot write how it ended: {error}"));
    }
    let started = Instant::now();
    // A core that still runs has its databases open, so nothing is taken from under it.
    match core.map(|()| data::take_away(&data)) {
        Ok(Ok(())) => log.say(&format!(
            "The data is out of the way, after {} ms.",
            started.elapsed().as_millis()
        )),
        Ok(Err(error)) => log.say(&format!(
            "a part of the data stays until the next preview: {error}"
        )),
        Err(error) => log.say(&format!(
            "the data stays until the next preview, because its core may still run: {error}"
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

/// Asks the core of this data folder to end, and waits until it has. The window has asked it already, unless it crashed.
fn end_core(data: &Path) -> Result<(), AppError> {
    let guard = RunGuard::new(data)?;
    tauri::async_runtime::block_on(stop_core(&guard)).map(drop)
}

#[derive(Clone)]
struct Log {
    file: Arc<File>,
    from: Instant,
}

impl Log {
    /// A full disk is no reason to end a preview.
    fn say(&self, line: &str) {
        let time = self.from.elapsed().as_secs_f64();
        // A full disk is no reason to end a preview.
        let _ = writeln!(&*self.file, "[preview] {time:.1} s: {line}");
    }

    fn start(&self, command: Command, program: &'static str) -> Result<Builder, AppError> {
        Builder::start(command, &self.file)
            .map_err(AppError::io(format!("{program} did not start")))
    }
}

/// Hears the stop on a thread of its own, because the app of the task does not wait for a build.
struct Stop(Arc<AtomicBool>);

impl Stop {
    fn watch(files: Files) -> Self {
        let asked = Arc::new(AtomicBool::new(false));
        let heard = Arc::clone(&asked);
        #[cfg(unix)]
        hear_signals(&files, &asked);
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

/// `process.on('SIGINT')` and the two others of `dev.js`. Without them the builders, which lead process groups of their own,
/// and the window would outlive this program.
#[cfg(unix)]
fn hear_signals(files: &Files, asked: &Arc<AtomicBool>) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [
        SignalKind::interrupt(),
        SignalKind::terminate(),
        SignalKind::hangup(),
    ] {
        let (files, asked) = (files.clone(), Arc::clone(asked));
        tauri::async_runtime::spawn(async move {
            // One that cannot be heard ends this program, as it would without this.
            if let Ok(mut heard) = signal(kind) {
                heard.recv().await;
                say_stopping(&files);
                asked.store(true, Ordering::Relaxed);
            }
        });
    }
}

/// Without it, whoever asked for the stop takes the preview for one that does not hear.
fn say_stopping(files: &Files) {
    // Whoever asked for the stop then ends this program without waiting.
    let _ = fs::write(files.stopping(), std::process::id().to_string());
}

struct Preview<'a> {
    place: &'a Place,
    checkout: &'a Path,
    files: &'a Files,
    log: &'a Log,
    stop: &'a Stop,
    guard: RunGuard,
    /// What the builds of the page keep from one preview to the next.
    build_folder: PathBuf,
    /// The newest program that this preview has built, or the one it was started from. The one in the build folder can be
    /// from any other command of the app, and then without the tools for developers.
    program: PathBuf,
    port: u16,
    fresh: bool,
    agents: PreviewAgents,
    viewer: RefCell<Viewer>,
}

/// The page that shows an artifact, which is built beside each window.
struct Viewer {
    build: Option<Builder>,
    /// When the build began that made the one that is there. `None` when that is not known, or it failed.
    made: Option<SystemTime>,
    /// It came with the program that was kept, and nothing of either has changed. That holds for the first window.
    is_right: bool,
}

impl<'a> Preview<'a> {
    fn prepare(
        place: &'a Place,
        port: u16,
        (fresh, agents): (bool, PreviewAgents),
        files: &'a Files,
        log: &'a Log,
        stop: &'a Stop,
    ) -> Result<Self, AppError> {
        let checkout = place.checkout()?;
        let own = RunGuard::new(&place.data_dir)?;
        let build_folder =
            folder_in(&own, FOLDER).map_err(AppError::io("cannot use the live folder"))?;
        let data = place.preview_data_dir();
        // One of a preview that crashed can still run there.
        end_core(&data)?;
        let guard = RunGuard::new(&data)?;
        data::make_empty(&data)
            .map_err(AppError::io("cannot empty the data folder of the preview"))?;
        let newest =
            folder_in(&guard, "newest").map_err(AppError::io("cannot use the preview's folder"))?;
        let preview = Self {
            place,
            checkout,
            files,
            log,
            stop,
            guard,
            build_folder,
            program: newest.join(format!("{}{}", live::APP, std::env::consts::EXE_SUFFIX)),
            port,
            fresh,
            agents,
            viewer: RefCell::new(Viewer {
                build: None,
                made: None,
                is_right: false,
            }),
        };
        fs::create_dir_all(newest).map_err(AppError::io("cannot use the preview's folder"))?;
        // This one is a copy of the program that the launcher was.
        let this =
            std::env::current_exe().map_err(AppError::io("cannot tell where this program is"))?;
        preview.keep(&this, || true)?;
        Ok(preview)
    }

    /// Under another name first, because the window may be reading the last one.
    fn keep(&self, program: &Path, is_whole: impl Fn() -> bool) -> Result<bool, AppError> {
        let failed = || AppError::io("cannot keep the program of the preview");
        let part = self.program.with_extension("part");
        copy_with_time(program, &part).map_err(failed())?;
        // It can have been written while it was copied.
        if !is_whole() {
            return Ok(false);
        }
        fs::rename(&part, &self.program).map_err(failed())?;
        Ok(true)
    }

    /// Takes the program that the preview's own build has written. False when another command of the app has written one since,
    /// which can be without the tools for developers.
    fn keep_newest(&self, newest: &str) -> Result<bool, AppError> {
        let is_it = |program: &Path| build_of(program).is_ok_and(|build| build == newest);
        if is_it(&self.program) {
            return Ok(true);
        }
        let built = Self::built_program()?;
        if !is_it(&built) {
            return Ok(false);
        }
        self.keep(&built, || is_it(&built))
    }

    /// The program that Cargo writes.
    fn built_program() -> Result<PathBuf, AppError> {
        original_program().map_err(AppError::io("cannot tell where this program is"))
    }

    /// The exit code, once the window is closed or somebody asked for the end.
    fn run(&mut self, tools: Tools, together: &Together) -> Result<i32, AppError> {
        // The page is served from the first moment, so no other preview takes the port for a free one.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, self.port))
            .map_err(AppError::io(format!("port {} is not free", self.port)))?;
        let mut clones = if self.fresh { Vec::new() } else { self.fill()? };
        let log = self.files.log();
        // Before anybody reads the sources, so no save falls in between.
        let mut saves = Saves::watch(self.checkout)
            .inspect_err(|error| {
                self.log.say(&format!(
                    "a change needs a new preview, because nobody tells of it: {error}"
                ));
            })
            .ok();
        // Each reads all sources of its own.
        let (kept, known, pages) = thread::scope(|threads| {
            let kept = threads.spawn(|| kept_program::best(self.place));
            let known = threads.spawn(|| Saves::contents_of(self.checkout));
            let folder = self.build_folder.join(KEPT);
            let shelf = kept_program::shelf_of(self.place, "pages", folder, START)?;
            let pages = PageBuilder::open(
                listener,
                self.checkout,
                (&self.build_folder, shelf),
                tools,
                &log,
            );
            Ok::<_, AppError>((kept.join(), known.join().unwrap_or_default(), pages?))
        })?;
        if let Some(saves) = &mut saves {
            saves.begin(known);
        }
        let kept = kept.unwrap_or(Ok(None)).unwrap_or_else(|error| {
            self.log.say(&format!(
                "what earlier previews have built is not used: {error}"
            ));
            None
        });
        let this = std::env::current_exe().and_then(|this| build_of(&this));
        let this = this.map_err(AppError::io("cannot tell where this program is"))?;
        // Another preview can have kept a newer one since the launcher looked.
        let kept = kept.filter(|kept| kept.id == this);
        let sources = kept
            .as_ref()
            .map(|kept| kept.made_from.names_in(self.checkout));
        let core = CoreUpdates::new(Self::built_program()?, this, sources.unwrap_or_default());
        self.viewer.get_mut().is_right = kept.as_ref().is_some_and(kept_program::has_right_viewer);
        self.log
            .say(&format!("The page comes from http://{}/.", self.address()));
        match pages.why_earlier() {
            None => self.log.say("The page is the newest one, from an earlier preview."),
            Some(why) if pages.has_page() => self.log.say(&format!(
                "The window opens with an EARLIER PAGE, because {why}. The new one is built, and the window loads it then."
            )),
            Some(_) => self
                .log
                .say("There is no page yet, so the window opens once the first one is built."),
        }
        let mut updates = Updates::new(self.checkout, self.files, core, pages, saves);
        updates.start();
        match &kept {
            Some(kept) => updates.program_is_earlier(&kept.differs),
            None => updates.program_was_not_kept(),
        }
        // The core takes a clone as it is, so a half one would stay half.
        for clone in &mut clones {
            match self.until_ended(clone)? {
                None => return Ok(0),
                // The core tries it once more, and shows the Welcome screen when that fails too.
                Some(ended) if !ended.success() => {
                    self.log.say("A copy of the worktree was not made.")
                }
                Some(_) => {}
            }
        }
        let has_page = self.until(|| {
            self.look(&mut updates, None)?;
            Ok(updates.pages.has_page().then_some(()))
        });
        if has_page?.is_none() {
            return Ok(0);
        }

        let mut in_background = true;
        loop {
            self.build_viewer();
            let mut window = self.open_window(in_background, together)?;
            let build =
                build_of(&self.program).map_err(AppError::io("cannot tell which program runs"))?;
            updates.window_is_new(build);
            let ended = match self.keep_open(&mut window, &mut updates) {
                Ok(Some(ended)) => ended,
                asked_or_failed => {
                    self.close(window);
                    return asked_or_failed.map(|_| 0);
                }
            };
            let Some(stays_in_background) = self.take_restart() else {
                self.log.say(&format!("The window is closed ({ended})."));
                // `code || 0`: what a signal ended has no code.
                return Ok(ended.code().unwrap_or(0));
            };
            self.log.say("The app restarts.");
            if let Err(error) = end_core(self.guard.data_dir()) {
                self.log.say(&format!("the core may still run: {error}"));
            }
            in_background = stays_in_background;
            if self.build_again(&mut updates)?.is_none() {
                return Ok(0);
            }
        }
    }

    /// Until the window is closed, every change reaches it.
    fn keep_open(
        &self,
        window: &mut Child,
        updates: &mut Updates,
    ) -> Result<Option<ExitStatus>, AppError> {
        // What the title of the window says. A new one says nothing about its page.
        let mut is_newest = true;
        self.until(|| {
            if updates.pages.why_earlier().is_none() != is_newest {
                is_newest = !is_newest;
                self.tell(window, if is_newest { NEWEST_PAGE } else { EARLIER_PAGE });
            }
            self.look(updates, Some(window))?;
            window
                .try_wait()
                .map_err(AppError::io("cannot wait for the window"))
        })
    }

    /// Goes on with what was saved, and tells the window of a new program when there is a window.
    fn look(&self, updates: &mut Updates, window: Option<&mut Child>) -> Result<(), AppError> {
        let next = updates.look(&Ways {
            build: &|| self.build_program(),
            say: &|line| self.log.say(line),
        });
        if !updates.is_building_program()
            && self.has_ended_the_viewer()?
            && let Some(since) = updates.built.take()
        {
            self.keep_for_the_next(updates.core.newest().to_owned(), since);
        }
        if next == Next::Nothing {
            return Ok(());
        }
        let newest = updates.core.newest().to_owned();
        match self.keep_newest(&newest) {
            Ok(true) => {}
            Ok(false) => {
                self.log.say(
                    "Another command has written the program meanwhile, so it is built once more.",
                );
                updates.program_was_replaced();
                return Ok(());
            }
            Err(error) => {
                self.log.say(&format!("the core stays as it is: {error}"));
                updates.core_failed(error.to_string());
                return Ok(());
            }
        }
        if let Some(window) = window {
            if next == Next::Restart {
                self.log.say("The app is asked to restart.");
                self.tell(window, RESTART);
            } else {
                self.log.say("A core of the new program takes over.");
                self.tell(window, NEW_CORE);
                updates.core_starts(self.hear_new_core(newest));
            }
        }
        Ok(())
    }

    /// Asks beside the rest, because a core that has just started takes its time.
    fn hear_new_core(&self, build: String) -> Receiver<bool> {
        let (tell, answers) = channel();
        let guard = self.guard.clone();
        tauri::async_runtime::spawn(async move {
            let asks = async {
                while !answers_as(&guard, &build).await {
                    tokio::time::sleep(LOOK_AGAIN).await;
                }
            };
            let has_answered = tokio::time::timeout(CORE_ANSWERS, asks).await.is_ok();
            // Nobody waits for it once the window is another one.
            let _ = tell.send(has_answered);
        });
        answers
    }

    /// Beside the rest, because the window waits for its new core.
    fn keep_for_the_next(&self, newest: String, since: SystemTime) {
        let (place, log) = (self.place.clone(), self.log.clone());
        let viewer = self.viewer.borrow().made;
        thread::spawn(
            move || match kept_program::keep_built(&place, &newest, since, viewer) {
                Ok(true) => log.say("The program is kept for the next preview."),
                Ok(false) => log.say(
                    "The program is not kept, because something was saved or built meanwhile.",
                ),
                Err(error) => log.say(&format!(
                    "the next preview has to build its program: {error}"
                )),
            },
        );
    }

    fn tell(&self, window: &mut Child, word: &str) {
        let told = window.stdin.as_mut().map(|input| writeln!(input, "{word}"));
        if let Some(Err(error)) = told {
            self.log
                .say(&format!("the window does not listen: {error}"));
        }
    }

    fn build_program(&self) -> Result<Box<dyn Build>, AppError> {
        let build = self
            .log
            .start(live::programs_build(self.checkout), "cargo")?;
        Ok(Box::new(build))
    }

    /// Asks until there is an answer. `None` when somebody asked for the end first.
    fn until<T>(
        &self,
        mut ask: impl FnMut() -> Result<Option<T>, AppError>,
    ) -> Result<Option<T>, AppError> {
        loop {
            if self.stop.is_asked() {
                return Ok(None);
            }
            if let Some(answer) = ask()? {
                return Ok(Some(answer));
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    fn until_ended(&self, builder: &mut Builder) -> Result<Option<ExitStatus>, AppError> {
        self.until(|| {
            builder
                .ended()
                .map_err(AppError::io("cannot wait for a builder"))
        })
    }

    /// The seeds of the original, and the copies of the worktree that are its two projects.
    fn fill(&self) -> Result<Vec<Builder>, AppError> {
        let data = self.guard.data_dir();
        let agent = match self.agents {
            PreviewAgents::Mock => write_mock_agent(data, self.checkout).map(Some),
            PreviewAgents::Real => Ok(None),
        };
        let seeded = agent.and_then(|agent| {
            let version = env!("CARGO_PKG_VERSION");
            data::seed(data, self.checkout, version, &now_iso(), agent.as_deref())
        });
        if let Err(error) = seeded {
            self.log
                .say(&format!("the settings are not all there: {error}"));
        }
        fs::create_dir_all(data::projects_folder(&self.guard))
            .map_err(AppError::io("cannot make the folder of the projects"))?;
        let clones = data::clones(&self.guard).into_iter().filter_map(|clone| {
            let mut git = plain(Path::new("git"), self.checkout);
            // The original takes `--local`, which gives every object a second name: 14 s for the two. A preview only reads what is
            // there, and is gone before git takes an old object away.
            git.args(["clone", "--no-checkout", "--shared"]);
            git.arg(self.checkout).arg(clone).stdin(Stdio::null());
            // The core tries it once more.
            let started = self.log.start(git, "git");
            started
                .inspect_err(|error| self.log.say(&error.to_string()))
                .ok()
        });
        Ok(clones.collect())
    }

    fn address(&self) -> SocketAddr {
        SocketAddr::from((Ipv4Addr::LOCALHOST, self.port))
    }

    /// The page that shows an artifact, before each window as in the original, unless the last one is still right: Cargo needs the
    /// processors that the window opens with. Without that page the rest of the app runs.
    fn build_viewer(&self) {
        let Ok(folder) = beside_this_program().map(|folder| folder.join(VIEWER_FOLDER)) else {
            return;
        };
        let mut viewer = self.viewer.borrow_mut();
        if folder.exists() && viewer.made.is_some_and(kept_program::is_viewer_from) {
            return;
        }
        viewer.made = Some(SystemTime::now());
        if std::mem::take(&mut viewer.is_right) && folder.exists() {
            return;
        }
        // The last one ends first, or both would write the page.
        viewer.build = None;
        let started = self
            .log
            .start(viewer_build(self.checkout, &folder), "build-page");
        if let Err(error) = &started {
            viewer.made = None;
            self.log.say(&format!(
                "the page that shows an artifact is missing: {error}"
            ));
        }
        viewer.build = started.ok();
    }

    /// Whether nobody writes that page now.
    fn has_ended_the_viewer(&self) -> Result<bool, AppError> {
        let mut viewer = self.viewer.borrow_mut();
        let Some(build) = &mut viewer.build else {
            return Ok(true);
        };
        let Some(ended) = build
            .ended()
            .map_err(AppError::io("cannot wait for a builder"))?
        else {
            return Ok(false);
        };
        viewer.build = None;
        if !ended.success() {
            viewer.made = None;
        }
        Ok(true)
    }

    /// The window runs from a copy of the program that its core is started from too.
    fn open_window(&self, in_background: bool, together: &Together) -> Result<Child, AppError> {
        let failed = || AppError::io("cannot open the window of the preview");
        let copy = || {
            let part = format!("part-{}", std::process::id());
            let build = build_of(&self.program)?;
            copy_of(
                &self.program,
                &build,
                &folder_in(&self.guard, "core")?,
                &part,
            )
        };
        let folder = (!self.fresh).then(|| self.checkout.to_string_lossy());
        let restart_file = self.files.restart();
        let window = PreviewWindow::new(
            self.address(),
            &self.program,
            folder.as_deref(),
            &restart_file.to_string_lossy(),
            in_background,
        );
        let mut command = plain(&copy().map_err(failed())?, &std::env::temp_dir());
        self.agents.give(&mut command, self.guard.data_dir());
        command
            .arg(WINDOW)
            .args(window.arguments())
            .env(DATA_DIR, self.guard.data_dir())
            .env(COPIED_FROM, Self::built_program()?)
            .env(CEILING, self.ceiling()?)
            // How it hears this program, and that this program is gone.
            .stdin(Stdio::piped());
        say_to(&mut command, &self.log.file).map_err(failed())?;
        let mut window = command.spawn().map_err(failed())?;
        if let Err(error) = together.take_in(&mut window) {
            // It has started nothing, because nobody told it that it may.
            let _ = window.kill();
            let _ = window.wait();
            return Err(failed()(error));
        }
        self.log
            .say(&format!("The window is process {}.", window.id()));
        Ok(window)
    }

    /// A project of the preview lies in no repository of somebody else, so git looks no further up than its folder.
    fn ceiling(&self) -> Result<OsString, AppError> {
        let before = std::env::var_os(CEILING).unwrap_or_default();
        let folders =
            std::env::split_paths(&before).filter(|folder| !folder.as_os_str().is_empty());
        let own = std::iter::once(data::projects_folder(&self.guard));
        std::env::join_paths(folders.chain(own)).map_err(|error| {
            AppError::io("cannot tell git where to stop")(std::io::Error::other(error))
        })
    }

    /// Asks the window to close, and keeps to that. Only one that does not hear it is ended, by the handle it has had
    /// since it was started.
    fn close(&self, mut window: Child) {
        self.log.say("Closing the window.");
        if let Some(input) = &mut window.stdin
            && let Err(error) = writeln!(input, "{QUIT}")
        {
            self.log
                .say(&format!("the window does not listen: {error}"));
        }
        let end = Instant::now() + WINDOW_ENDS;
        while matches!(window.try_wait(), Ok(None)) {
            if Instant::now() > end {
                self.log
                    .say("The window did not close by itself, so it was ended.");
                // It can have ended just now. Nobody reads how it did.
                let _ = window.kill();
                let _ = window.wait();
                break;
            }
            thread::sleep(LOOK_AGAIN);
        }
    }

    /// Whether the app asked for a restart, and then whether it stays in the background. It counts once, and a stop comes
    /// before it.
    fn take_restart(&self) -> Option<bool> {
        let file = self.files.restart();
        let stays_in_background = restart_asked(&file).unwrap_or_else(|error| {
            self.log.say(&format!(
                "The app asked for a restart, and its request does not go away, so this ends: {error}"
            ));
            None
        });
        stays_in_background.filter(|_| !self.files.stop().exists())
    }

    /// Before the window opens again. As in the original, no failure of a build ends the preview, because its data would go
    /// with it. A program that does not build leaves the last one. `None` when somebody asked for the end first.
    fn build_again(&self, updates: &mut Updates) -> Result<Option<()>, AppError> {
        updates.window_is_gone();
        if !updates.hears_saves() {
            updates.build_program();
        }
        let built = self.until(|| {
            self.look(updates, None)?;
            Ok((!updates.is_building_program()).then_some(()))
        })?;
        if updates.screen.has_program_failed() {
            self.log
                .say("The program does not build, so the last one opens again.");
        }
        Ok(built)
    }
}

/// `consumeRestartRequest()`: whether there is a request, and then whether it says to stay in the background. One that
/// cannot be read is still one, and shows the window. One that stays would count again and again, so it fails.
fn restart_asked(file: &Path) -> std::io::Result<Option<bool>> {
    if !file.exists() {
        return Ok(None);
    }
    let asked = fs::read_to_string(file).unwrap_or_default();
    fs::remove_file(file)?;
    Ok(Some(
        asked
            .lines()
            .any(|line| line == DEV_RESTART_BACKGROUND_LINE),
    ))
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
    fn a_request_for_a_restart_counts_once() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("dev-5174.restart");
        assert_eq!(restart_asked(&file).unwrap(), None);
        let in_background = format!("1\r\n{DEV_RESTART_BACKGROUND_LINE}\n");
        for (text, expected) in [(&*in_background, true), ("1", false), ("", false)] {
            fs::write(&file, text).unwrap();
            assert_eq!(restart_asked(&file).unwrap(), Some(expected), "{text:?}");
            assert_eq!(restart_asked(&file).unwrap(), None);
        }
        // Not text, and still a request.
        fs::write(&file, [0xff, 0xfe]).unwrap();
        assert_eq!(restart_asked(&file).unwrap(), Some(false));
        // This one cannot go away.
        fs::create_dir(&file).unwrap();
        assert!(restart_asked(&file).is_err());
    }

    /// A folder where no core ever ran, or that is not there yet, is free.
    #[test]
    fn a_data_folder_without_a_core_is_free() {
        let home = tempfile::tempdir().unwrap();
        end_core(home.path()).unwrap();
        end_core(&home.path().join("not-there")).unwrap();
    }
}
