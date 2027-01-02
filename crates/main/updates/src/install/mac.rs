//! macOS: the package is the app itself, packed. It is unpacked and checked while the app runs. A script that goes on when
//! the app has ended then puts it in the place of the old one.

use std::fs;
use std::path::{Path, PathBuf};

use kangentic_startup::updater::quote_shell_path;

use super::{Ended, Prepared, Programs};
use crate::download::CheckedFile;
use crate::fault::Fault;

/// Waits for the app to end, swaps the two and opens the new one. When the swap fails the old app is back in its place, and
/// when the app does not end it is opened as it is.
///
/// Its arguments are the new app, the old one, the user who opens it, or nothing, whether it runs as root, and what the new
/// app has to meet. It is asked once more after the new app has left the folder of the downloads.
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

fn refused(why: &str) -> Fault {
    let message = format!("Code signature of the update did not pass validation: {why}");
    Fault::coded("ERR_UPDATER_INVALID_SIGNATURE", message)
}

/// What the running app says of itself: its ID, and who signed it.
fn requirement_of(programs: &dyn Programs, app: &Path) -> Result<String, Fault> {
    let words = ["-d", "-r-"].map(str::to_owned).into_iter();
    let words: Vec<_> = words.chain([text(app)]).collect();
    let own = ended_by(programs, "/usr/bin/codesign", &words)?;
    own.output
        .lines()
        .find_map(|line| line.trim_start_matches("# ").strip_prefix("designated => "))
        .map(str::to_owned)
        .filter(|_| own.code == Some(0))
        .ok_or_else(|| refused("Could not get code signature for running application"))
}

/// The update has to meet what the running app says of itself.
fn check_signer(programs: &dyn Programs, app: &Path, new: &Path) -> Result<(), Fault> {
    let own = requirement_of(programs, app)?;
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
    if !is_ours && !starts_again {
        // Nobody is there to give a password. The next start still has the download.
        return Err(Fault::new(
            "The operation couldn't be completed. (OSStatus error -60006.)",
        ));
    }
    let own = requirement_of(programs, app)?;
    let words = |is_root: &str| -> Vec<String> {
        let fixed = ["-c", SWAP, SCRIPT_NAME].map(str::to_owned).into_iter();
        let (opens_for, own) = (opens_for.clone(), format!("-R={own}"));
        fixed
            .chain([text(new), text(app), opens_for, is_root.to_owned(), own])
            .collect()
    };
    if is_ours {
        return programs
            .start(Path::new("/bin/sh"), &words(""))
            .map(|_| ())
            .map_err(|error| Fault::of_system("Cannot start the install", &error));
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
        // A line that came before the program failed is no answer.
        for output in ["", &designated] {
            let programs = FakePrograms {
                ends: [("/usr/bin/codesign", ended(1, output, own))].into(),
                ..unpacks(&["App.app"])
            };
            let refused = prepared(&programs).1.unwrap_err();
            assert!(refused.message.ends_with("for running application"));
        }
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

    fn says_who_signed_it() -> Ended {
        ended(0, &format!("# designated => {OWN}\n"), "")
    }

    #[test]
    fn the_swap_waits_beside_the_app_and_opens_it_only_when_asked() {
        let programs = FakePrograms {
            ends: [("/usr/bin/codesign", says_who_signed_it())].into(),
            ..unpacks(&[])
        };
        assert_eq!(installed(&programs, true), Ok(After::Ends));
        installed(&programs, false).unwrap();
        let asked = programs.asked();
        let start = format!("start /bin/sh|-c|{SWAP}|swap|/pending/unpacked/App.app|{APP}|");
        assert_eq!(asked[1], format!("{start}501||-R={OWN}"));
        assert_eq!(asked[3], format!("{start}||-R={OWN}"));
        // The swap would have nothing to compare the new app with.
        let refused = installed(&unpacks(&[]), true).unwrap_err();
        assert!(refused.message.ends_with("for running application"));
    }

    #[test]
    fn an_app_of_another_user_needs_a_password() {
        let locked = |code, errors| FakePrograms {
            locked: true,
            ends: [
                ("/usr/bin/osascript", ended(code, "", errors)),
                ("/usr/bin/codesign", says_who_signed_it()),
            ]
            .into(),
            ..unpacks(&[])
        };
        let programs = locked(0, "");
        installed(&programs, true).unwrap();
        let asked = programs.asked().remove(1);
        assert!(asked.starts_with("/usr/bin/osascript|"), "{asked}");
        let end = format!(
            " 501 root {} > /dev/null 2>&1 &",
            quote_shell_path(&format!("-R={OWN}"))
        );
        assert!(asked.ends_with(&end), "{asked}");
        let canceled = locked(1, "execution error: User canceled. (-128)");
        let canceled = installed(&canceled, true).unwrap_err();
        assert!(canceled.message.contains("OSStatus error -60006"));
        let refused = installed(&locked(1, "no"), true).unwrap_err();
        assert!(refused.message.contains("OSStatus error -60005"));
        // Whoever owns only the app, or only the folder that it lies in, needs it too.
        for place in [APP, "/Applications"] {
            let programs = FakePrograms {
                locked: false,
                locked_place: Some(place.into()),
                ..locked(0, "")
            };
            installed(&programs, true).unwrap();
            let asked = programs.asked().remove(1);
            assert!(asked.starts_with("/usr/bin/osascript|"), "{asked}");
        }
        // At the end of the app nobody is asked.
        let programs = locked(0, "");
        assert!(installed(&programs, false).is_err());
        assert_eq!(programs.asked(), [""; 0]);
    }

    /// Agents work on in the program with the terminals. Everything else of the app has to end first.
    // runs-here: the script works on folders of this test alone, and stand-ins list the programs and open in place of the system.
    #[cfg(unix)]
    #[test]
    fn the_swap_waits_for_every_program_but_the_one_with_the_terminals() {
        for (also_runs, stays) in [("", "new"), ("echo \"  8 $old/Contents/MacOS/App\"", "old")] {
            let folder = tempfile::tempdir().unwrap();
            let old = folder.path().join("My App.app");
            let new = folder.path().join("unpacked").join("My App.app");
            for (app, version) in [(&old, "old"), (&new, "new")] {
                fs::create_dir_all(app).unwrap();
                fs::write(app.join("version"), version).unwrap();
            }
            let mut script = SWAP.to_owned();
            for (program, stand_in) in [
                ("/usr/bin/codesign", "true"),
                ("/usr/bin/open", "true"),
                ("/bin/sleep", "true"),
                ("/bin/ps", "lists"),
            ] {
                assert!(script.contains(program), "{program}");
                script = script.replace(program, stand_in);
            }
            let script = format!(
                "lists() {{\n\
                 case \"$*\" in\n\
                 *'-p 7') echo \"$old/Contents/MacOS/App terminals\" ;;\n\
                 *'-p 8') echo \"$old/Contents/MacOS/App core 1-2\" ;;\n\
                 *) echo '  1 /sbin/launchd'; echo \"  7 $old/Contents/MacOS/App\"; {also_runs} ;;\n\
                 esac\n}}\n{script}"
            );
            let ran = std::process::Command::new("/bin/sh")
                .args(["-c", &script, SCRIPT_NAME])
                .args([&new, &old])
                .args(["", "", "-R=own"])
                .output()
                .unwrap();
            let version = fs::read_to_string(old.join("version")).unwrap();
            assert_eq!(version, stays, "{}", String::from_utf8_lossy(&ran.stderr));
        }
    }

    /// The person has one app. Whatever goes wrong while the two change places, it is still there afterwards.
    // runs-here: the script works on folders of this test alone, and stand-ins check and open in place of the system.
    #[cfg(unix)]
    #[test]
    fn a_swap_that_cannot_be_finished_leaves_the_old_app_in_its_place() {
        let moves = r#"/bin/mv "$@""#;
        let moves_but_not_into_place = r#"case "$1" in *.new) return 1 ;; esac; /bin/mv "$@""#;
        for (signature, mv, user, stays, is_opened) in [
            // The second look refuses what lies there by now.
            (1, moves, "501", "old", true),
            // The old app has stepped aside already.
            (0, moves_but_not_into_place, "501", "old", true),
            // At the end of the app nothing is opened.
            (0, moves, "", "new", false),
        ] {
            let folder = tempfile::tempdir().unwrap();
            let old = folder.path().join("App.app");
            let new = folder.path().join("unpacked").join("App.app");
            for (app, version) in [(&old, "old"), (&new, "new")] {
                fs::create_dir_all(app).unwrap();
                fs::write(app.join("version"), version).unwrap();
            }
            let mut script = SWAP.to_owned();
            for (program, stand_in) in [
                ("/usr/bin/codesign", "checks"),
                ("/usr/bin/open", "opens_app"),
                ("/bin/mv", "moves"),
            ] {
                assert!(script.contains(program), "{program}");
                script = script.replace(program, stand_in);
            }
            let script = format!(
                "checks() {{ echo \"checked $*\"; return {signature}; }}\n\
                 opens_app() {{ echo \"opened $1\"; }}\n\
                 moves() {{ {mv}; }}\n{script}"
            );
            let ran = std::process::Command::new("/bin/sh")
                .args(["-c", &script, SCRIPT_NAME])
                .args([&new, &old])
                .args([user, "", "-R=own"])
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&ran.stdout);

            // Empty when there is no app any more.
            let version = fs::read_to_string(old.join("version")).unwrap_or_default();
            assert_eq!(version, stays, "{said}");
            let fresh = folder.path().join(".App.app.new");
            assert!(!fresh.exists(), "{said}");
            assert!(!folder.path().join(".App.app.old").exists(), "{said}");
            // What is checked is the app that left the folder of the downloads.
            let checked = format!(
                "checked --verify --deep --strict -R=own {}",
                fresh.display()
            );
            assert!(said.contains(&checked), "{said}");
            let opened = format!("opened {}", old.display());
            assert_eq!(said.contains(&opened), is_opened, "{said}");
        }
    }
}
