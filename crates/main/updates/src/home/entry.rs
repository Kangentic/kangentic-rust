//! Starts the newest version in the home folder that works, from the package that is installed.
//!
//! Only the package can: Chromium shuts its pages in with a helper that is root's, and on a system that lets no program shut itself
//! in, a version in the home folder has none of its own. The package names its helper to what it starts.
//!
//! This code stays as it is in the installed package while newer versions come and go. So what it reads and writes, and how it
//! starts a version, is a promise to every later release. It opens no settings and no database, takes no lock and reports nothing.
//! When anything goes wrong, the package opens itself.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::base::base_of;
use super::record::{Base, DISCARD_NOTE, Record, RecordError, unpacked_versions};
use super::{HELPER, version_of};

/// How often the package looks for the window of what it started.
const LOOKS_EVERY: Duration = Duration::from_millis(100);

/// After this it stops waiting. The version goes on, and its start still counts as one without a window.
const WAITS_FOR: Duration = Duration::from_secs(120);

/// A version to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    /// The helper of the package, when the package manager made it one that Chromium can use.
    pub helper: Option<PathBuf>,
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Code(i32),
    /// A signal that other programs send to end one, as a logout does. It says nothing about the version.
    Asked,
    Signal(i32),
}

/// A version that was started.
pub trait Started {
    /// `None` as long as it runs.
    ///
    /// # Errors
    /// When the system cannot say.
    fn ended(&mut self) -> io::Result<Option<End>>;
}

/// The system, as the entry asks it.
pub trait EntrySystem {
    /// # Errors
    /// When it does not start.
    fn start(&self, start: &Start) -> io::Result<Box<dyn Started>>;

    /// Goes on as that program, and returns only when that fails.
    fn become_program(&self, start: &Start) -> io::Error;

    /// Whether the file is root's and runs as root.
    fn runs_as_root(&self, file: &Path) -> bool;

    fn sleep(&self, time: Duration);
}

/// What this start of the package does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// It opens the app itself.
    Opens,
    /// A version in the home folder is the app now.
    Ends,
}

/// How a start from the home folder went.
enum Went {
    Opened,
    /// The next version gets its turn.
    Crashed,
}

/// Whether this program is a package that has started versions from the home folder, or may. Every other one opens itself.
#[must_use]
pub fn is_base(program: &Path, root: &Path) -> bool {
    starting_base(program, root).is_some()
}

/// The package, when it is this program and somebody has updated into the home folder.
fn starting_base(program: &Path, root: &Path) -> Option<Base> {
    if version_of(program, root).is_some() || !root.exists() {
        return None;
    }
    base_of(program)
}

/// Opens the right version. `program` is this one, `root` has the versions, and `core` is the program of the core that runs, when
/// one does.
///
/// A core goes on with its agents after its window was closed. A window of another version would end it, so the app opens with the
/// version that runs, whatever the record says. Else the record decides.
pub fn open_newest(
    system: &dyn EntrySystem,
    program: &Path,
    root: &Path,
    core: Option<&Path>,
    arguments: &[OsString],
) -> Next {
    let base = starting_base(program, root);
    let Some((base, name)) = base.zip(program.file_name()) else {
        return Next::Opens;
    };
    let helper = program.parent().map(|folder| {
        let [inside, name] = HELPER;
        folder.join(inside).join(name)
    });
    let helper = helper.filter(|helper| system.runs_as_root(helper));
    let start = |program| Start {
        program,
        arguments: arguments.to_vec(),
        helper: helper.clone(),
    };
    match core.map(|core| of_core(core, program, root, name)) {
        Some(OfCore::ThisOne) => return Next::Opens,
        Some(OfCore::Version(program)) => {
            let error = system.become_program(&start(program));
            eprintln!("kangentic-app: the version that runs does not open: {error}");
        }
        Some(OfCore::Gone) | None => {}
    }
    loop {
        let version = match choose(root, &base) {
            Ok(Some(version)) => version,
            Ok(None) => return Next::Opens,
            Err(error) => {
                eprintln!("kangentic-app: the installed version opens: {error}");
                return Next::Opens;
            }
        };
        let program = root.join(&version).join(name);
        match run(system, root, &version, &start(program)) {
            Went::Opened => return Next::Ends,
            Went::Crashed => {}
        }
    }
}

enum OfCore {
    ThisOne,
    Version(PathBuf),
    /// Its program is no more, or is none of these.
    Gone,
}

fn of_core(core: &Path, program: &Path, root: &Path, name: &OsStr) -> OfCore {
    if core.parent() == program.parent() {
        return OfCore::ThisOne;
    }
    let program = version_of(core, root).map(|version| root.join(version).join(name));
    match program.filter(|program| program.is_file()) {
        Some(program) => OfCore::Version(program),
        None => OfCore::Gone,
    }
}

/// The version to start, whose start is on the disk then. `None` is the package itself.
fn choose(root: &Path, base: &Base) -> Result<Option<String>, RecordError> {
    let save = |record: &Record| record.save(root).map_err(RecordError::Unreadable);
    let mut record = match Record::load(root) {
        // It begins anew. One that cannot be read is never written over.
        Err(RecordError::Torn) => Record::default(),
        record => record?,
    };
    let note = root.join(DISCARD_NOTE);
    let is_discarded = note.exists();
    if is_discarded || !record.is_of(base) {
        record.forget_versions(base.clone());
        save(&record)?;
        if is_discarded {
            // After the record, so that one that was cut off is done again.
            std::fs::remove_file(note).map_err(RecordError::Unreadable)?;
        }
    }
    let Some(version) = record.choose(&unpacked_versions(root), &base.version) else {
        // The package opens, which ends this launch. The next one tries again what crashed.
        if record.forget_crashes() {
            save(&record)?;
        }
        return Ok(None);
    };
    let has_run = record.state(&version).is_some_and(|state| state.confirmed);
    // Before the start. A version that takes the computer down would be tried for ever.
    record.note_start(&version);
    match save(&record) {
        // The disk is full, say. The package may be many releases behind the databases of a version that has run here, so that one
        // starts all the same.
        Err(error) if has_run => {
            eprintln!("kangentic-app: a start is not written down: {error}");
        }
        saved => saved?,
    }
    Ok(Some(version))
}

/// Starts it, and waits until it has a window, ends or takes too long.
fn run(system: &dyn EntrySystem, root: &Path, version: &str, start: &Start) -> Went {
    let mut started = match system.start(start) {
        Ok(started) => started,
        Err(error) => {
            eprintln!("kangentic-app: version {version} does not start: {error}");
            return ended(root, version, true);
        }
    };
    let mut waited = Duration::ZERO;
    loop {
        match started.ended() {
            Ok(Some(End::Code(0) | End::Asked)) => return ended(root, version, false),
            Ok(Some(end)) => {
                eprintln!("kangentic-app: version {version} ended before its window: {end:?}");
                return ended(root, version, true);
            }
            Ok(None) => {}
            Err(error) => {
                // Nothing is known then, and the start counts as it stands.
                eprintln!("kangentic-app: nobody knows whether version {version} runs: {error}");
                return Went::Opened;
            }
        }
        // The version sets it to 0 when its window is there. After a start that was not written down it can be 0 already, and then
        // nothing waits.
        let state = Record::read(root).state(version);
        let has_window = state.is_some_and(|state| state.unconfirmed_starts == Some(0));
        if has_window || waited >= WAITS_FOR {
            return Went::Opened;
        }
        system.sleep(LOOKS_EVERY);
        waited += LOOKS_EVERY;
    }
}

/// Writes down that it ended before its window.
fn ended(root: &Path, version: &str, is_crash: bool) -> Went {
    let mut record = Record::read(root);
    // Without the version somebody forgot them all meanwhile, and there is nothing to say.
    if record.state(version).is_some() {
        if is_crash {
            record.note_crash(version);
        } else {
            record.note_ended(version);
        }
        if let Err(error) = record.save(root) {
            // Here it ends, or the same version would be started without an end.
            eprintln!("kangentic-app: how version {version} ended is not written down: {error}");
            return Went::Opened;
        }
    }
    if is_crash {
        Went::Crashed
    } else {
        Went::Opened
    }
}

#[cfg(target_os = "linux")]
pub use self::linux::ThisSystem;

#[cfg(target_os = "linux")]
mod linux {
    use std::os::unix::fs::MetadataExt as _;
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::process::{Child, Command};

    use kangentic_agent_common::shared::child_env::{
        SANDBOX_HELPER_ENV_KEY, is_own_sandbox_helper,
    };

    use super::*;

    /// This computer.
    #[derive(Debug, Clone, Copy, Default)]
    pub struct ThisSystem;

    impl Started for Child {
        fn ended(&mut self) -> io::Result<Option<End>> {
            let Some(status) = self.try_wait()? else {
                return Ok(None);
            };
            Ok(Some(match (status.code(), status.signal()) {
                (Some(code), _) => End::Code(code),
                (None, Some(libc::SIGTERM | libc::SIGINT | libc::SIGHUP)) => End::Asked,
                (None, signal) => End::Signal(signal.unwrap_or_default()),
            }))
        }
    }

    /// `named` is the helper that this program was started with.
    pub(super) fn command(start: &Start, named: &str) -> Command {
        let mut command = Command::new(&start.program);
        command.args(&start.arguments);
        if let Some(helper) = &start.helper {
            command.env(SANDBOX_HELPER_ENV_KEY, helper);
        } else if is_own_sandbox_helper(named) {
            command.env_remove(SANDBOX_HELPER_ENV_KEY);
        }
        command
    }

    fn named_helper() -> String {
        std::env::var(SANDBOX_HELPER_ENV_KEY).unwrap_or_default()
    }

    impl EntrySystem for ThisSystem {
        fn start(&self, start: &Start) -> io::Result<Box<dyn Started>> {
            let mut command = command(start, &named_helper());
            // SAFETY: `setsid` may be called between the fork and the start of the program, and touches no memory.
            unsafe {
                command.pre_exec(|| {
                    // It fails only for the leader of a group, which a new process never is. The version outlives the terminal
                    // that the package was started in.
                    libc::setsid();
                    Ok(())
                });
            }
            Ok(Box::new(command.spawn()?))
        }

        fn become_program(&self, start: &Start) -> io::Error {
            command(start, &named_helper()).exec()
        }

        fn runs_as_root(&self, file: &Path) -> bool {
            file.metadata()
                .is_ok_and(|about| about.uid() == 0 && about.mode() & 0o4001 == 0o4001)
        }

        fn sleep(&self, time: Duration) {
            std::thread::sleep(time);
        }
    }
}

#[cfg(test)]
mod tests;
