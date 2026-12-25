//! The package command: builds the installer of this system with Tauri's bundler, opens it, and compares what
//! is in it with the list in `shipped.rs`.
//!
//! It signs nothing, sends nothing and installs nothing.

mod libraries;

use std::collections::BTreeMap;
use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::left_out;
use crate::live::{self, cargo, finish, plain};
use crate::place::Place;
use crate::shipped::{self, HOOK_PROGRAM, NOTICES, Shipped, Source, VIEWER_FOLDER};

const TAURI_VERSION: &str = "2.13.1";

/// The profile of the root `Cargo.toml` for a package. Its first start is some 300 ms shorter than `release`'s.
const PROFILE: &str = "ship";

/// Makes the hook program carry Microsoft's C runtime, as `tauri-build` does for the app's own. An agent starts
/// it from a folder of its own, on computers that may not have that runtime.
const CARRY_RUNTIME: [&str; 11] = [
    "/NODEFAULTLIB:libvcruntimed.lib",
    "/NODEFAULTLIB:vcruntime.lib",
    "/NODEFAULTLIB:vcruntimed.lib",
    "/NODEFAULTLIB:libcmtd.lib",
    "/NODEFAULTLIB:msvcrt.lib",
    "/NODEFAULTLIB:msvcrtd.lib",
    "/NODEFAULTLIB:libucrt.lib",
    "/NODEFAULTLIB:libucrtd.lib",
    "/DEFAULTLIB:libcmt.lib",
    "/DEFAULTLIB:libvcruntime.lib",
    "/DEFAULTLIB:ucrt.lib",
];

/// Every file of a folder, with `/` between its parts, and what is in it.
type Contents = BTreeMap<String, [u8; 32]>;

/// `without_runtime`: build it although this computer has no C++ runtime that is new enough to ship.
pub fn run(place: &Place, without_runtime: bool) -> Result<ExitCode, AppError> {
    let checkout = place.checkout()?;
    let tools = Tools::find(place)?;
    let target = left_out::workspace(cargo(checkout))?.target;
    let list = shipped::list(OS, ARCH);
    // Whatever can be missing or wrong comes before the screens, which take minutes.
    for file in &list {
        if let Source::Npm(_) | Source::Checkout(_) = file.from {
            source_of(file, checkout, &target).map_err(AppError::io("cannot make the package"))?;
        }
    }
    finish(hook_program(checkout), "cargo")?;
    let made = made_folder(&target);
    empty_folder(&made)?;
    let mut viewer = cargo(checkout);
    viewer.args([
        "run",
        "-p",
        "kangentic-artifact-viewer",
        "--example",
        "build-page",
        "--",
    ]);
    viewer.arg(made.join(VIEWER_FOLDER));
    finish(viewer, "build-page")?;
    let mut notices = plain(Path::new("node"), checkout);
    notices
        .args(["scripts/port-licenses.mjs", "--notices"])
        .arg(made.join(NOTICES));
    finish(notices, "port-licenses")?;

    let files = target.join("package").join("files");
    empty_folder(&files)?;
    for file in &list {
        let to = files.join(&file.to);
        let copied = to.parent().map_or(Ok(()), fs::create_dir_all);
        copied
            .and_then(|()| fs::copy(source_of(file, checkout, &target)?, &to).map(drop))
            .map_err(AppError::io(format!("cannot copy {}", file.to)))?;
    }
    if cfg!(windows) {
        check_libraries(&files, without_runtime)?;
    }

    let expected = contents(&files).map_err(AppError::io("cannot read the files of the package"))?;
    let settings = target.join("package").join("tauri.json");
    fs::write(&settings, resources(&files, &expected).to_string())
        .map_err(AppError::io("cannot write the settings of the package"))?;

    live::build_screens(place, true)?;
    let bundles = target.join(PROFILE).join("bundle");
    empty_folder(&bundles)?;
    finish(tools.bundler(checkout, &settings), "tauri")?;
    let mut installers = Vec::new();
    find_installers(&bundles, &mut installers).map_err(AppError::io("cannot read the bundler's folder"))?;
    if installers.is_empty() {
        return Err(AppError::NotWhole("the bundler made no installer".to_owned()));
    }
    for installer in &installers {
        say_size("The installer", installer);
        if let Some(opener) = &tools.opener {
            let opened = target.join("package").join("opened");
            check_installer(opener, installer, &opened, &expected)?;
        } else {
            println!("Nothing here compared what is in it with the list: that is written for Windows only.");
        }
    }
    Ok(ExitCode::SUCCESS)
}

struct Tools {
    tauri: PathBuf,
    /// 7-Zip, which reads the installers of Windows.
    opener: Option<PathBuf>,
}

impl Tools {
    fn find(place: &Place) -> Result<Self, AppError> {
        let folder = &place.tools_dir;
        let tauri = folder.join("bin").join(format!("cargo-tauri{EXE_SUFFIX}"));
        if !tauri.is_file() {
            let how = format!(
                "Run: cargo install tauri-cli --version {TAURI_VERSION} --locked --root \"{}\"",
                folder.display()
            );
            return Err(AppError::NoTool { path: tauri, how });
        }
        let opener = cfg!(windows).then(|| {
            let programs = std::env::var_os("ProgramFiles").unwrap_or_default();
            Path::new(&programs).join("7-Zip").join("7z.exe")
        });
        if let Some(path) = opener.as_ref().filter(|path| !path.is_file()) {
            let how =
                "Install 7-Zip from https://www.7-zip.org, which opens the finished installer".to_owned();
            return Err(AppError::NoTool {
                path: path.clone(),
                how,
            });
        }
        Ok(Self { tauri, opener })
    }

    fn bundler(&self, checkout: &Path, settings: &Path) -> Command {
        let mut command = plain(&self.tauri, &checkout.join("crates").join("app"));
        command.args(["build", "--no-sign", "--ci", "--bundles"]);
        command.arg(match OS {
            "windows" => "nsis",
            "macos" => "dmg",
            _ => "deb,rpm",
        });
        command.arg("--config").arg(settings);
        command.args(["--", "--profile", PROFILE]);
        command.stdin(Stdio::null());
        command
    }
}

fn hook_program(checkout: &Path) -> Command {
    let mut command = cargo(checkout);
    command.args([
        "rustc",
        "--profile",
        PROFILE,
        "-p",
        "kangentic-agent-core",
        "--bin",
        HOOK_PROGRAM,
    ]);
    if cfg!(all(windows, target_env = "msvc")) {
        command.arg("--");
        for argument in CARRY_RUNTIME {
            command.args(["-C", &format!("link-arg={argument}")]);
        }
    }
    command
}

fn made_folder(target: &Path) -> PathBuf {
    target.join("package").join("made")
}

/// Where a file of the list is now, or why it is not there.
fn source_of(file: &Shipped, checkout: &Path, target: &Path) -> io::Result<PathBuf> {
    let found = match &file.from {
        Source::Built(name) => target.join(PROFILE).join(format!("{name}{EXE_SUFFIX}")),
        Source::Checkout(path) => checkout.join(path),
        Source::Made(path) => made_folder(target).join(path),
        // A worktree has none of its own, and stands inside the checkout that has.
        Source::Npm(path) => {
            let mut places = checkout
                .ancestors()
                .map(|above| above.join("node_modules").join(path));
            places.find(|place| place.is_file()).unwrap_or_else(|| {
                // Named in the error below.
                checkout.join("node_modules").join(path)
            })
        }
    };
    if found.is_file() {
        Ok(found)
    } else {
        let why = format!("{} is missing", found.display());
        Err(io::Error::new(io::ErrorKind::NotFound, why))
    }
}

/// The folders under `target` that only this command writes.
fn empty_folder(folder: &Path) -> Result<(), AppError> {
    let failed = || AppError::io(format!("cannot empty {}", folder.display()));
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(failed())?;
    }
    fs::create_dir_all(folder).map_err(failed())
}

/// Each folder with programs has what they ask for, or it is a part of Windows.
fn check_libraries(files: &Path, without_runtime: bool) -> Result<(), AppError> {
    let mut folders = vec![files.to_path_buf()];
    let failed = || AppError::io("cannot read the files of the package");
    for entry in fs::read_dir(files).map_err(failed())? {
        let path = entry.map_err(failed())?.path();
        if path.is_dir() {
            folders.push(path);
        }
    }
    for folder in folders {
        if !without_runtime {
            libraries::add_runtime(&folder)?;
        }
        tell_missing(&folder)?;
    }
    Ok(())
}

/// Refuses a folder whose programs ask for a library that nobody has, and says when only the runtime is missing.
fn tell_missing(folder: &Path) -> Result<(), AppError> {
    let missing = libraries::missing_in(folder)?;
    if !missing.others.is_empty() {
        return Err(AppError::NotWhole(missing.others.join(", ")));
    }
    if !missing.runtime.is_empty() {
        let names: Vec<&str> = missing.runtime.iter().map(String::as_str).collect();
        println!(
            "NOT FOR OTHER COMPUTERS: {} needs {} of Microsoft's C++ runtime {}.{}, and the package has none.",
            folder.display(),
            names.join(", "),
            missing.at_least.0,
            missing.at_least.1
        );
    }
    Ok(())
}

/// What the bundler reads on top of `tauri.conf.json`. It is never a file of the crate: `tauri-build` copies each
/// file it names whenever the crate is compiled.
fn resources(files: &Path, contents: &Contents) -> Value {
    let places = contents.keys().map(|place| {
        let from = files.join(place).to_string_lossy().replace('\\', "/");
        (from, Value::String(place.clone()))
    });
    json!({ "bundle": { "resources": places.collect::<serde_json::Map<_, _>>() } })
}

fn contents(folder: &Path) -> io::Result<Contents> {
    let mut found = Contents::new();
    read_into(folder, "", &mut found)?;
    Ok(found)
}

fn read_into(folder: &Path, above: &str, found: &mut Contents) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let place = format!("{above}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            read_into(&entry.path(), &format!("{place}/"), found)?;
        } else {
            found.insert(place, Sha256::digest(fs::read(entry.path())?).into());
        }
    }
    Ok(())
}

fn find_installers(folder: &Path, found: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let ending = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if path.is_file() && ["exe", "dmg", "deb", "rpm"].contains(&ending.as_str()) {
            found.push(path);
        } else if path.is_dir() {
            // The bundler leaves the unpacked app beside the installer on macOS and Linux.
            find_installers(&path, found)?;
        }
    }
    Ok(())
}

fn check_installer(
    opener: &Path,
    installer: &Path,
    opened: &Path,
    expected: &Contents,
) -> Result<(), AppError> {
    empty_folder(opened)?;
    let mut open = Command::new(opener);
    open.args(["x", "-y", "-bso0", "-bsp0"]);
    open.arg(format!("-o{}", opened.display())).arg(installer);
    open.stdin(Stdio::null());
    finish(open, "7-Zip")?;
    let found = contents(opened).map_err(AppError::io("cannot read the opened installer"))?;
    let faults = differences(expected, &found);
    if !faults.is_empty() {
        return Err(AppError::NotWhole(faults.join(", ")));
    }
    // The app's own program is made by the bundler, so nothing before this has looked at what it asks for.
    tell_missing(opened)?;
    println!(
        "It has all {} files of the list, unchanged, and the program. Opened, it is at {}",
        expected.len(),
        opened.display()
    );
    Ok(())
}

/// What an installer has beside the files of the list.
fn is_the_installers(place: &str) -> bool {
    place.starts_with("$PLUGINSDIR/") || place == "uninstall.exe" || place == "kangentic-app.exe"
}

fn differences(expected: &Contents, found: &Contents) -> Vec<String> {
    let mut faults = Vec::new();
    for (place, content) in expected {
        match found.get(place) {
            None => faults.push(format!("{place} is not in it")),
            Some(other) if other != content => faults.push(format!("{place} is another file")),
            Some(_) => {}
        }
    }
    if !found.contains_key("kangentic-app.exe") {
        faults.push("the program is not in it".to_owned());
    }
    let strangers = found
        .keys()
        .filter(|place| !expected.contains_key(*place) && !is_the_installers(place));
    faults.extend(strangers.map(|place| format!("{place} is not in the list")));
    faults
}

fn say_size(what: &str, file: &Path) {
    let size = fs::metadata(file).map_or(0, |about| about.len());
    println!("{what}: {} ({size} bytes)", file.display());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(names: &[(&str, u8)]) -> Contents {
        let files = names
            .iter()
            .map(|(name, content)| ((*name).to_owned(), [*content; 32]));
        files.collect()
    }

    #[test]
    fn an_installer_has_each_file_as_it_is_and_no_other() {
        let expected = files(&[("agent-hook.exe", 1), ("search/onnxruntime.dll", 2)]);
        let own = [
            ("kangentic-app.exe", 8),
            ("uninstall.exe", 9),
            ("$PLUGINSDIR/System.dll", 7),
        ];
        let mut found = expected.clone();
        found.extend(files(&own));
        assert_eq!(differences(&expected, &found), [""; 0]);

        let found = files(&[("agent-hook.exe", 5), ("notes.txt", 1)]);
        assert_eq!(
            differences(&expected, &found),
            [
                "agent-hook.exe is another file",
                "search/onnxruntime.dll is not in it",
                "the program is not in it",
                "notes.txt is not in the list",
            ]
        );
    }

    #[test]
    fn the_bundler_puts_each_file_where_the_list_says() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir_all(folder.path().join("search")).unwrap();
        fs::write(folder.path().join("search").join("one.dll"), "1").unwrap();
        let found = contents(folder.path()).unwrap();
        let settings = resources(folder.path(), &found);
        let places = settings["bundle"]["resources"].as_object().unwrap();
        let (from, to) = places.iter().next().unwrap();
        assert!(
            from.ends_with("/search/one.dll") && !from.contains('\\'),
            "{from}"
        );
        assert_eq!(to, "search/one.dll");
        assert_eq!(places.len(), 1);
    }

    #[test]
    fn a_file_that_is_not_there_is_named() {
        let folder = tempfile::tempdir().unwrap();
        let file = Shipped {
            from: Source::Npm("no-such-package/one.dll".to_owned()),
            to: "one.dll".to_owned(),
        };
        let refused = source_of(&file, folder.path(), folder.path()).unwrap_err();
        assert!(refused.to_string().contains("one.dll is missing"), "{refused}");
    }
}
