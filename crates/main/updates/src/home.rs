//! The versions of the app that lie unpacked in the user's home folder on Linux.
//!
//! An update goes there, because that needs no password, and the installed package starts the newest one. They lie side by side in
//! `<data home>/<command>/versions`, each in a folder that has the version for its name. The Electron app has its own in the same
//! place, and the package of this app takes them for versions of somebody else, which it forgets and deletes.
//!
//! - [`entry`] is how the package starts one, and `record` what this computer knows of each.
//! - [`base`] is what a package says of itself.
//! - [`current`] is the path that agents get, which outlives a version.
//! - [`install`] is what the app that runs does for them, and [`unpack`] how a new one gets there.

use std::path::{Path, PathBuf};

pub mod base;
pub mod current;
pub mod entry;
pub mod install;
mod record;
pub mod unpack;

/// The browser's folder and the helper in it that shuts pages in, from the folder of the program.
const HELPER: [&str; 2] = ["chromium", "chrome-sandbox"];

/// Where the versions of the app with this command lie. Links are followed, because a program that runs knows itself by the path
/// without any.
#[must_use]
pub fn versions_root(command: &str, variable: impl Fn(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    // The specification of the variable asks for a whole path.
    let named = variable("XDG_DATA_HOME").filter(|folder| folder.is_absolute());
    let home = || {
        let home = variable("HOME").filter(|folder| folder.is_absolute())?;
        Some(home.join(".local").join("share"))
    };
    let root = named.or_else(home)?.join(command).join("versions");
    Some(root.canonicalize().unwrap_or(root))
}

/// Whether a folder of this name holds a version: three numbers, and perhaps what a trial release has behind them.
fn is_version(name: &str) -> bool {
    let (numbers, trial) = name
        .split_once('-')
        .map_or((name, None), |(numbers, trial)| (numbers, Some(trial)));
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    let is_trial = |trial: &str| {
        let fits = |byte: u8| byte.is_ascii_alphanumeric() || b".-".contains(&byte);
        !trial.is_empty() && trial.bytes().all(fits)
    };
    numbers.split('.').count() == 3
        && numbers.split('.').all(is_number)
        && trial.is_none_or(is_trial)
}

/// The version that a program was started from. `None` for one that lies elsewhere, such as in the installed package.
fn version_of<'a>(program: &'a Path, root: &Path) -> Option<&'a str> {
    let inside = program.strip_prefix(root).ok()?;
    let folder = inside.iter().next()?.to_str()?;
    is_version(folder).then_some(folder)
}

/// The program to open the app with again, for a version in the home folder: the one of its package. That one chooses the version,
/// and it can be shut in where this one cannot. `None` for every other program, which opens itself.
#[must_use]
pub fn package_of(program: &Path, root: &Path) -> Option<PathBuf> {
    version_of(program, root)?;
    let package = PathBuf::from(record::Record::read(root).base?.program);
    // One that was removed cannot, and then this version opens itself.
    package.is_file().then_some(package)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn the_versions_lie_where_the_electron_app_puts_them() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().canonicalize().unwrap();
        let root = |named: Option<&str>| {
            let named = named.map(PathBuf::from);
            versions_root("app", |name| match name {
                "XDG_DATA_HOME" => named.clone(),
                _ => Some(home.clone()),
            })
        };
        let usual = home
            .join(".local")
            .join("share")
            .join("app")
            .join("versions");
        assert_eq!(root(None), Some(usual.clone()));
        // A part of a path depends on the folder that the app was started in.
        assert_eq!(root(Some("data")), Some(usual.clone()));
        let data = home.join("data");
        let named = data.join("app").join("versions");
        assert_eq!(root(data.to_str()), Some(named));
        assert_eq!(versions_root("app", |_| None), None);

        // A folder that is there is named as its programs name it.
        fs::create_dir_all(&usual).unwrap();
        let around = home.join("other").join("..").join(".local").join("share");
        fs::create_dir(home.join("other")).unwrap();
        assert_eq!(root(around.to_str()), Some(usual));
    }

    #[test]
    fn a_folder_is_a_version_by_its_name() {
        for name in ["0.77.0", "10.0.12", "1.0.0-beta.2", "1.0.0-a-b"] {
            assert!(is_version(name), "{name}");
        }
        for name in [
            "",
            "current",
            "1.0",
            "1.0.0.0",
            "1.0.",
            "1.0.x",
            "1.0.0-",
            "1.0.0-a b",
            "1.0.0-a/b",
            ".staging-1.0.0",
            "+1.0.0",
        ] {
            assert!(!is_version(name), "{name}");
        }
    }

    #[test]
    fn a_version_is_opened_again_by_its_package_as_long_as_there_is_one() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("versions");
        let package = folder.path().join("package").join("app");
        let version = root.join("1.1.0").join("app");
        fs::create_dir_all(package.parent().unwrap()).unwrap();
        fs::create_dir_all(&root).unwrap();
        fs::write(&package, "app").unwrap();
        assert_eq!(package_of(&version, &root), None, "nothing names a package");
        let record = serde_json::json!({
            "base": {
                "executable": package, "version": "1.0.0", "modifiedMs": 1,
                "packageType": "deb", "revision": 2,
            },
        });
        fs::write(root.join("state.json"), record.to_string()).unwrap();
        assert_eq!(package_of(&version, &root), Some(package.clone()));
        assert_eq!(package_of(&package, &root), None);
        fs::remove_file(&package).unwrap();
        assert_eq!(package_of(&version, &root), None);
    }

    #[test]
    fn a_program_names_the_version_it_was_started_from() {
        let root = Path::new("/data/app/versions");
        let of = |program| version_of(Path::new(program), root);
        assert_eq!(of("/data/app/versions/0.77.0/app"), Some("0.77.0"));
        let helper = "/data/app/versions/0.77.0/resources/helper (deleted)";
        assert_eq!(of(helper), Some("0.77.0"));
        for program in [
            "/opt/App/app",
            "/data/app/versions",
            "/data/app/versions/current/app",
            "/data/app/versions-2/0.77.0/app",
        ] {
            assert_eq!(of(program), None, "{program}");
        }
    }
}
