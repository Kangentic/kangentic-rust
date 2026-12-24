//! Finding the core, starting it and asking it to stop. Nothing here ends a process.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use kangentic_core_link::{LinkError, Role, Window, find_or_start, start_detached};
use kangentic_run_guard::RunGuard;

use crate::error::AppError;
use crate::messages::{AskBuild, StopCore};
use crate::place::DATA_DIR;

/// How long a core may take to answer after it was started, and to end after it was asked to.
const PATIENCE: Duration = Duration::from_secs(15);

/// Why the last core that could not start did not. It has no terminal to say it in.
const FAILURE: &str = "core-failure.txt";

/// The program a window starts its core with.
#[derive(Debug, Clone)]
pub struct CoreProgram {
    program: PathBuf,
    build: String,
}

impl CoreProgram {
    /// This program. A debug build runs from a copy in the data folder, because Windows does not let `cargo`
    /// replace a program that runs, and the core outlives every window.
    pub fn of_this_program(guard: &RunGuard) -> io::Result<Self> {
        let this = env::current_exe()?;
        let build = build_of(&this)?;
        if !cfg!(debug_assertions) {
            return Ok(Self { program: this, build });
        }
        let folder = guard.data_dir().join("core");
        let name = format!("kangentic-app-{build}{}", env::consts::EXE_SUFFIX);
        let program = folder.join(name);
        if !program.is_file() {
            fs::create_dir_all(&folder)?;
            forget_other_builds(&folder);
            // Under another name first, so a copy that was cut short is never taken for a whole one.
            let part = folder.join(format!("part-{}", std::process::id()));
            fs::copy(&this, &part)?;
            fs::rename(&part, &program)?;
        }
        Ok(Self { program, build })
    }

    fn start(&self, data_dir: &Path) -> io::Result<()> {
        let mut command = Command::new(&self.program);
        command.args(["core", &self.build]);
        command.current_dir(data_dir);
        // The copy is in no checkout, so it cannot find the folder by itself.
        command.env(DATA_DIR, data_dir);
        start_detached(&mut command)?;
        Ok(())
    }
}

/// Tells two builds apart: the program's size and when it was written.
fn build_of(program: &Path) -> io::Result<String> {
    let about = fs::metadata(program)?;
    let written = about.modified()?.duration_since(UNIX_EPOCH);
    let written = written.map_err(io::Error::other)?.as_millis();
    Ok(format!("{:x}-{written:x}", about.len()))
}

/// Takes away the copies of earlier builds. One that still runs stays, and goes the next time.
fn forget_other_builds(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let _ = fs::remove_file(entry.path());
    }
}

/// Connects to the core, and starts one when there is none.
///
/// With `replace`, a core of another build is asked to stop first. Only a window that opens does that: later on
/// the core may be the one another window of a newer build has started.
pub async fn find_core(guard: &RunGuard, core: &CoreProgram, replace: bool) -> Result<Window, AppError> {
    let window = connect(guard, core).await?;
    if !replace || window.request(&AskBuild {}).await.ok().as_ref() == Some(&core.build) {
        return Ok(window);
    }
    ask_to_stop(&window).await?;
    drop(window);
    connect(guard, core).await
}

async fn connect(guard: &RunGuard, core: &CoreProgram) -> Result<Window, AppError> {
    let failure = guard.data_dir().join(FAILURE);
    let start = {
        let (core, data_dir, failure) = (core.clone(), guard.data_dir().to_owned(), failure.clone());
        move || {
            // What an earlier core wrote there says nothing about this one.
            let _ = fs::remove_file(failure);
            core.start(&data_dir)
        }
    };
    match find_or_start(guard, Role::Core, PATIENCE, start).await {
        Err(error @ LinkError::NotRunning { .. }) => Err(match fs::read_to_string(&failure) {
            Ok(why) => AppError::Core(why),
            Err(_) => error.into(),
        }),
        found => Ok(found?),
    }
}

/// Asks the core of this data folder to stop, and says whether there was one.
pub async fn stop_core(guard: &RunGuard) -> Result<bool, AppError> {
    match Window::connect(guard, Role::Core).await {
        Err(LinkError::NotRunning { .. }) => Ok(false),
        window => {
            ask_to_stop(&window?).await?;
            Ok(true)
        }
    }
}

async fn ask_to_stop(window: &Window) -> Result<(), AppError> {
    match window.request(&StopCore {}).await {
        // It can be gone before its answer is here.
        Ok(()) | Err(LinkError::ConnectionLost) => {}
        Err(error) => return Err(error.into()),
    }
    tokio::time::timeout(PATIENCE, window.lost())
        .await
        .map_err(|_| AppError::Core("the core was asked to stop and still runs".to_owned()))
}

/// For the window that waits for this core.
pub fn write_failure(guard: &RunGuard, error: &AppError) {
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

    #[tokio::test]
    async fn there_is_nothing_to_stop_without_a_core() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        assert!(!stop_core(&guard).await.unwrap());
    }
}
