//! macOS: the package is the app itself, packed. It is unpacked and checked while the app runs. A script that goes on when
//! the app has ended then puts it in the place of the old one.

use std::fs;
use std::path::{Path, PathBuf};

use kangentic_startup::updater::quote_shell_path;

use super::{Ended, Prepared, Programs};
use crate::download::CheckedFile;
use crate::fault::Fault;

/// Waits for the app to end, swaps the two and opens the new one. When the swap fails the old app is back in its place.
///
/// Its arguments are the new app, the old one, the user who opens it, or nothing, and whether it runs as root.
const SWAP: &str = include_str!("swap.sh");

/// Tells the script's words from its arguments, and has the name of the script in the list of processes.
const SCRIPT_NAME: &str = "swap";

pub(super) fn prepare(
    programs: &dyn Programs,
    app: &Path,
    unpacks_in: &Path,
    file: &CheckedFile,
) -> Result<Prepared, Fault> {
    if programs.is_read_only(app) {
        let message = "Cannot update while running on a read-only volume. The application is on a read-only volume.";
        return Err(Fault::new(message));
    }
    let failed = |error| Fault::of_system("Cannot unpack the update", &error);
    if unpacks_in.exists() {
        fs::remove_dir_all(unpacks_in).map_err(failed)?;
    }
    fs::create_dir_all(unpacks_in).map_err(failed)?;
    let words = ["-x", "-k"].map(str::to_owned).into_iter();
    let words: Vec<_> = words.chain([text(file.path()), text(unpacks_in)]).collect();
    let unpacked = ended_by(programs, "/usr/bin/ditto", &words)?;
    if unpacked.code != Some(0) {
        return Err(Fault::new(format!(
            "Cannot unpack the update: {}",
            last_words(&unpacked.errors)
        )));
    }
    let new = only_app(unpacks_in).map_err(failed)?;
    let new =
        new.ok_or_else(|| Fault::new("Cannot unpack the update: it has not one app in it"))?;
    check_signer(programs, app, &new)?;
    Ok(Prepared(new))
}

/// The update has to meet what the running app says of itself: its ID, and who signed it.
fn check_signer(programs: &dyn Programs, app: &Path, new: &Path) -> Result<(), Fault> {
    let refused = |why: &str| {
        let message = format!("Code signature of the update did not pass validation: {why}");
        Fault::coded("ERR_UPDATER_INVALID_SIGNATURE", message)
    };
    let words = ["-d", "-r-"].map(str::to_owned).into_iter();
    let words: Vec<_> = words.chain([text(app)]).collect();
    let own = ended_by(programs, "/usr/bin/codesign", &words)?;
    let own = own
        .output
        .lines()
        .find_map(|line| line.trim_start_matches("# ").strip_prefix("designated => "))
        .map(str::to_owned)
        .filter(|_| own.code == Some(0))
        .ok_or_else(|| refused("Could not get code signature for running application"))?;
    let words = ["--verify", "--deep", "--strict"].map(str::to_owned);
    let words = words.into_iter().chain([format!("-R={own}"), text(new)]);
    let checked = ended_by(programs, "/usr/bin/codesign", &words.collect::<Vec<_>>())?;
    if checked.code == Some(0) {
        Ok(())
    } else {
        Err(refused(last_words(&checked.errors)))
    }
}

pub(super) fn install(
    programs: &dyn Programs,
    app: &Path,
    new: &Path,
    starts_again: bool,
) -> Result<(), Fault> {
    let folder = app.parent().unwrap_or(Path::new("/"));
    let is_ours = programs.can_write(folder) && programs.can_write(app);
    let opens_for = if starts_again {
        programs.user().to_string()
    } else {
        String::new()
    };
    let words = |is_root: &str| -> Vec<String> {
        let fixed = ["-c", SWAP, SCRIPT_NAME].map(str::to_owned).into_iter();
        fixed
            .chain([text(new), text(app), opens_for.clone(), is_root.to_owned()])
            .collect()
    };
    if is_ours {
        return programs
            .start(Path::new("/bin/sh"), &words(""))
            .map_err(|error| Fault::of_system("Cannot start the install", &error));
    }
    if !starts_again {
        // Nobody is there to give a password. The next start still has the download.
        return Err(Fault::new(
            "The operation couldn't be completed. (OSStatus error -60006.)",
        ));
    }
    // The script goes on by itself, so this returns as soon as the password is there.
    let quoted: Vec<_> = words("root")
        .iter()
        .map(|word| quote_shell_path(word))
        .collect();
    let command = format!("/bin/sh {} > /dev/null 2>&1 &", quoted.join(" "));
    let asks = [
        "-e",
        "on run argv",
        "-e",
        "do shell script (item 1 of argv) with administrator privileges",
        "-e",
        "end run",
        &command,
    ];
    let asked = ended_by(programs, "/usr/bin/osascript", &asks.map(str::to_owned))?;
    match asked.code {
        Some(0) => Ok(()),
        _ if asked.errors.contains("-128") => Err(Fault::new(
            "The operation couldn't be completed. (OSStatus error -60006.)",
        )),
        _ => Err(Fault::new(
            "The operation couldn't be completed. (OSStatus error -60005.)",
        )),
    }
}

fn ended_by(programs: &dyn Programs, name: &str, words: &[String]) -> Result<Ended, Fault> {
    programs
        .run(name, words)
        .map_err(|error| Fault::of_system(&format!("Cannot start {name}"), &error))
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// What a program says at last, without the path it says it of.
fn last_words(errors: &str) -> &str {
    let line = errors.trim().lines().last().unwrap_or_default();
    line.rsplit(": ").next().unwrap_or_default()
}

fn only_app(folder: &Path) -> std::io::Result<Option<PathBuf>> {
    let mut apps = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        // A link would lead the check to one app and the swap to another.
        let is_folder = entry.file_type()?.is_dir();
        if is_folder
            && entry
                .path()
                .extension()
                .is_some_and(|ending| ending == "app")
        {
            apps.push(entry.path());
        }
    }
    Ok(apps.pop().filter(|_| apps.is_empty()))
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakePrograms;
    use super::super::{After, Installer};
    use super::*;

    const APP: &str = "/Applications/App.app";
    const OWN: &str = "identifier \"com.example.app\" and anchor apple generic";

    fn ended(code: i32, output: &str, errors: &str) -> Ended {
        Ended {
            code: Some(code),
            output: output.to_owned(),
            errors: errors.to_owned(),
        }
    }

    /// `ditto` leaves these folders where it was told to unpack.
    fn unpacks(names: &'static [&str]) -> FakePrograms {
        FakePrograms {
            leaves: Some(Box::new(move |name, words| {
                if name == "/usr/bin/ditto" {
                    for one in names {
                        fs::create_dir(Path::new(&words[3]).join(one)).unwrap();
                    }
                }
            })),
            user: 501,
            ..FakePrograms::default()
        }
    }

    fn prepared(programs: &FakePrograms) -> (tempfile::TempDir, Result<Prepared, Fault>) {
        let folder = tempfile::tempdir().unwrap();
        let into = folder.path().join("unpacked");
        // What an earlier try left.
        fs::create_dir_all(into.join("Old.app")).unwrap();
        let file = CheckedFile::of_test(Path::new("/pending/App.zip"));
        let ready = prepare(programs, Path::new(APP), &into, &file);
        (folder, ready)
    }

    #[test]
    fn an_update_that_somebody_else_signed_is_refused() {
        let designated = format!("# designated => {OWN}\n");
        let own = ended(0, &designated, "Executable=/Applications/App.app/a");
        let programs = FakePrograms {
            ends: [("/usr/bin/codesign", own.clone())].into(),
            ..unpacks(&["App.app"])
        };
        let (folder, ready) = prepared(&programs);
        let new = folder.path().join("unpacked").join("App.app");
        assert_eq!(ready, Ok(Prepared(new.clone())));
        let asked = programs.asked();
        assert_eq!(asked[1], format!("/usr/bin/codesign|-d|-r-|{APP}"));
        let check = format!(
            "/usr/bin/codesign|--verify|--deep|--strict|-R={OWN}|{}",
            new.display()
        );
        assert_eq!(asked[2..], [check]);

        let words = "code failed to satisfy specified code requirement(s)";
        let another = ended(3, "", &format!("test-requirement: {words}\n"));
        let programs = FakePrograms {
            ends: [("/usr/bin/codesign", own)].into(),
            ends_for: Some(("--verify", another)),
            ..unpacks(&["App.app"])
        };
        let refused = prepared(&programs).1.unwrap_err();
        let known = "Code signature of the update did not pass validation";
        assert_eq!(refused.message, format!("{known}: {words}"));
        assert_eq!(
            refused.code.as_deref(),
            Some("ERR_UPDATER_INVALID_SIGNATURE")
        );

        let own = "/x/App.app: code object is not signed at all";
        let programs = FakePrograms {
            ends: [("/usr/bin/codesign", ended(1, "", own))].into(),
            ..unpacks(&["App.app"])
        };
        let refused = prepared(&programs).1.unwrap_err();
        assert!(refused.message.ends_with("for running application"));
    }

    /// The updater knows a wrong signer by these words, and the folder is the user's.
    #[test]
    fn the_words_of_the_check_are_kept_and_the_folder_is_not() {
        let errors = "/Users/dev/x/App.app: valid on disk\ntest-requirement: code failed to satisfy specified code requirement(s)\n";
        let words = "code failed to satisfy specified code requirement(s)";
        assert_eq!(last_words(errors), words);
        assert_eq!(
            last_words("/Users/dev/App.app: a sealed resource is missing or invalid"),
            "a sealed resource is missing or invalid"
        );
        assert_eq!(last_words(""), "");
    }

    #[test]
    fn a_package_with_no_app_or_with_two_is_refused() {
        for names in [&[][..], &["One.app", "Two.app"], &["App"]] {
            let refused = prepared(&unpacks(names)).1.unwrap_err();
            assert!(refused.message.contains("not one app"), "{refused}");
        }
        let full = ended(1, "", "ditto: /x/App.app/a: No space left on device\n");
        let programs = FakePrograms {
            ends: [("/usr/bin/ditto", full)].into(),
            ..unpacks(&[])
        };
        let refused = prepared(&programs).1.unwrap_err();
        assert_eq!(
            refused.message,
            "Cannot unpack the update: No space left on device"
        );
    }

    #[test]
    fn an_app_that_runs_from_its_download_is_not_replaced() {
        let programs = FakePrograms {
            read_only: true,
            ..FakePrograms::default()
        };
        let refused = prepared(&programs).1.unwrap_err();
        let known = "Cannot update while running on a read-only volume";
        assert!(refused.message.starts_with(known));
        assert_eq!(programs.asked(), [""; 0]);
    }

    fn installed(programs: &FakePrograms, starts_again: bool) -> Result<After, Fault> {
        let installer = Installer::Mac {
            app: APP.into(),
            unpacks_in: "/pending/unpacked".into(),
        };
        let new = Prepared("/pending/unpacked/App.app".into());
        installer.install(programs, &new, starts_again)
    }

    #[test]
    fn the_swap_waits_beside_the_app_and_opens_it_only_when_asked() {
        let programs = unpacks(&[]);
        assert_eq!(installed(&programs, true), Ok(After::Ends));
        installed(&programs, false).unwrap();
        let asked = programs.asked();
        let start = format!("start /bin/sh|-c|{SWAP}|swap|/pending/unpacked/App.app|{APP}|");
        assert_eq!(asked, [format!("{start}501|"), format!("{start}|")]);
    }

    #[test]
    fn an_app_of_another_user_needs_a_password() {
        let locked = |code, errors| FakePrograms {
            locked: true,
            ends: [("/usr/bin/osascript", ended(code, "", errors))].into(),
            ..unpacks(&[])
        };
        let programs = locked(0, "");
        installed(&programs, true).unwrap();
        let asked = programs.asked().remove(0);
        assert!(asked.starts_with("/usr/bin/osascript|"), "{asked}");
        assert!(asked.ends_with(" 501 root > /dev/null 2>&1 &"), "{asked}");
        let canceled = locked(1, "execution error: User canceled. (-128)");
        let canceled = installed(&canceled, true).unwrap_err();
        assert!(canceled.message.contains("OSStatus error -60006"));
        let refused = installed(&locked(1, "no"), true).unwrap_err();
        assert!(refused.message.contains("OSStatus error -60005"));
        // At the end of the app nobody is asked.
        let programs = locked(0, "");
        assert!(installed(&programs, false).is_err());
        assert_eq!(programs.asked(), [""; 0]);
    }
}
