//! Copies of the programs that go on while an update replaces the app. Windows replaces no file of a program that runs, and
//! the installer ends whatever runs from the app's folder. So there the terminal host and the hooks of the agents run from the
//! data folder. The other systems let a program go on whose file is gone.
//!
//! Each version has a folder for its host, because the one of an earlier version can still run. The hooks have one place for
//! all versions, because agents keep it in files.

use std::env::consts::EXE_SUFFIX;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{fs, io};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::hooks::copy_program_to;
use kangentic_run_guard::{RunGuard, plain_path};

use super::home_install::folder_for_agents;
use super::start::build_of;
use crate::place::{folder_in, original_program, runs_from_copies};
use crate::shipped::{CONSOLE_FOLDER, HOOK_PROGRAM};

/// The uninstaller removes both, see `installer/one-click.nsh`.
pub const HOSTS: &str = "terminal-host";
pub const HOOKS: &str = "agent-hooks";

static HERE: OnceLock<Copies> = OnceLock::new();
/// The hook program that this run names to its agents. Only a copy that was there when the core started.
static HOOK: OnceLock<PathBuf> = OnceLock::new();

/// Once in a program, before a part of the core names the hook program to an agent. Copies nothing.
pub fn find(guard: &RunGuard) {
    // A debug build runs from a copy anyway, and nobody installs it.
    if !cfg!(windows) || runs_from_copies() {
        return;
    }
    let copies = match original_program().and_then(|program| Copies::of(guard, &program)) {
        Ok(copies) => copies,
        Err(error) => {
            tracing::warn!("[update] agents end with this version: {error}");
            return;
        }
    };
    let hook = copies.hook();
    if hook.is_file() {
        // A second one would be the same.
        let _ = HOOK.set(hook);
    }
    // As above.
    let _ = HERE.set(copies);
}

/// Makes what is missing, which is once for each version. The services wait for it, and the host is one of them.
pub async fn make() {
    let Some(copies) = HERE.get() else {
        return;
    };
    match tokio::task::spawn_blocking(|| copies.make()).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!("[update] the host has no copy of its own: {error}"),
        Err(error) => tracing::warn!("[update] the host has no copy of its own: {error}"),
    }
}

/// The program that the hooks of the agents run.
pub fn hook_program() -> io::Result<PathBuf> {
    match HOOK.get() {
        Some(hook) => Ok(hook.clone()),
        None => Ok(folder_for_agents()?.join(format!("{HOOK_PROGRAM}{EXE_SUFFIX}"))),
    }
}

/// The program to start the host from, when it has a copy.
pub fn host_program() -> Option<PathBuf> {
    let host = HERE.get()?.host();
    host.is_file().then_some(host)
}

/// Whether [`make`] still has to copy the program of the host. Nothing may start one before.
pub fn host_is_made_first() -> bool {
    HERE.get().is_some_and(|copies| !copies.host().is_file())
}

/// Whether the hooks of this run's agents go on while the app is replaced.
pub fn hooks_stay() -> bool {
    !cfg!(windows) || HOOK.get().is_some()
}

struct Copies {
    /// The program of the app.
    program: PathBuf,
    /// Tells this version from the others.
    build: String,
    hosts: PathBuf,
    hooks: PathBuf,
}

impl Copies {
    fn of(guard: &RunGuard, program: &Path) -> io::Result<Self> {
        Ok(Self {
            program: program.to_owned(),
            build: build_of(program)?,
            // An agent hands the hook to a shell, and no shell knows `\\?\`.
            hosts: plain_path(&folder_in(guard, HOSTS)?),
            hooks: plain_path(&folder_in(guard, HOOKS)?),
        })
    }

    fn name(&self) -> &OsStr {
        self.program.file_name().unwrap_or_default()
    }

    fn host(&self) -> PathBuf {
        self.hosts.join(&self.build).join(self.name())
    }

    fn hook(&self) -> PathBuf {
        self.hooks.join(format!("{HOOK_PROGRAM}{EXE_SUFFIX}"))
    }

    fn beside(&self) -> &Path {
        self.program.parent().unwrap_or(Path::new(""))
    }

    fn make(&self) -> io::Result<()> {
        self.forget_other_hosts();
        // First, because the host may not fit on the disk.
        let shipped = self.beside().join(format!("{HOOK_PROGRAM}{EXE_SUFFIX}"));
        put(&shipped, &self.hook())?;
        if self.host().is_file() {
            return Ok(());
        }
        let console = self.hosts.join(&self.build).join(CONSOLE_FOLDER);
        for file in fs::read_dir(self.beside().join(CONSOLE_FOLDER))? {
            let file = file?;
            put(&file.path(), &console.join(file.file_name()))?;
        }
        // The last one, so that a folder with the program is whole.
        put(&self.program, &self.host())
    }

    /// Takes away the hosts of other versions. One that still runs stays, and goes at a later start.
    fn forget_other_hosts(&self) {
        for entry in fs::read_dir(&self.hosts).into_iter().flatten().flatten() {
            if entry.file_name() == *self.build {
                continue;
            }
            let folder = entry.path();
            // Windows removes no program that runs, and without its program nothing else in the folder is used.
            let is_used = fs::remove_file(folder.join(self.name()))
                .is_err_and(|error| error.kind() != io::ErrorKind::NotFound);
            if !is_used {
                // What stays only takes room until the next start.
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

fn put(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (from.to_string_lossy(), to.to_string_lossy());
    copy_program_to(&SystemFiles, Platform::current(), &from, &to)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed app, and the data folder of its user.
    struct Installed {
        app: tempfile::TempDir,
        data: tempfile::TempDir,
    }

    impl Installed {
        fn new() -> Self {
            let app = tempfile::tempdir().unwrap();
            fs::create_dir(app.path().join(CONSOLE_FOLDER)).unwrap();
            let installed = Self {
                app,
                data: tempfile::tempdir().unwrap(),
            };
            installed.install("first");
            installed
        }

        /// A version whose files all hold this text.
        fn install(&self, version: &str) {
            let hook = format!("{HOOK_PROGRAM}{EXE_SUFFIX}");
            for file in ["app.exe", &hook, "conpty/console.dll", "other.txt"] {
                fs::write(self.app.path().join(file), version).unwrap();
            }
        }

        fn copies(&self) -> Copies {
            let guard = RunGuard::new(self.data.path()).unwrap();
            Copies::of(&guard, &self.app.path().join("app.exe")).unwrap()
        }

        fn versions(&self) -> usize {
            fs::read_dir(self.data.path().join(HOSTS)).unwrap().count()
        }
    }

    fn text(file: &Path) -> String {
        fs::read_to_string(file).unwrap()
    }

    #[test]
    fn a_version_has_its_host_with_the_console_and_the_hooks_outside_of_the_app() {
        let installed = Installed::new();
        let copies = installed.copies();
        assert!(!copies.host().is_file());
        copies.make().unwrap();
        let data = plain_path(&installed.data.path().canonicalize().unwrap());
        for copy in [copies.host(), copies.hook()] {
            assert!(copy.starts_with(&data), "{}", copy.display());
        }
        let console = copies.host().with_file_name(CONSOLE_FOLDER);
        for file in [copies.host(), console.join("console.dll"), copies.hook()] {
            assert_eq!(text(&file), "first", "{}", file.display());
        }
        // Nothing of it is made again.
        fs::write(copies.host(), "made once").unwrap();
        installed.copies().make().unwrap();
        assert_eq!(text(&copies.host()), "made once");
    }

    #[test]
    fn a_new_version_replaces_the_hooks_at_their_place_and_the_host_that_ended() {
        let installed = Installed::new();
        let first = installed.copies();
        first.make().unwrap();
        installed.install("the second one");
        let second = installed.copies();
        second.make().unwrap();
        assert_eq!(first.hook(), second.hook());
        assert_eq!(text(&second.hook()), "the second one");
        assert_ne!(first.host(), second.host());
        assert_eq!(text(&second.host()), "the second one");
        assert_eq!(installed.versions(), 1);
    }

    /// The agents of the earlier version work in it.
    #[cfg(windows)]
    #[test]
    fn a_host_that_still_runs_keeps_all_its_files() {
        use std::os::windows::fs::OpenOptionsExt as _;

        let installed = Installed::new();
        let first = installed.copies();
        first.make().unwrap();
        // As Windows holds a program that runs: nobody may remove it.
        let runs = fs::File::options()
            .read(true)
            .share_mode(1)
            .open(first.host())
            .unwrap();
        installed.install("the second one");
        installed.copies().make().unwrap();
        assert_eq!(installed.versions(), 2);
        let console = first.host().with_file_name(CONSOLE_FOLDER);
        assert_eq!(text(&console.join("console.dll")), "first");
        drop(runs);
        installed.copies().make().unwrap();
        assert_eq!(installed.versions(), 1);
    }

    /// Then the host runs from the app's folder, and an update ends it.
    #[test]
    fn a_copy_that_was_cut_short_is_no_host() {
        let installed = Installed::new();
        fs::remove_dir_all(installed.app.path().join(CONSOLE_FOLDER)).unwrap();
        let copies = installed.copies();
        assert!(copies.make().is_err());
        assert!(!copies.host().is_file());
    }
}
