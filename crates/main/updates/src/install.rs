//! Hands a checked package over to the system.
//!
//! Windows and macOS replace the app once it has ended, and start it again. On Linux the package manager replaces it while it
//! runs, and the app starts itself again afterwards.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::download::CheckedFile;
use crate::fault::Fault;

mod linux;
mod mac;
mod windows;

pub use self::linux::LinuxPackage;

/// How a program ended that was waited for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ended {
    /// None when a signal ended it.
    pub code: Option<i32>,
    pub output: String,
    pub errors: String,
}

/// Why nobody can say who signed a program.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoSigner {
    #[error("it has no valid signature ({0:#010x})")]
    Invalid(u32),
    #[error("its signature names nobody")]
    Nameless,
}

/// The programs and the files of this computer, as far as an install needs them.
pub trait Programs: Send + Sync {
    /// Runs a program to its end. `name` is looked for in the folders of the system.
    ///
    /// # Errors
    /// When it does not start.
    fn run(&self, name: &str, arguments: &[String]) -> io::Result<Ended>;

    /// Runs a program that speaks English, and ends it after the time. What it prints as output is dropped.
    ///
    /// # Errors
    /// When it does not start, and with `TimedOut` when it was ended.
    fn run_within(&self, name: &str, arguments: &[String], limit: Duration) -> io::Result<Ended>;

    /// The bytes that this user can still write where the folder lies. `None` when the system cannot say.
    fn free_space(&self, folder: &Path) -> Option<u64>;

    /// The version of the C library of this Linux, such as `2.35`. `None` when it is another library, and on another system.
    fn glibc(&self) -> Option<String>;

    /// Whether the user may start the program.
    fn can_start(&self, program: &Path) -> bool;

    /// Starts a program that goes on when the app ends, and answers its process.
    ///
    /// # Errors
    /// When it does not start.
    fn start(&self, program: &Path, arguments: &[String]) -> io::Result<u32>;

    fn is_running(&self, process: u32) -> bool;

    /// Whether Windows refuses to open the file for writing, as it does for a program that runs.
    fn is_held(&self, file: &Path) -> bool;

    /// Whether the system finds a program by this name.
    fn has(&self, name: &str) -> bool;

    /// Who signed a program of Windows, when the signature is valid and Windows trusts it.
    ///
    /// # Errors
    /// When nobody did.
    fn signer_of(&self, program: &Path) -> Result<String, NoSigner>;

    fn can_write(&self, folder: &Path) -> bool;

    fn is_read_only(&self, place: &Path) -> bool;

    /// The number of the user of Unix.
    fn user(&self) -> u32;

    fn variable(&self, name: &str) -> Option<String>;

    /// The programs that run on this computer, as far as this user may know them.
    ///
    /// # Errors
    /// When the system cannot say. Nobody may take that for none.
    fn running_programs(&self) -> io::Result<Vec<PathBuf>>;
}

/// How this system takes an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Installer {
    /// The program that runs, whose signer the update has to have.
    Windows { program: PathBuf },
    /// The folder of the app that runs, and one to unpack in.
    Mac { app: PathBuf, unpacks_in: PathBuf },
    /// `title` is what a prompt for the password says.
    Linux {
        package: LinuxPackage,
        title: String,
    },
}

/// A package that can be installed at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared(PathBuf);

/// What the app does once an install has begun, or is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    /// It ends, so that the installer can go on. That one starts the new version.
    Ends,
    /// The new version is there. The app starts itself again.
    StartsAgain,
}

impl Installer {
    /// How the names of its packages end.
    #[must_use]
    pub const fn ending(&self) -> &'static str {
        match self {
            Self::Windows { .. } => "exe",
            Self::Mac { .. } => "zip",
            Self::Linux { package, .. } => package.ending(),
        }
    }

    /// Whether the package is unpacked after it was downloaded, which macOS tells by itself.
    #[must_use]
    pub const fn unpacks(&self) -> bool {
        matches!(self, Self::Mac { .. })
    }

    /// Checks who signed it, and unpacks it where the system takes no package. It can take a while.
    ///
    /// # Errors
    /// When somebody else signed it, or it does not fit on the disk.
    pub fn prepare(&self, programs: &dyn Programs, file: &CheckedFile) -> Result<Prepared, Fault> {
        match self {
            Self::Windows { program } => windows::prepare(programs, program, file),
            Self::Mac { app, unpacks_in } => mac::prepare(programs, app, unpacks_in, file),
            Self::Linux { .. } => Ok(Prepared(file.path().to_owned())),
        }
    }

    /// Starts the installer of Windows with its window on the screen. It opens the new version at its end.
    ///
    /// # Errors
    /// When it does not start, or this system has no installer.
    pub fn install_in_sight(
        &self,
        programs: &dyn Programs,
        Prepared(prepared): &Prepared,
    ) -> Result<u32, Fault> {
        match self {
            Self::Windows { .. } => windows::install_in_sight(programs, prepared),
            _ => Err(Fault::new("No update is installed at a start here")),
        }
    }

    /// Installs it. On Linux it returns when that is done, and elsewhere once the installer waits for the app to end.
    /// `starts_again` is false when the user has closed the app.
    ///
    /// # Errors
    /// When the installer does not start, or the user gives no password.
    pub fn install(
        &self,
        programs: &dyn Programs,
        Prepared(prepared): &Prepared,
        starts_again: bool,
    ) -> Result<After, Fault> {
        match self {
            Self::Windows { .. } => {
                windows::install(programs, prepared, starts_again).map(|()| After::Ends)
            }
            Self::Mac { app, .. } => {
                mac::install(programs, app, prepared, starts_again).map(|()| After::Ends)
            }
            Self::Linux { package, title } => {
                linux::install(programs, *package, title, prepared).map(|()| After::StartsAgain)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    //! Programs that only note what they were asked.

    use std::collections::{HashMap, HashSet};
    use std::sync::Mutex;

    use super::*;

    /// The process of each program that starts.
    pub const INSTALLER: u32 = 4242;

    type Leaves = Box<dyn Fn(&str, &[String]) + Send + Sync>;

    #[derive(Default)]
    pub struct FakePrograms {
        /// How a program ends, by its name. All others end well.
        pub ends: HashMap<&'static str, Ended>,
        /// How any program ends that gets this word.
        pub ends_for: Option<(&'static str, Ended)>,
        /// Whether the system finds none of the programs it is told to run.
        pub misses: bool,
        /// Whether the system starts nothing that goes on by itself.
        pub starts_nothing: bool,
        pub is_running: bool,
        pub is_held: bool,
        pub has: HashSet<&'static str>,
        pub signers: HashMap<PathBuf, String>,
        pub read_only: bool,
        pub locked: bool,
        /// One place that somebody else owns, when not all are.
        pub locked_place: Option<PathBuf>,
        pub user: u32,
        pub variables: HashMap<&'static str, &'static str>,
        /// What a program that ran leaves behind.
        pub leaves: Option<Leaves>,
        pub asked: Mutex<Vec<String>>,
        /// What runs on this computer.
        pub running: Mutex<Vec<PathBuf>>,
        pub free: Option<u64>,
        pub glibc: Option<&'static str>,
        /// A program that never ends by itself.
        pub hangs: Option<&'static str>,
    }

    impl FakePrograms {
        pub fn asked(&self) -> Vec<String> {
            std::mem::take(&mut *self.asked.lock().unwrap())
        }

        fn note(&self, name: &str, arguments: &[String]) {
            let line = format!("{name}|{}", arguments.join("|"));
            self.asked.lock().unwrap().push(line);
        }
    }

    impl Programs for FakePrograms {
        fn run(&self, name: &str, arguments: &[String]) -> io::Result<Ended> {
            self.note(name, arguments);
            if self.misses {
                return Err(io::ErrorKind::NotFound.into());
            }
            if let Some(leaves) = &self.leaves {
                leaves(name, arguments);
            }
            if let Some((word, ended)) = &self.ends_for
                && arguments.iter().any(|argument| argument == word)
            {
                return Ok(ended.clone());
            }
            let well = Ended {
                code: Some(0),
                ..Ended::default()
            };
            Ok(self.ends.get(name).cloned().unwrap_or(well))
        }

        fn run_within(&self, name: &str, arguments: &[String], _: Duration) -> io::Result<Ended> {
            let ended = self.run(name, arguments)?;
            if self.hangs == Some(name) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            Ok(ended)
        }

        fn free_space(&self, _: &Path) -> Option<u64> {
            self.free
        }

        fn glibc(&self) -> Option<String> {
            self.glibc.map(str::to_owned)
        }

        fn can_start(&self, program: &Path) -> bool {
            program.is_file()
        }

        fn start(&self, program: &Path, arguments: &[String]) -> io::Result<u32> {
            self.note(&format!("start {}", program.display()), arguments);
            if self.starts_nothing {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            Ok(INSTALLER)
        }

        fn is_running(&self, process: u32) -> bool {
            process == INSTALLER && self.is_running
        }

        fn is_held(&self, _: &Path) -> bool {
            self.is_held
        }

        fn has(&self, name: &str) -> bool {
            self.has.contains(name)
        }

        fn signer_of(&self, program: &Path) -> Result<String, NoSigner> {
            let signer = self.signers.get(program).cloned();
            signer.ok_or(NoSigner::Invalid(0x800B_0100))
        }

        fn can_write(&self, place: &Path) -> bool {
            !self.locked && self.locked_place.as_deref() != Some(place)
        }

        fn is_read_only(&self, _place: &Path) -> bool {
            self.read_only
        }

        fn user(&self) -> u32 {
            self.user
        }

        fn variable(&self, name: &str) -> Option<String> {
            self.variables.get(name).map(|value| (*value).to_owned())
        }

        fn running_programs(&self) -> io::Result<Vec<PathBuf>> {
            Ok(self.running.lock().unwrap().clone())
        }
    }
}
