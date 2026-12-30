//! What each program of the app writes down when it fails. The core sends it (`core/reports.rs`), and nobody else does.
//!
//! Without an address in the build, or with a switch off, nothing here exists: no hook, no thread, no file.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::OnceLock;
use std::thread;

use kangentic_core_link::Ending;
use kangentic_crash_reports::{
    Build, Catcher, HELPER, Hook, ProgramName, Spool, Switches, become_helper, is_crash,
};
#[cfg(any(windows, own_browser))]
use kangentic_crash_reports::{Kind, Record};
use kangentic_run_guard::{RunGuard, TestBox};

use crate::command::Command;
use crate::core::facts;
use crate::dev::IS_DEV;

mod on_purpose;

/// What hears the failures of this program, until its end.
struct Heard {
    hook: Hook,
    spool: Spool,
    _catcher: Option<Catcher>,
}

static HEARD: OnceLock<Heard> = OnceLock::new();

/// The address in the build, or that of a stand-in where one may be named.
pub fn address() -> Option<String> {
    kangentic_crash_reports::address(|| IS_DEV || TestBox::here().is_ok())
}

pub fn this_build() -> Build {
    Build::of_this_program()
}

/// Where the programs write their failures down. None when nothing is reported.
pub fn spool(guard: &RunGuard) -> Option<Spool> {
    let switches = Switches::of_this_process(address().is_some(), facts().is_packaged);
    let spool = switches.spool(guard.data_dir())?;
    is_own_folder(guard, spool.folder()).then_some(spool)
}

/// The folder can be a link that somebody made, and then it is not the one that the guard has looked at.
fn is_own_folder(guard: &RunGuard, folder: &Path) -> bool {
    let name = folder.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| crate::place::folder_in(guard, name).is_ok_and(|own| own == folder))
}

/// Forgets what an earlier run wrote down, once reports are turned off.
pub fn forget(guard: &RunGuard) {
    let spool = Spool::in_data_folder(guard.data_dir());
    if is_own_folder(guard, spool.folder()) {
        spool.forget_all();
    }
}

/// The name of the program that this command makes, when it is a part of the app that users have.
pub const fn program_of(command: &Command) -> Option<ProgramName> {
    match command {
        Command::Open { .. } | Command::Empty | Command::PreviewWindow(_) => {
            Some(ProgramName::Window)
        }
        Command::WaitingWindow { .. } => Some(ProgramName::WaitingWindow),
        Command::Core { .. } => Some(ProgramName::Core),
        Command::Terminals => Some(ProgramName::Terminals),
        Command::SearchWorker => Some(ProgramName::SearchWorker),
        Command::EmbedWorker => Some(ProgramName::EmbedWorker),
        Command::DictationWorker => Some(ProgramName::DictationWorker),
        Command::Live { .. }
        | Command::Preview(_)
        | Command::PreviewServer { .. }
        | Command::PreviewSweep
        | Command::Screens(_)
        | Command::Package { .. }
        | Command::Clean { .. }
        | Command::Stop => None,
    }
}

/// Hears each panic and each crash of this program from now on.
pub fn hear(program: ProgramName, guard: &RunGuard) {
    let Some(spool) = spool(guard) else {
        return;
    };
    let build = this_build();
    let hook = Hook::install(program, build.clone(), spool.clone());
    let catcher = env::current_exe()
        .map_err(Into::into)
        .and_then(|own| Catcher::start(own, program, &build, &spool));
    if let Err(error) = &catcher {
        // Nothing of the log is there yet. Panics are heard all the same.
        eprintln!("kangentic-app: no crash of this program will be written down: {error}");
    }
    let heard = Heard {
        hook,
        spool,
        _catcher: catcher.ok(),
    };
    // A program calls this once.
    let _ = HEARD.set(heard);
    if IS_DEV && !kangentic_crash_reports::has_address() {
        on_purpose::listen(program, guard);
    }
}

/// Whether this program writes its failures down, and so whether they are reported.
pub fn are_heard() -> bool {
    HEARD.get().is_some()
}

/// The browser that draws every window has ended with this code, and the window's program ends with it.
#[cfg(any(windows, own_browser))]
pub fn browser_ended(code: i32) {
    let Some(heard) = HEARD.get() else {
        return;
    };
    let kind = Kind::Exit { code: code.into() };
    let mut record = Record::new(ProgramName::Window, this_build(), kind);
    // The report names it as the part of the program that ended.
    record.thread = Some("browser".to_owned());
    if let Err(error) = heard.spool.keep(&record) {
        eprintln!("kangentic-app: the end of the browser was not written down: {error}");
    }
}

/// Another program of the app ended by itself with this code. When it could not write down why, this does.
pub fn program_ended(program: ProgramName, process_id: Option<u32>, code: i64) {
    let Some(heard) = HEARD.get() else {
        return;
    };
    let kept = heard
        .spool
        .keep_end(program, process_id, this_build(), code);
    if let Err(error) = kept {
        eprintln!("kangentic-app: the end of a program was not written down: {error}");
    }
}

/// Waits for the end of a program that nobody else waits for. Only on Windows can one end in a way it cannot tell of.
pub fn watch(program: ProgramName, process_id: u32, ending: Ending) {
    /// The thread only waits.
    const STACK: usize = 128 * 1024;

    if !cfg!(windows) || !are_heard() {
        return;
    }
    let watching = thread::Builder::new()
        .name("watch-program".to_owned())
        .stack_size(STACK)
        .spawn(move || {
            if let Some(code) = ending.code().filter(|code| is_crash(*code)) {
                program_ended(program, Some(process_id), code);
            }
        });
    if let Err(error) = watching {
        eprintln!("kangentic-app: the end of a program will not be written down: {error}");
    }
}

/// The panic that this thread has just had ends the program.
pub fn panic_ends_this_program() {
    if let Some(heard) = HEARD.get() {
        // Without a record there is nothing to note it on.
        let _ = heard.spool.ended_by_panic(std::process::id());
    }
}

/// `told` is called after each panic of this program that was written down.
pub fn when_written(told: impl Fn() + Send + Sync + 'static) {
    if let Some(heard) = HEARD.get() {
        heard.hook.tell(told);
    }
}

/// The program ends. How often its panics came again is written down.
pub fn end() {
    if let Some(heard) = HEARD.get() {
        heard.hook.end();
    }
}

/// Some when this program was started to look at one that crashed. It writes only into the data folder that the guard lets
/// the app have.
pub fn helped() -> Option<ExitCode> {
    /// The program, its version and its commit come before the folder.
    const FOLDER_AT: usize = 3;

    let mut arguments = env::args_os().skip(1);
    if arguments.next()? != HELPER {
        return None;
    }
    let arguments: Vec<OsString> = arguments.collect();
    let folder = arguments.get(FOLDER_AT).map(PathBuf::from);
    let is_let_in = folder.is_some_and(|folder| {
        let guard = folder.parent().map(RunGuard::new);
        guard.is_some_and(|guard| guard.is_ok_and(|guard| is_own_folder(&guard, &folder)))
    });
    if !is_let_in {
        eprintln!("kangentic-app: this is no folder for the record of a crash");
        return Some(ExitCode::FAILURE);
    }
    Some(match become_helper(arguments.into_iter()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("kangentic-app: {error}");
            ExitCode::FAILURE
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_in_the_data_folder_is_no_place_for_a_record() {
        let folder = tempfile::tempdir().unwrap();
        let (data, elsewhere) = (folder.path().join("data"), folder.path().join("elsewhere"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        let guard = RunGuard::new(&data).unwrap();
        let spool = Spool::in_data_folder(guard.data_dir());
        assert!(is_own_folder(&guard, spool.folder()));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&elsewhere, spool.folder()).unwrap();
        #[cfg(windows)]
        junction::create(&elsewhere, spool.folder()).unwrap();
        assert!(!is_own_folder(&guard, spool.folder()));
    }
}
