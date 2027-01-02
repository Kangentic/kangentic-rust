//! Where the app keeps its things. Every checkout has a data folder of its own, so several
//! tasks can run the app at once.

use std::env;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

use kangentic_run_guard::RunGuard;
pub use kangentic_run_guard::plain_path;
use sha2::{Digest, Sha256};

use crate::ProgramError;

/// Beside the daily app's folder and never in it. `kangentic-run-guard` checks that.
const PORT_FOLDER: &str = "kangentic-port";

/// How the name of a preview's data folder ends.
pub const PREVIEW_ENDING: &str = "-preview";

/// Names another data folder. `scripts/port-bench.mjs` sets it, and a window sets it for its core.
/// `kangentic-run-guard` checks that folder like any other.
pub const DATA_DIR: &str = "KANGENTIC_DATA_DIR";

/// The program that the core of a debug build is a copy of. The core and what it starts look beside that one for the
/// files of the app, because nothing stands beside the copy.
pub const COPIED_FROM: &str = "KANGENTIC_COPIED_FROM";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The checkout the program was built in, also for the copy that a core or a preview runs from. `None` for a
    /// program that was installed.
    pub checkout: Option<PathBuf>,
    pub data_dir: PathBuf,
    /// `dx` and Tailwind, one copy for every checkout.
    pub tools_dir: PathBuf,
}

impl Place {
    /// `flag` is what the start itself names. The variable goes before it.
    pub fn find(flag: Option<&str>) -> Result<Self, ProgramError> {
        Ok(Self::of_checkout()?.with(named_data_dir(), flag))
    }

    fn with(mut self, variable: Option<PathBuf>, flag: Option<&str>) -> Self {
        if let Some(named) = variable.or_else(|| flag.map(PathBuf::from)) {
            // The core runs in another folder than the window that starts it.
            self.data_dir = std::path::absolute(&named).unwrap_or(named);
        }
        self
    }

    /// With the folders of the checkout, whatever data folder is named. An app hands that name down to the shells in its
    /// terminals, and a preview that starts there is not that app's.
    pub fn of_checkout() -> Result<Self, ProgramError> {
        let program =
            original_program().map_err(ProgramError::io("cannot tell where this program is"))?;
        let home = data_home(|name| env::var_os(name))?;
        Ok(Self::of(checkout_around(&program), &home))
    }

    /// The data folder of a preview of this checkout, beside the checkout's own. There is one, so there is one preview.
    pub fn preview_data_dir(&self) -> PathBuf {
        let mut name = self.data_dir.file_name().unwrap_or_default().to_owned();
        name.push(PREVIEW_ENDING);
        self.data_dir.with_file_name(name)
    }

    /// Of an installed app. `data_home` is where this system keeps such folders.
    pub fn of_installed(data_home: &Path) -> Self {
        Self::of(None, data_home)
    }

    fn of(checkout: Option<PathBuf>, data_home: &Path) -> Self {
        let port = data_home.join(PORT_FOLDER);
        let folder = checkout.as_deref().map_or("app".to_owned(), folder_name);
        Self {
            data_dir: port.join(folder),
            tools_dir: port.join("tools"),
            checkout,
        }
    }

    pub fn checkout(&self) -> Result<&Path, ProgramError> {
        self.checkout.as_deref().ok_or(ProgramError::NoCheckout)
    }
}

/// The data folder somebody asked for.
pub fn named_data_dir() -> Option<PathBuf> {
    env::var_os(DATA_DIR)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Whether somebody asked for this data folder. The core cannot tell by the variable, because a window always sets it.
pub fn is_named(data_dir: &Path) -> bool {
    let program = original_program().ok();
    let home = data_home(|name| env::var_os(name)).ok();
    let own = program
        .zip(home)
        .map(|(program, home)| Place::of(checkout_around(&program), &home));
    own.is_none_or(|own| own.data_dir != data_dir)
}

/// A folder of this app's own in the data folder. The guard followed every link above it. One below could
/// still lead to the daily app's files, so it is refused. A junction on Windows counts as one.
pub fn folder_in(guard: &RunGuard, name: &str) -> io::Result<PathBuf> {
    let folder = guard.data_dir().join(name);
    let about = folder.symlink_metadata();
    if about.is_ok_and(|about| about.file_type().is_symlink()) {
        let why = format!(
            "{} is a link, and the port follows none there",
            folder.display()
        );
        return Err(io::Error::other(why));
    }
    Ok(folder)
}

/// The folder a program may keep data in that no other computer needs.
fn data_home(variable: impl Fn(&str) -> Option<OsString>) -> Result<PathBuf, ProgramError> {
    let folder = |name: &str| {
        variable(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let (found, variable) = if cfg!(windows) {
        (folder("LOCALAPPDATA"), "LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        let home = folder("HOME").map(|home| home.join("Library").join("Application Support"));
        (home, "HOME")
    } else {
        let home = || folder("HOME").map(|home| home.join(".local").join("share"));
        (folder("XDG_DATA_HOME").or_else(home), "HOME")
    };
    found.ok_or(ProgramError::NoDataHome { variable })
}

/// A release never runs from a copy.
pub fn runs_from_copies() -> bool {
    cfg!(debug_assertions)
}

/// This program, or the one it is a copy of. A program in a checkout is no copy: it can run in a terminal of a core,
/// which hands its environment down.
pub fn original_program() -> std::io::Result<PathBuf> {
    let program = as_installed(
        env::current_exe()?,
        cfg!(target_os = "linux"),
        Path::is_file,
    );
    let named = env::var_os(COPIED_FROM).filter(|value| !value.is_empty());
    Ok(match named {
        Some(named) if runs_from_copies() && checkout_around(&program).is_none() => {
            PathBuf::from(named)
        }
        _ => program,
    })
}

/// Linux names a program whose file was replaced while it runs by its old path and this ending. The new one has that path.
fn as_installed(program: PathBuf, is_linux: bool, is_file: impl Fn(&Path) -> bool) -> PathBuf {
    let plain = program
        .to_str()
        .and_then(|name| name.strip_suffix(" (deleted)"));
    match plain.map(Path::new) {
        Some(plain) if is_linux && is_file(plain) => plain.to_owned(),
        _ => program,
    }
}

/// The checkout that the program at `program` was built in.
pub fn checkout_around(program: &Path) -> Option<PathBuf> {
    checkout_of(program, Path::is_file)
}

/// The closest folder above the program that holds this crate.
fn checkout_of(program: &Path, is_file: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let holds_app = |folder: &&Path| is_file(&folder.join("crates").join("app").join("Cargo.toml"));
    program
        .ancestors()
        .skip(1)
        .find(holds_app)
        .map(Path::to_path_buf)
}

/// The project whose worktree this checkout is.
pub fn project_of(worktree: &Path) -> Option<PathBuf> {
    let worktrees = worktree.parent()?;
    let kangentic = worktrees.parent()?;
    let is = |folder: &Path, name: &str| folder.file_name().is_some_and(|found| found == name);
    (is(worktrees, "worktrees") && is(kangentic, ".kangentic"))
        .then(|| kangentic.parent().map(Path::to_owned))?
}

/// Two of these are equal when they name one file. Windows gives one path in more than one case.
pub fn comparable(path: &Path) -> PathBuf {
    let path = plain_path(path);
    if cfg!(windows) {
        PathBuf::from(path.to_string_lossy().to_lowercase())
    } else {
        path
    }
}

/// A number that is the folder's own.
pub fn number_of(folder: &Path) -> [u8; 16] {
    let digest = Sha256::digest(folder.to_string_lossy().as_bytes());
    std::array::from_fn(|index| digest[index])
}

/// The checkout's own name, which a person can read, and a part that tells two of them apart.
fn folder_name(checkout: &Path) -> String {
    let path = checkout.to_string_lossy();
    // Windows and macOS give the same folder in more than one case.
    let path = if cfg!(any(windows, target_os = "macos")) {
        path.to_lowercase()
    } else {
        path.into_owned()
    };
    let digest = Sha256::digest(path.as_bytes());
    let mark: String = digest
        .iter()
        .take(4)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let name = checkout.file_name().unwrap_or_default().to_string_lossy();
    format!("{name}-{mark}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        PathBuf::from(if cfg!(windows) { r"C:\work" } else { "/work" })
    }

    #[test]
    fn a_program_that_was_replaced_while_it_runs_is_the_new_one() {
        let gone = PathBuf::from("/usr/lib/App/app (deleted)");
        let new = Path::new("/usr/lib/App/app");
        assert_eq!(as_installed(gone.clone(), true, |file| file == new), new);
        assert_eq!(as_installed(gone.clone(), true, |_| false), gone);
        assert_eq!(as_installed(gone.clone(), false, |_| true), gone);
        assert_eq!(as_installed(new.to_owned(), true, |_| true), new);
    }

    #[test]
    fn two_checkouts_with_one_name_keep_their_data_apart() {
        let home = root().join("data");
        let first = Place::of(Some(root().join("one").join("2")), &home);
        let second = Place::of(Some(root().join("two").join("2")), &home);
        assert_ne!(first.data_dir, second.data_dir);
        assert_eq!(first.tools_dir, second.tools_dir);
        assert_eq!(first, Place::of(first.checkout.clone(), &home));
    }

    #[test]
    fn this_program_finds_its_own_checkout_and_the_folder_that_was_named() {
        let here = Place::of_checkout().unwrap();
        let checkout = here.checkout().unwrap();
        let this_file = Path::new("crates/main/program/src/place.rs");
        assert!(checkout.join(this_file).is_file(), "{checkout:?}");
        // The variable goes before the flag, also when whoever runs the tests has set it.
        let named = named_data_dir().unwrap_or_else(|| PathBuf::from("flag"));
        let found = Place::find(Some("flag")).unwrap();
        assert_eq!(found.data_dir, std::path::absolute(named).unwrap());
        assert_eq!(found.checkout, here.checkout);
    }

    #[test]
    fn a_program_outside_a_checkout_has_one_folder() {
        let place = Place::of(None, &root());
        assert!(place.data_dir.ends_with("kangentic-port/app"));
        assert!(matches!(place.checkout(), Err(ProgramError::NoCheckout)));
    }

    #[test]
    fn the_variable_goes_before_the_flag_of_the_start() {
        let own = Place::of(None, &root());
        let folder = |variable: Option<&str>, flag| {
            let place = own.clone().with(variable.map(PathBuf::from), flag);
            assert_eq!(place.tools_dir, own.tools_dir);
            place.data_dir
        };
        assert_eq!(folder(None, None), own.data_dir);
        // Named from here, because the core reads the name in another folder.
        let from_here = |name: &str| env::current_dir().unwrap().join(name);
        assert_eq!(folder(None, Some("flag")), from_here("flag"));
        assert_eq!(
            folder(Some("variable"), Some("flag")),
            from_here("variable")
        );
        let whole = from_here("whole").display().to_string();
        assert_eq!(folder(Some(&whole), None), PathBuf::from(&whole));
    }

    #[test]
    fn a_preview_keeps_its_data_beside_the_checkouts_own() {
        let place = Place::of(Some(root().join("one").join("2")), &root());
        let preview = place.preview_data_dir();
        assert_ne!(preview, place.data_dir);
        assert_eq!(preview.parent(), place.data_dir.parent());
        let name = preview.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("2-") && name.ends_with("-preview"),
            "{name}"
        );
    }

    #[test]
    fn finds_the_innermost_checkout() {
        let outer = root().join("repo");
        let inner = outer.join(".kangentic").join("worktrees").join("2");
        let holds = |folder: &Path| folder.join("crates").join("app").join("Cargo.toml");
        let files = [holds(&outer), holds(&inner)];
        let found = |program: PathBuf| {
            checkout_of(&program, |file| files.iter().any(|known| known == file))
        };
        assert_eq!(
            found(inner.join("target").join("debug").join("app")),
            Some(inner)
        );
        assert_eq!(
            found(outer.join("target").join("debug").join("app")),
            Some(outer)
        );
        assert_eq!(found(root().join("elsewhere").join("app")), None);
    }

    #[test]
    fn a_worktree_belongs_to_a_project() {
        let project = Path::new("repo");
        let worktree = project.join(".kangentic").join("worktrees").join("7");
        assert_eq!(project_of(&worktree).as_deref(), Some(project));
        assert_eq!(project_of(project), None);
        assert_eq!(project_of(&project.join("worktrees").join("7")), None);
    }

    /// Makes what a person can make on this system without being an administrator.
    fn link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        junction::create(target, link).unwrap();
    }

    #[test]
    fn a_folder_that_is_a_link_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let (data, elsewhere) = (folder.path().join("data"), folder.path().join("elsewhere"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&elsewhere).unwrap();
        let guard = RunGuard::new(&data).unwrap();
        assert!(
            folder_in(&guard, "core").is_ok(),
            "one that is not there yet"
        );
        link(&elsewhere, &data.join("core"));
        assert!(folder_in(&guard, "core").is_err());
    }

    #[test]
    fn says_which_variable_is_missing() {
        let refused = data_home(|_| Some(OsString::new()));
        assert!(
            matches!(refused, Err(ProgramError::NoDataHome { .. })),
            "{refused:?}"
        );
    }
}
