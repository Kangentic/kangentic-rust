use std::collections::BTreeSet;
use std::io::Cursor;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::home::base::{MANIFEST, REVISION};
use crate::home::record::PackageKind;
use crate::install::Ended;
use crate::install::fake::FakePrograms;

const VERSION: &str = "1.1.0";

/// A computer with a package, and the deb of a later version.
struct Computer {
    folder: TempDir,
    deb: PathBuf,
    root: PathBuf,
    programs: FakePrograms,
}

/// An archive of `ar`. A member with an odd length has one byte behind it.
fn archive(members: &[(&str, &str)]) -> String {
    let members = members.iter().map(|(name, text)| {
        let length = text.len();
        let rest = if length % 2 == 1 { "\n" } else { "" };
        format!(
            "{name:<16}{:<12}{:<6}{:<6}{:<8}{length:<10}`\n{text}{rest}",
            0, 0, 0, 100_644
        )
    });
    format!("!<arch>\n{}", members.collect::<String>())
}

/// What is in the package: the files of the app, with this manifest.
fn leaves(manifest: Option<String>) -> impl Fn(&str, &[String]) + Send + Sync {
    move |name, arguments| {
        let target = match name {
            "dpkg-deb" => &arguments[2],
            "tar" => &arguments[3],
            _ => return,
        };
        let app = Path::new(target).join("usr").join("lib").join("App");
        let [inside, file] = MANIFEST;
        let [chromium, helper] = HELPER;
        for folder in [inside, chromium] {
            fs::create_dir_all(app.join(folder)).unwrap();
        }
        for program in ["app", ANSWERS] {
            fs::write(app.join(program), program).unwrap();
        }
        fs::write(app.join(chromium).join(helper), helper).unwrap();
        if let Some(manifest) = &manifest {
            fs::write(app.join(inside).join(file), manifest).unwrap();
        }
    }
}

fn manifest(version: &str, revision: u64) -> Option<String> {
    Some(json!({ "version": version, "revision": revision }).to_string())
}

/// It also says which C library it needs.
fn manifest_with(glibc: &Value) -> Option<String> {
    let manifest = json!({ "version": VERSION, "revision": REVISION + 1, "glibc": glibc });
    Some(manifest.to_string())
}

impl Computer {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let computer = Self {
            deb: folder.path().join("app.deb"),
            root: folder.path().join("data").join("versions"),
            programs: FakePrograms {
                has: ["dpkg-deb"].into(),
                leaves: Some(Box::new(leaves(manifest(VERSION, REVISION)))),
                ..FakePrograms::default()
            },
            folder,
        };
        computer.writes(&[
            ("debian-binary", "2.0\n"),
            ("control.tar.xz", "odd"),
            ("data.tar.xz", "the app"),
        ]);
        computer
    }

    fn writes(&self, members: &[(&str, &str)]) {
        fs::write(&self.deb, archive(members)).unwrap();
    }

    fn unpack(&self) -> Result<Unpacked, UnpackError> {
        let base = Base::new(
            "/usr/lib/App/app".to_owned(),
            "1.0.0".to_owned(),
            1.0,
            PackageKind::Deb,
            REVISION,
        );
        unpack(&self.programs, &self.root, VERSION, &self.deb, &base)
    }

    fn folders(&self) -> BTreeSet<String> {
        let entries = fs::read_dir(&self.root).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    /// The names of the programs that ran.
    fn ran(&self) -> Vec<String> {
        let asked = self.programs.asked();
        let name = |line: &String| {
            let program = line.split('|').next().unwrap();
            let file = Path::new(program).file_name().unwrap();
            file.to_str().unwrap().to_owned()
        };
        asked.iter().map(name).collect()
    }
}

#[test]
fn a_version_gets_its_name_when_all_of_it_is_there() {
    let computer = Computer::new();
    // Of an unpack that the end of the app cut short, and of the same version that was unpacked before.
    for rest in [".staging-1.0.5/app", "1.1.0/old"] {
        fs::create_dir_all(computer.root.join(rest)).unwrap();
    }
    assert_eq!(computer.unpack().unwrap(), Unpacked::Ready);
    assert_eq!(computer.folders(), [VERSION.to_owned()].into());
    let version = computer.root.join(VERSION);
    assert!(version.join("app").is_file());
    assert!(!version.join("old").exists());
    // Chromium stops when it finds one that is not root's.
    assert!(version.join("chromium").exists());
    assert!(!version.join("chromium").join("chrome-sandbox").exists());
    assert_eq!(computer.ran(), ["dpkg-deb", ANSWERS]);
}

/// Somebody put them there, and no later update would get past them.
#[test]
fn a_file_in_the_place_of_a_folder_goes_too() {
    let computer = Computer::new();
    fs::create_dir_all(&computer.root).unwrap();
    for name in [".staging-1.1.0", ".staging-note", VERSION] {
        fs::write(computer.root.join(name), "").unwrap();
    }
    assert_eq!(computer.unpack().unwrap(), Unpacked::Ready);
    assert_eq!(computer.folders(), [VERSION.to_owned()].into());
    assert!(computer.root.join(VERSION).join("app").is_file());
}

/// `exists` says no to a link that leads nowhere.
#[cfg(unix)]
#[test]
fn a_link_in_the_place_of_a_version_goes_and_what_it_leads_to_stays() {
    for mine in ["mine", "nowhere"] {
        let computer = Computer::new();
        fs::create_dir_all(&computer.root).unwrap();
        let target = computer.folder.path().join(mine);
        if mine == "mine" {
            fs::create_dir(&target).unwrap();
            fs::write(target.join("inside"), "").unwrap();
        }
        std::os::unix::fs::symlink(&target, computer.root.join(VERSION)).unwrap();
        assert_eq!(computer.unpack().unwrap(), Unpacked::Ready);
        assert!(!computer.root.join(VERSION).is_symlink());
        assert_eq!(target.join("inside").exists(), mine == "mine");
    }
}

#[test]
fn a_system_without_dpkg_takes_the_files_out_of_the_deb() {
    let mut computer = Computer::new();
    computer.programs.has.clear();
    let data = computer.folder.path().join("data.txt");
    let (kept, fill) = (data.clone(), leaves(manifest(VERSION, REVISION)));
    computer.programs.leaves = Some(Box::new(move |name, arguments| {
        if name == "tar" {
            fs::copy(&arguments[1], &kept).unwrap();
        }
        fill(name, arguments);
    }));
    assert_eq!(computer.unpack().unwrap(), Unpacked::Ready);
    assert_eq!(fs::read_to_string(data).unwrap(), "the app");
    assert_eq!(computer.ran(), ["tar", ANSWERS]);
}

/// A full disk is tried again at every check, and each try would fill it once more.
#[test]
fn a_disk_without_room_for_it_is_told_before_anything_is_written() {
    let mut computer = Computer::new();
    let needed = fs::metadata(&computer.deb).unwrap().len() * FREE_SPACE;
    computer.programs.free = Some(needed - 1);
    let error = computer.unpack().unwrap_err();
    assert_eq!(
        serde_json::to_value(&error.caught().error().code).unwrap(),
        "ENOSPC"
    );
    assert!(computer.ran().is_empty());
    assert!(computer.folders().is_empty());
    // Enough, and a disk that does not say.
    for free in [Some(needed), None] {
        computer.programs.free = free;
        assert_eq!(computer.unpack().unwrap(), Unpacked::Ready);
    }
}

#[test]
fn a_file_that_is_no_deb_is_refused_and_leaves_nothing() {
    let mut computer = Computer::new();
    computer.programs.has.clear();
    let whole = archive(&[("debian-binary", "2.0\n"), ("data.tar.xz", "the app")]);
    let short = &whole[..whole.len() - 4];
    let torn = whole.replace("7         `", "x         `");
    for (text, says) in [
        ("not an archive", "is not an ar archive"),
        ("", "is not an ar archive"),
        (&archive(&[("debian-binary", "2.0\n")]), "holds no data"),
        (&archive(&[("data.tar.xz", "")]), "holds no data"),
        (&torn, "damaged"),
        (short, "damaged"),
    ] {
        fs::write(&computer.deb, text).unwrap();
        let error = computer.unpack().unwrap_err().to_string();
        assert!(error.starts_with("The update package "), "{error}");
        assert!(error.contains(says), "{error}");
        assert!(computer.folders().is_empty());
    }
}

#[test]
fn a_member_is_found_behind_others_and_with_the_slash_of_another_ar() {
    let text = archive(&[("a", "odd"), ("b/", "even"), ("data.tar.xz/", "12345")]);
    let mut file = Cursor::new(text);
    let size = find_data(&mut file, UnpackError::io("")).unwrap();
    let mut rest = String::new();
    file.read_to_string(&mut rest).unwrap();
    assert_eq!((size, &*rest), (5, "12345\n"));
}

#[test]
fn a_version_that_needs_another_package_is_left_to_the_package_manager() {
    let mut computer = Computer::new();
    for manifest in [manifest(VERSION, REVISION + 1), None] {
        computer.programs.leaves = Some(Box::new(leaves(manifest)));
        assert_eq!(computer.unpack().unwrap(), Unpacked::NeedsPackage);
        assert!(computer.folders().is_empty());
    }
}

/// The package manager would ask for the password and then refuse it.
#[test]
fn a_version_that_this_system_is_too_old_for_goes_nowhere() {
    let mut computer = Computer::new();
    let mut answer = |needs: Value, has: Option<&'static str>| {
        computer.programs.leaves = Some(Box::new(leaves(manifest_with(&needs))));
        computer.programs.glibc = has;
        let unpacked = computer.unpack().unwrap();
        assert!(computer.folders().is_empty());
        unpacked
    };
    for (needs, has) in [("2.35", "2.31"), ("2.35", "2.9"), ("2.100", "2.99")] {
        let unpacked = answer(json!(needs), Some(has));
        assert_eq!(unpacked, Unpacked::UnsupportedSystem, "{needs} on {has}");
    }
    for (needs, has) in [
        (json!("2.35"), Some("2.35")),
        (json!("2.9"), Some("2.35")),
        (json!("2.35"), None),
        (json!(2.35), Some("2.31")),
    ] {
        // As far as the newer package that it also asks for.
        assert_eq!(answer(needs, has), Unpacked::NeedsPackage);
    }
}

#[test]
fn what_does_not_hold_the_version_or_cannot_start_is_refused() {
    let mut computer = Computer::new();
    computer.programs.leaves = Some(Box::new(leaves(manifest("1.0.9", REVISION))));
    let error = computer.unpack().unwrap_err();
    assert!(matches!(error, UnpackError::OtherVersion), "{error}");

    let fill = leaves(manifest(VERSION, REVISION));
    computer.programs.leaves = Some(Box::new(move |name, arguments| {
        fill(name, arguments);
        if name == "dpkg-deb" {
            let app = Path::new(&arguments[2]).join("usr/lib/App/app");
            fs::remove_file(app).unwrap();
        }
    }));
    let error = computer.unpack().unwrap_err();
    assert!(matches!(error, UnpackError::NoProgram), "{error}");
    assert!(computer.folders().is_empty());
}

#[test]
fn a_version_whose_program_does_not_answer_is_refused() {
    let mut computer = Computer::new();
    let fails = Ended {
        code: Some(126),
        errors: "Permission denied".to_owned(),
        ..Ended::default()
    };
    computer.programs.ends_for = Some(("--version", fails));
    let error = computer.unpack().unwrap_err();
    assert!(
        matches!(error, UnpackError::Failed { code: 126, .. }),
        "{error}"
    );
    assert!(computer.folders().is_empty());
}

#[test]
fn a_package_that_is_gone_is_told_with_the_word_of_the_system() {
    let computer = Computer::new();
    fs::remove_file(&computer.deb).unwrap();
    let error = computer.unpack().unwrap_err().caught();
    assert_eq!(serde_json::to_value(&error.error().code).unwrap(), "ENOENT");
    assert!(computer.folders().is_empty());
}

/// What the unpack itself said counts, and not that there was nothing left to remove.
#[test]
fn a_folder_that_somebody_removed_during_an_unpack_hides_no_failure() {
    let mut computer = Computer::new();
    computer.programs.leaves = Some(Box::new(|_, arguments| {
        fs::remove_dir_all(&arguments[2]).unwrap();
    }));
    let fails = Ended {
        code: Some(2),
        ..Ended::default()
    };
    computer.programs.ends = [("dpkg-deb", fails)].into();
    let error = computer.unpack().unwrap_err();
    assert!(
        matches!(error, UnpackError::Failed { code: 2, .. }),
        "{error}"
    );
}

/// The updater tries again what was cut off, waits for room on a full disk, and leaves the rest to the package manager.
#[test]
fn an_unpack_that_fails_says_in_which_way() {
    let mut computer = Computer::new();
    let cut_off = |computer: &Computer| {
        let error = computer.unpack().unwrap_err().caught();
        assert!(computer.folders().is_empty());
        (error.facts().killed, error.facts().exit_code)
    };
    computer.programs.hangs = Some("dpkg-deb");
    assert_eq!(cut_off(&computer), (Some(true), None));
    computer.programs.hangs = None;
    computer.programs.ends = [("dpkg-deb", Ended::default())].into();
    assert_eq!(cut_off(&computer), (Some(true), None), "a signal ended it");

    let full = Ended {
        code: Some(2),
        errors: "dpkg-deb: error: No space left on device\n".to_owned(),
        ..Ended::default()
    };
    computer.programs.ends = [("dpkg-deb", full)].into();
    assert_eq!(cut_off(&computer), (None, Some(2.into())));
    let error = computer.unpack().unwrap_err().to_string();
    let text = "dpkg-deb exited with code 2: dpkg-deb: error: No space left on device";
    assert_eq!(error, text);
}
