//! Finding the core, starting it and asking it to stop. Nothing here ends a process.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use kangentic_core_link::{LinkError, Role, Window, find_or_start, start_watched};
use kangentic_crash_reports::ProgramName;
use kangentic_program::ProgramError;
use kangentic_run_guard::RunGuard;

use super::app_program::CARRIES_ON;
use crate::messages::{AskBuild, StopCore};
use crate::place::{COPIED_FROM, DATA_DIR, folder_in, original_program, runs_from_copies};
use crate::window_messages::OpenNamed;

/// How long a core may take to answer after it was started, and to end after it was asked to.
const PATIENCE: Duration = Duration::from_secs(15);

/// How long the window waits for the folder that its start names, before it shows the project that was open last.
const OPENS_WITHIN: Duration = Duration::from_secs(15);

/// How often a window that opens asks a core of another build to stop. A window of that build looks for its core
/// too, and can start it again first.
const REPLACES: u32 = 3;

/// What the copies of debug builds start with. Nothing else in their folder is this app's to take away.
pub const COPY: &str = "kangentic-app-";

/// Why the last core that could not start did not. It has no terminal to say it in.
const FAILURE: &str = "core-failure.txt";

/// The program a window starts its core with.
#[derive(Debug, Clone)]
pub struct CoreProgram {
    program: PathBuf,
    copied_from: Option<PathBuf>,
    build: String,
    /// What a preview's window hands to its core: how the app was started.
    launch: Vec<String>,
}

impl CoreProgram {
    /// Of `this` program. A debug build runs from a copy in the data folder, because Windows does not let `cargo` replace a
    /// program that runs, and the core outlives every window.
    pub fn of(this: &Path, guard: &RunGuard, launch: Vec<String>) -> io::Result<Self> {
        let build = build_of(this)?;
        if !runs_from_copies() {
            return Ok(Self {
                program: this.to_owned(),
                copied_from: None,
                build,
                launch,
            });
        }
        let part = format!("part-{}", std::process::id());
        let program = copy_of(this, &build, &folder_in(guard, "core")?, &part)?;
        Ok(Self {
            program,
            copied_from: Some(original_program()?),
            build,
            launch,
        })
    }

    /// For the place of a core that has gone while its window is open. Only a preview's has something to carry on with: any
    /// other core opens the last project by itself.
    pub fn that_carries_on(mut self) -> Self {
        if !self.launch.is_empty() {
            self.launch.push(CARRIES_ON.to_owned());
        }
        self
    }

    fn start(&self, data_dir: &Path) -> io::Result<()> {
        // The core starts in it, before it could make it itself.
        fs::create_dir_all(data_dir)?;
        let mut command = Command::new(&self.program);
        command.args(["core", &self.build]).args(&self.launch);
        command.current_dir(data_dir);
        // The copy is in no checkout, so it cannot find the folder by itself.
        command.env(DATA_DIR, data_dir);
        if let Some(program) = &self.copied_from {
            command.env(COPIED_FROM, program);
        }
        let (started, ending) = start_watched(&mut command)?;
        crate::failures::watch(ProgramName::Core, started.pid, ending);
        Ok(())
    }
}

/// Tells two builds apart: the program's size and when it was written.
pub fn build_of(program: &Path) -> io::Result<String> {
    let about = fs::metadata(program)?;
    let written = about.modified()?.duration_since(UNIX_EPOCH);
    let written = written.map_err(io::Error::other)?.as_millis();
    Ok(format!("{:x}-{written:x}", about.len()))
}

/// The copy is the same build as the original, which goes by its time too. Windows copies that by itself.
pub fn copy_with_time(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to)?;
    if cfg!(unix) {
        let written = fs::metadata(from)?.modified()?;
        fs::File::options()
            .append(true)
            .open(to)?
            .set_modified(written)?;
    }
    Ok(())
}

/// The copy of this build in the folder, made when it is not there. Two windows can do this at once, each with
/// a `part` of its own.
pub fn copy_of(this: &Path, build: &str, folder: &Path, part: &str) -> io::Result<PathBuf> {
    let name = format!("{COPY}{build}{}", env::consts::EXE_SUFFIX);
    let program = folder.join(&name);
    if program.is_file() {
        return Ok(program);
    }
    fs::create_dir_all(folder)?;
    forget_other_builds(folder, &name);
    // Under another name first, so a copy that was cut short is never taken for a whole one.
    let part = folder.join(part);
    copy_with_time(this, &part)?;
    if let Err(error) = fs::rename(&part, &program) {
        // A part that stays only takes room.
        let _ = fs::remove_file(&part);
        // The other window was first, and Windows does not replace a program that runs.
        if !program.is_file() {
            return Err(error);
        }
    }
    Ok(program)
}

/// Takes away the copies of earlier builds. One that still runs stays, and goes the next time.
fn forget_other_builds(folder: &Path, this: &str) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(COPY) && name != this {
            // One that still runs cannot go yet.
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Connects to the core, and starts one when there is none.
///
/// With `replace`, a core of another build is asked to stop first. Only a window that opens does that: later on
/// the core may be the one another window of a newer build has started.
pub async fn find_core(
    guard: &RunGuard,
    core: &CoreProgram,
    replace: bool,
) -> Result<Window, ProgramError> {
    if replace {
        of_build(&core.build, || connect(guard, core)).await
    } else {
        connect(guard, core).await
    }
}

/// Connects until the core is of this build, and asks every other one to stop.
async fn of_build<F>(build: &str, connect: impl Fn() -> F) -> Result<Window, ProgramError>
where
    F: Future<Output = Result<Window, ProgramError>>,
{
    for _ in 0..=REPLACES {
        let window = connect().await?;
        if window
            .request(&AskBuild {})
            .await
            .is_ok_and(|its| its == build)
        {
            return Ok(window);
        }
        ask_to_stop(&window).await?;
    }
    let why = "a window of another build keeps starting its own core. Close that window first";
    Err(ProgramError::Core(why.to_owned()))
}

async fn connect(guard: &RunGuard, core: &CoreProgram) -> Result<Window, ProgramError> {
    let failure = guard.data_dir().join(FAILURE);
    let start = {
        let (core, data_dir, failure) =
            (core.clone(), guard.data_dir().to_owned(), failure.clone());
        move || {
            // What an earlier core wrote there says nothing about this one. Mostly there is no such file.
            let _ = fs::remove_file(failure);
            core.start(&data_dir)
        }
    };
    match find_or_start(guard, Role::Core, PATIENCE, start).await {
        Err(error @ LinkError::NotRunning { .. }) => Err(match fs::read_to_string(&failure) {
            Ok(why) => ProgramError::Core(why),
            Err(_) => error.into(),
        }),
        found => Ok(found?),
    }
}

/// Whether a core of this build answers in this data folder now. Starts none.
pub async fn answers_as(guard: &RunGuard, build: &str) -> bool {
    match Window::connect(guard, Role::Core).await {
        Ok(window) => window
            .request(&AskBuild {})
            .await
            .is_ok_and(|its| its == build),
        Err(_) => false,
    }
}

/// Asks the core of this data folder to stop, and says whether there was one.
pub async fn stop_core(guard: &RunGuard) -> Result<bool, ProgramError> {
    match Window::connect(guard, Role::Core).await {
        Err(LinkError::NotRunning { .. }) => Ok(false),
        window => {
            ask_to_stop(&window?).await?;
            Ok(true)
        }
    }
}

async fn ask_to_stop(window: &Window) -> Result<(), ProgramError> {
    match window.request(&StopCore {}).await {
        // It can be gone before its answer is here.
        Ok(()) | Err(LinkError::ConnectionLost) => {}
        Err(error) => return Err(error.into()),
    }
    tokio::time::timeout(PATIENCE, window.lost())
        .await
        .map_err(|_| ProgramError::Core("the core was asked to stop and still runs".to_owned()))
}

/// `openProjectByPath` for the folder that the start names. It is done before the page asks for its first board, so that
/// the page shows this project at once. The core may have run for long, so this is no argument of its start.
pub async fn open_project(core: &Window, path: String) {
    let asked = OpenNamed { path };
    let opened = core.request(&asked);
    let why = match tokio::time::timeout(OPENS_WITHIN, opened).await {
        Ok(Ok(_)) => return,
        Ok(Err(error)) => error.to_string(),
        Err(_) => "it takes too long".to_owned(),
    };
    // The project that was open last is shown.
    eprintln!("kangentic-app: the folder was not opened: {why}");
}

/// For the window that waits for this core.
pub fn write_failure(guard: &RunGuard, error: &ProgramError) {
    // With no file the window says that no core runs.
    let _ = fs::write(guard.data_dir().join(FAILURE), error.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_is_built_again_is_another_build() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("app");
        fs::write(&program, "one").unwrap();
        let first = build_of(&program).unwrap();
        assert_eq!(build_of(&program).unwrap(), first);
        fs::write(&program, "other").unwrap();
        assert_ne!(build_of(&program).unwrap(), first);
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn a_copy_takes_the_place_of_earlier_ones_and_of_nothing_else() {
        let home = tempfile::tempdir().unwrap();
        let (this, folder) = (
            home.path().join("app"),
            home.path().join("data").join("core"),
        );
        fs::write(&this, "one").unwrap();
        let minute = std::time::Duration::from_secs(60);
        let before = std::time::SystemTime::now() - minute;
        let file = fs::File::options().append(true).open(&this).unwrap();
        file.set_modified(before).unwrap();
        drop(file);
        let first = copy_of(&this, "1", &folder, "part-1").unwrap();
        assert_eq!(
            build_of(&first).unwrap(),
            build_of(&this).unwrap(),
            "it is the same build"
        );
        assert_eq!(fs::read_to_string(&first).unwrap(), "one");
        // Another window's copy that is not whole yet, and a file somebody else keeps there.
        fs::write(folder.join("part-9"), "o").unwrap();
        fs::write(folder.join("index.db"), "data").unwrap();
        fs::write(&this, "two").unwrap();
        let second = copy_of(&this, "2", &folder, "part-1").unwrap();
        assert_eq!(copy_of(&this, "2", &folder, "part-2").unwrap(), second);
        let second = second.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            names(&folder),
            ["index.db".to_owned(), second, "part-9".to_owned()]
        );
    }

    #[test]
    fn a_copy_whose_place_is_taken_by_a_folder_leaves_no_part() {
        let home = tempfile::tempdir().unwrap();
        let (this, folder) = (home.path().join("app"), home.path().join("core"));
        fs::write(&this, "one").unwrap();
        let place = format!("{COPY}1{}", env::consts::EXE_SUFFIX);
        fs::create_dir_all(folder.join(&place).join("inside")).unwrap();
        copy_of(&this, "1", &folder, "part-1").unwrap_err();
        assert_eq!(names(&folder), [place]);
    }

    /// Any other core than a preview's opens the last project by itself.
    // runs-here: It copies a file in a temp folder and says how a core would start. Nothing starts.
    #[test]
    fn a_core_carries_on_only_with_what_its_window_was_started_with() {
        let home = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(home.path()).unwrap();
        let this = home.path().join("app");
        fs::write(&this, "one").unwrap();
        for (launch, expected) in [(vec![], vec![]), (vec!["a"], vec!["a", CARRIES_ON])] {
            let launch = launch.into_iter().map(str::to_owned).collect();
            let core = CoreProgram::of(&this, &guard, launch).unwrap();
            assert_eq!(core.build, build_of(&this).unwrap());
            assert_eq!(fs::read_to_string(&core.program).unwrap(), "one");
            let is_copy = core.program.starts_with(guard.data_dir().join("core"));
            assert_eq!(is_copy, runs_from_copies());
            assert_eq!(core.copied_from.is_some(), is_copy);
            assert_eq!(core.that_carries_on().launch, expected);
        }
    }

    // runs-here: No program has this name in the new folder, so nothing starts.
    #[test]
    fn a_core_starts_in_a_data_folder_that_was_not_there() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("new").join("data");
        let core = CoreProgram {
            program: home.path().join("no-program"),
            copied_from: None,
            build: "1".to_owned(),
            launch: Vec::new(),
        };
        assert!(core.start(&data).is_err());
        assert!(data.is_dir());
    }

    /// Connects to a new core of the next build each time, as when another window is always first.
    async fn find(guard: &RunGuard, builds: &[&str]) -> (Result<String, ProgramError>, usize) {
        let asked = std::sync::atomic::AtomicUsize::new(0);
        let connect = || {
            let at = asked.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let build = builds[at].to_owned();
            async move {
                let claim = loop {
                    match kangentic_core_link::claim(guard, Role::Core) {
                        Ok(claim) => break claim,
                        // The one before is still ending.
                        Err(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                    }
                };
                let desk =
                    crate::DeskThread::start(guard, tokio::runtime::Handle::current()).unwrap();
                tokio::spawn(async move { crate::serve(claim, &desk, build).await });
                Ok(Window::connect(guard, Role::Core).await?)
            }
        };
        let found = match of_build("new", connect).await {
            Ok(window) => {
                let build = window.request(&AskBuild {}).await.unwrap();
                assert!(answers_as(guard, &build).await);
                assert!(!answers_as(guard, "another").await);
                ask_to_stop(&window).await.unwrap();
                Ok(build)
            }
            Err(error) => Err(error),
        };
        (found, asked.into_inner())
    }

    // runs-here: each core is a task of this test, and the only process is git, in a temp folder.
    #[tokio::test]
    async fn a_window_that_opens_ends_up_on_a_core_of_its_own_build() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let (found, asked) = find(&guard, &["new"]).await;
        assert_eq!((found.unwrap().as_str(), asked), ("new", 1));
        let (found, asked) = find(&guard, &["old", "old", "new"]).await;
        assert_eq!((found.unwrap().as_str(), asked), ("new", 3));
        let (found, _) = find(&guard, &["old"; 4]).await;
        assert!(matches!(found, Err(ProgramError::Core(_))), "{found:?}");
    }

    #[test]
    fn a_core_that_could_not_start_writes_down_why() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        write_failure(&guard, &ProgramError::Core("the disk is full".to_owned()));
        let written = fs::read_to_string(guard.data_dir().join(FAILURE)).unwrap();
        assert_eq!(written, "the disk is full");
    }

    /// The program of a core that cannot start, because no file has this name.
    fn no_program(folder: &Path, build: &str) -> CoreProgram {
        CoreProgram {
            program: folder.join("no-program"),
            copied_from: None,
            build: build.to_owned(),
            launch: Vec::new(),
        }
    }

    // runs-here: the core is a task of this test, no program has the name of the other one, and the only process is git.
    #[tokio::test]
    async fn a_window_takes_the_core_that_runs_and_starts_none_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let program = no_program(folder.path(), "new");
        let refused = find_core(&guard, &program, false).await;
        assert!(refused.is_err(), "there is none, and it cannot start");
        let claim = kangentic_core_link::claim(&guard, Role::Core).unwrap();
        let desk = crate::DeskThread::start(&guard, tokio::runtime::Handle::current()).unwrap();
        let core = tokio::spawn(async move { crate::serve(claim, &desk, "new".to_owned()).await });
        for replace in [true, false] {
            let window = find_core(&guard, &program, replace).await.unwrap();
            assert_eq!(window.request(&AskBuild {}).await.unwrap(), "new");
        }
        // Later on a window stays with the core of another build.
        let older = no_program(folder.path(), "old");
        assert!(find_core(&guard, &older, false).await.is_ok());
        assert!(stop_core(&guard).await.unwrap());
        core.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_folder_that_never_opens_does_not_hold_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let claim = kangentic_core_link::claim(&guard, Role::Core).unwrap();
        let mut services = kangentic_core_link::Services::new();
        services
            .answer(|_, OpenNamed { .. }| std::future::pending())
            .unwrap();
        let core = tokio::spawn(claim.serve(services, std::future::pending()));
        let window = Window::connect(&guard, Role::Core).await.unwrap();
        // From here on the clock goes on by itself once nothing else is to do.
        tokio::time::pause();
        let asked = tokio::time::Instant::now();
        open_project(&window, "a folder".to_owned()).await;
        assert!(asked.elapsed() >= OPENS_WITHIN);
        core.abort();
    }

    #[tokio::test]
    async fn a_core_that_refuses_to_stop_is_not_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let claim = kangentic_core_link::claim(&guard, Role::Core).unwrap();
        let services = kangentic_core_link::Services::new();
        let core = tokio::spawn(claim.serve(services, std::future::pending()));
        let window = Window::connect(&guard, Role::Core).await.unwrap();
        let refused = ask_to_stop(&window).await.unwrap_err();
        // That one is of a core that said yes and goes on.
        assert!(!matches!(refused, ProgramError::Core(_)), "{refused}");
        core.abort();
    }

    #[tokio::test]
    async fn there_is_nothing_to_stop_without_a_core() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        assert!(!stop_core(&guard).await.unwrap());
        assert!(!answers_as(&guard, "new").await);
    }
}
