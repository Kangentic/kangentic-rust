//! Catches a crash that is no panic, and has another program write the dump.
//!
//! [`Catcher`] costs one thread that sleeps. When the system says that this program crashed, the thread that crashed stores where its
//! registers are, wakes the sleeping one and waits. It allocates nothing and starts nothing, because its stack may be full and
//! its memory broken. The other thread starts the helper, which is this same app with the word [`HELPER`]. The helper reads the
//! crashed program from outside, builds a clean dump (`dump.rs`) and puts it in the spool. The core sends it.
//!
//! What no program can catch in itself: `abort` of Rust on Windows, which is also how Rust ends when there is no memory left, and an end from
//! outside. Whoever started the program sees its exit code, and reports that.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use crash_handler::{CrashEventResult, CrashHandler, make_crash_event};
use thiserror::Error;

use crate::dump::{DumpError, without_user_data};
use crate::record::{Build, Kind, ProgramName, Record};
use crate::spool::Spool;

#[cfg_attr(target_os = "linux", path = "native/linux.rs")]
#[cfg_attr(target_os = "macos", path = "native/macos.rs")]
#[cfg_attr(windows, path = "native/windows.rs")]
mod system;
#[cfg(not(target_os = "macos"))]
mod waiting;

/// The word the app starts its helper with.
pub const HELPER: &str = "crash-helper";

/// A program that crashed waits no longer than this for its dump.
const DUMP_WITHIN: Duration = Duration::from_secs(10);
/// Stands for a build with no commit, because an argument cannot be missing in the middle.
const NO_COMMIT: &str = "-";

/// Why crashes are not caught, or no dump was made.
#[derive(Debug, Error)]
pub enum CatcherError {
    #[error("the system lets this program hear no crash: {0}")]
    Handler(#[from] crash_handler::Error),
    #[error("{0}")]
    Io(#[from] io::Error),
    #[error("the arguments of the helper are not complete")]
    Arguments,
    #[error("the program that crashed could not be read: {0}")]
    Unreadable(String),
    #[error("no clean dump could be made: {0}")]
    Dump(#[from] DumpError),
}

/// Who is asked for the dump, and what it is told.
struct Helper {
    program: PathBuf,
    told: Vec<OsString>,
}

impl Helper {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.told)
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command
    }
}

/// Catches crashes as long as it lives. A program keeps it to its end.
pub struct Catcher {
    _handler: CrashHandler,
}

impl Catcher {
    /// `helper` is the program to start with [`HELPER`] and what follows it. Mostly it is this one.
    ///
    /// # Errors
    /// When the system refuses the handler or the thread. The program goes on without.
    pub fn start(
        helper: PathBuf,
        program: ProgramName,
        build: &Build,
        spool: &Spool,
    ) -> Result<Self, CatcherError> {
        let told = [
            HELPER.into(),
            program.name().into(),
            build.version.clone().into(),
            build
                .commit
                .clone()
                .unwrap_or_else(|| NO_COMMIT.to_owned())
                .into(),
            spool.folder().into(),
            std::process::id().to_string().into(),
        ];
        let helper = Helper {
            program: helper,
            told: told.into(),
        };
        let on_crash = system::prepare(helper)?;
        // SAFETY: what it calls keeps to the rules of a program that crashed: it stores numbers, wakes a thread and
        // sleeps. On macOS it runs on the thread of the handler, which did not crash.
        let event = unsafe {
            make_crash_event(move |context| CrashEventResult::Handled(on_crash(context)))
        };
        Ok(Self {
            _handler: CrashHandler::attach(event)?,
        })
    }
}

/// What the helper was told about the program that crashed.
struct Crashed {
    program: ProgramName,
    build: Build,
    spool: Spool,
    process_id: u32,
}

impl Crashed {
    fn read(arguments: &mut impl Iterator<Item = OsString>) -> Option<Self> {
        let program = ProgramName::named(arguments.next()?.to_str()?)?;
        let version = arguments.next()?.into_string().ok()?;
        let commit = arguments
            .next()?
            .into_string()
            .ok()
            .filter(|commit| commit != NO_COMMIT);
        let spool = Spool::at(PathBuf::from(arguments.next()?));
        let process_id = number(arguments)?;
        Some(Self {
            program,
            build: Build { version, commit },
            spool,
            process_id,
        })
    }
}

fn number<T: std::str::FromStr>(arguments: &mut impl Iterator<Item = OsString>) -> Option<T> {
    arguments.next()?.to_str()?.parse().ok()
}

/// What the helper got from the program that crashed.
struct Raw {
    code: i64,
    /// Or why there is none.
    dump: Result<Vec<u8>, CatcherError>,
    /// Lets the program go on to its end.
    let_go: Box<dyn FnOnce()>,
}

/// The program was started as the helper. `arguments` are those after [`HELPER`].
///
/// # Errors
/// When there was no dump to make. The crash itself is written down all the same.
pub fn become_helper(mut arguments: impl Iterator<Item = OsString>) -> Result<(), CatcherError> {
    let crashed = Crashed::read(&mut arguments).ok_or(CatcherError::Arguments)?;
    let Crashed {
        program,
        build,
        spool,
        process_id,
    } = &crashed;
    let raw = system::read_crashed(&crashed, &mut arguments)?;
    // From here on the crashed program is not needed any more, and the user waits for its end.
    (raw.let_go)();
    // Rust ends a program that cannot go on after a panic with this one, and the panic has a record already.
    if system::is_abort(raw.code) && spool.ended_by_panic(*process_id) {
        return Ok(());
    }
    let clean = raw
        .dump
        .and_then(|raw| Ok(without_user_data(&raw, &build.version)?));
    let clean = if spool.takes_a_dump() {
        clean.map(Some)
    } else {
        Ok(None)
    };
    let kind = Kind::Native {
        code: raw.code,
        has_dump: matches!(clean, Ok(Some(_))),
    };
    let mut record = Record::new(*program, build.clone(), kind);
    record.process_id = *process_id;
    match clean {
        Ok(Some(dump)) => spool.keep_with_dump(&record, &dump)?,
        Ok(None) => spool.keep(&record)?,
        Err(error) => {
            spool.keep(&record)?;
            return Err(error);
        }
    }
    Ok(())
}
