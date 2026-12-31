//! Copies of finished libraries, made from small folders that look like Cargo's.

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use kangentic_repo_tools::libraries::{Done, Libraries, Shelf};

use crate::ended;

const LOCK: &str = r#"
[[package]]
name = "serde"
version = "1.0.2"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "cc"
version = "1.2.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "kangentic-app"
version = "0.74.0"

[[package]]
name = "vendored"
version = "0.1.0"
"#;

/// The page's two folders, because they have every step that the program's one has.
const PAGE: [&str; 2] = ["wasm-dev", "wasm32-unknown-unknown/wasm-dev"];

const MARKS: [&str; 5] = [
    "aaaaaaaaaaaaaaaa",
    "bbbbbbbbbbbbbbbb",
    "cccccccccccccccc",
    "dddddddddddddddd",
    "eeeeeeeeeeeeeeee",
];

struct Port(tempfile::TempDir);

impl Port {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn shelf(&self) -> Shelf {
        Shelf(self.at("shelf"))
    }

    fn write(&self, file: &Path, text: &str, second: u64) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
        let file = File::options().write(true).open(file).unwrap();
        file.set_modified(time(second)).unwrap();
    }

    /// One library or crate, compiled for one profile.
    fn unit(&self, profile: &Path, package: &str, version: &str, mark: &str) {
        let name = format!("{package}-{mark}");
        self.write(
            &profile.join(".fingerprint").join(&name).join("lib"),
            mark,
            3,
        );
        let out = profile.join("build").join(&name).join("out");
        self.write(&out.join("made.rs"), package, 1);
        let file = |end: &str| {
            profile
                .join("deps")
                .join(format!("lib{package}-{mark}.{end}"))
        };
        self.write(&file("rlib"), version, 2);
        let source = format!(r"C:\cargo\registry\src\index-1\{package}-{version}\src\lib.rs");
        self.write(&file("d"), &format!("lib: {source}\n"), 2);
    }

    /// A worktree that has built the page: a library, one in the version from before, a crate of ours and a vendored one.
    fn built(&self, worktree: &str) -> PathBuf {
        let target = self.at(worktree);
        for profile in PAGE.map(|profile| target.join(profile)) {
            self.unit(&profile, "serde", "1.0.2", MARKS[0]);
            self.unit(&profile, "serde", "1.0.1", MARKS[1]);
            self.unit(&profile, "kangentic-app", "0.74.0", MARKS[2]);
            self.unit(&profile, "vendored", "0.1.0", MARKS[3]);
            self.write(&profile.join("incremental/app-1/part"), "ours", 4);
        }
        target
    }

    /// Keeps it as one that was built with this key from the start.
    fn keep(&self, key: &str, target: &Path) -> Done {
        if target.exists() {
            fs::write(target.join("libraries-of-page.txt"), key).unwrap();
        }
        self.keep_as_it_is(key, target)
    }

    fn keep_as_it_is(&self, key: &str, target: &Path) -> Done {
        let libraries = Libraries::of(LOCK);
        let kept = self.shelf().keep("page", &PAGE, key, target, &libraries);
        kept.unwrap()
    }

    fn take(&self, key: &str, worktree: &str) -> Done {
        let target = self.at(worktree);
        self.shelf().take("page", &PAGE, key, &target).unwrap()
    }

    /// What is on the shelf, by name.
    fn copies(&self) -> Vec<String> {
        names_in(&self.at("shelf"))
    }
}

fn time(second: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second)
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn modified(file: &Path) -> SystemTime {
    fs::metadata(file).unwrap().modified().unwrap()
}

// runs-here: it only copies files in a folder of its own.
#[test]
fn a_new_worktree_gets_the_libraries_with_their_times_and_nothing_of_ours() {
    let port = Port::new();
    let built = port.built("one");
    assert!(matches!(
        port.keep("a", &built),
        Done::Copied { files: 8, .. }
    ));
    assert!(matches!(
        port.take("a", "two"),
        Done::Copied { files: 8, .. }
    ));
    for profile in PAGE.map(|profile| port.at("two").join(profile)) {
        let serde = format!("serde-{}", MARKS[0]);
        assert_eq!(
            names_in(&profile.join(".fingerprint")),
            std::slice::from_ref(&serde)
        );
        assert_eq!(
            names_in(&profile.join("build")),
            std::slice::from_ref(&serde)
        );
        let files = [format!("lib{serde}.d"), format!("lib{serde}.rlib")];
        assert_eq!(names_in(&profile.join("deps")), files);
        assert!(!profile.join("incremental").exists());
        assert!(!profile.join("part-").exists());
        let out = profile.join("build").join(&serde).join("out/made.rs");
        assert_eq!(modified(&out), time(1));
        assert_eq!(modified(&profile.join("deps").join(&files[1])), time(2));
        let note = profile.join(".fingerprint").join(&serde).join("lib");
        assert_eq!(modified(&note), time(3));
    }
}

#[test]
fn a_worktree_that_has_built_something_takes_nothing() {
    let port = Port::new();
    port.keep("a", &port.built("one"));
    // One of the two folders is enough: they fit each other.
    let own = port.at("two").join(PAGE[1]);
    port.unit(&own, "serde", "1.0.2", MARKS[4]);
    assert_eq!(
        port.take("a", "two"),
        Done::Nothing("this worktree has its own")
    );
    assert!(!port.at("two").join(PAGE[0]).exists());
    assert_eq!(names_in(&own.join(".fingerprint")).len(), 1);
}

#[test]
fn nothing_is_copied_while_a_build_runs() {
    let port = Port::new();
    let built = port.built("one");
    port.keep("a", &built);
    let hold = |target: &Path| {
        let folder = target.join(PAGE[1]);
        fs::create_dir_all(&folder).unwrap();
        let lock = File::create(folder.join(".cargo-lock")).unwrap();
        lock.lock().unwrap();
        lock
    };
    let running = Done::Nothing("a build runs here");
    let lock = hold(&port.at("two"));
    assert_eq!(port.take("a", "two"), running);
    drop(lock);
    let lock = hold(&built);
    assert_eq!(port.keep("b", &built), running);
    // Closing it is not enough, because a process that another test starts just then can have a copy of it.
    lock.unlock().unwrap();
    assert!(matches!(port.keep("b", &built), Done::Copied { .. }));
}

#[test]
fn only_a_whole_copy_with_the_right_key_is_taken() {
    let port = Port::new();
    let none = Done::Nothing("nobody has kept any for these versions yet");
    assert_eq!(port.take("a", "two"), none);
    port.keep("a", &port.built("one"));
    assert_eq!(port.take("b", "two"), none);
    fs::remove_file(port.at("shelf/page-a/made-from.json")).unwrap();
    assert_eq!(port.take("a", "two"), none);
    assert!(!port.at("two").join(PAGE[0]).exists());
    // One of which somebody could not take away all makes room for a whole one.
    assert!(matches!(
        port.keep("a", &port.built("one")),
        Done::Copied { .. }
    ));
    assert_eq!(port.copies(), ["page-a"]);
    assert!(matches!(port.take("a", "two"), Done::Copied { .. }));
}

/// A file that cannot be copied is a folder here, where the copy has a file.
#[test]
fn a_copy_that_fails_leaves_nothing_and_can_be_taken_again() {
    let port = Port::new();
    port.keep("a", &port.built("one"));
    let own = port.at("two").join(PAGE[1]);
    let hindrance = own.join(format!("deps/libserde-{}.rlib", MARKS[0]));
    fs::create_dir_all(&hindrance).unwrap();
    port.write(&own.join("part-/old/lib"), "half", 1);
    let target = port.at("two");
    assert!(port.shelf().take("page", &PAGE, "a", &target).is_err());
    for profile in PAGE.map(|profile| target.join(profile)) {
        assert!(!profile.join(".fingerprint").exists());
        let deps = names_in(&profile.join("deps"));
        assert!(!deps.iter().any(|name| name.ends_with(".d")), "{deps:?}");
    }
    fs::remove_dir(&hindrance).unwrap();
    assert!(matches!(
        port.take("a", "two"),
        Done::Copied { files: 8, .. }
    ));
    let serde = format!("serde-{}", MARKS[0]);
    assert_eq!(names_in(&own.join(".fingerprint")), [serde]);
}

/// Some libraries write such files while they are built.
// runs-here: it only copies files in a folder of its own.
#[test]
fn a_file_that_nobody_may_write_is_copied_with_its_time() {
    let port = Port::new();
    let built = port.built("one");
    let out = format!("build/serde-{}/out/made.rs", MARKS[0]);
    let made = built.join(PAGE[0]).join(&out);
    let mut rights = fs::metadata(&made).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(&made, rights).unwrap();
    port.keep("a", &built);
    port.take("a", "two");
    let taken = port.at("two").join(PAGE[0]).join(&out);
    assert!(fs::metadata(&taken).unwrap().permissions().readonly());
    assert_eq!(modified(&taken), time(1));
}

// runs-here: it only copies files in a folder of its own.
#[cfg(unix)]
#[test]
fn a_link_to_a_folder_is_copied_as_what_is_in_it() {
    let port = Port::new();
    let built = port.built("one");
    let out = format!("build/serde-{}/out", MARKS[0]);
    let real = port.at("real");
    port.write(&real.join("inner.rs"), "inner", 5);
    std::os::unix::fs::symlink(&real, built.join(PAGE[0]).join(&out).join("link")).unwrap();
    port.keep("a", &built);
    port.take("a", "two");
    let taken = port.at("two").join(PAGE[0]).join(&out);
    assert_eq!(modified(&taken.join("link/inner.rs")), time(5));
}

/// After a change of the versions both kinds lie in one `target`. The one of the second mark has the same version as the first.
#[test]
fn a_worktree_keeps_only_what_it_began_with() {
    let port = Port::new();
    let refused =
        Done::Nothing("this worktree did not begin with these versions, so another one keeps them");
    let built = port.built("one");
    assert_eq!(port.keep_as_it_is("a", &built), refused);
    // One that asked before its first build, and found none.
    port.take("a", "two");
    let two = port.built("two");
    assert!(matches!(port.keep_as_it_is("a", &two), Done::Copied { .. }));
    // One that took a copy.
    port.take("a", "three");
    let three = port.at("three");
    port.unit(&three.join(PAGE[0]), "serde", "1.0.2", MARKS[4]);
    assert_eq!(port.keep_as_it_is("b", &three), refused);
    assert_eq!(port.copies(), ["page-a"]);
}

#[test]
fn a_copy_makes_way_for_one_that_has_clearly_more() {
    let port = Port::new();
    let built = port.built("one");
    port.keep("a", &built);
    assert_eq!(
        port.keep("a", &built),
        Done::Nothing("the shelf has as many")
    );
    port.unit(&built.join(PAGE[0]), "cc", "1.2.0", MARKS[4]);
    assert!(matches!(
        port.keep("a", &built),
        Done::Copied { files: 12, .. }
    ));
    assert_eq!(port.copies(), ["page-a"]);
    let into = port.at("shelf/page-a").join(PAGE[0]).join("build");
    assert_eq!(names_in(&into).len(), 2);
}

#[test]
fn the_shelf_holds_two_of_a_group_and_no_leftovers() {
    let port = Port::new();
    let built = port.built("one");
    for (second, key) in ["a", "b", "c"].into_iter().enumerate() {
        // Two in a row can get one time from Linux.
        port.keep(key, &built);
        let list = port.at("shelf").join(format!("page-{key}/made-from.json"));
        if let Ok(list) = File::options().write(true).open(list) {
            list.set_modified(time(second as u64)).unwrap();
        }
    }
    assert_eq!(port.copies(), ["page-b", "page-c"]);
    // One that somebody still writes stays.
    fs::create_dir(port.at("shelf/part-1")).unwrap();
    port.keep("d", &built);
    assert_eq!(port.copies(), ["page-c", "page-d", "part-1"]);
    // One that nobody writes any more goes, and so does what is left of a copy without its list.
    let left = port.at("shelf/page-left");
    fs::create_dir(&left).unwrap();
    let old = port.at("shelf/part-1");
    age(&old);
    port.keep("e", &built);
    assert_eq!(port.copies(), ["page-d", "page-e"]);
}

/// Else two newer copies of the program would push out the one of the page that was just made.
#[test]
fn the_two_places_of_a_group_are_its_own() {
    let port = Port::new();
    // Years from now, so that both are newer than the one that is kept here.
    for key in ["a", "b"] {
        let list = port
            .at("shelf")
            .join(format!("program-{key}/made-from.json"));
        port.write(&list, r#"{"units":1}"#, 1_000_000_000);
    }
    port.keep("a", &port.built("one"));
    assert_eq!(port.copies(), ["page-a", "program-a", "program-b"]);
}

/// Says that a folder is some years old. Windows opens one only when it is asked to.
fn age(folder: &Path) {
    let mut how = File::options();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x100;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        how.access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    #[cfg(not(windows))]
    how.read(true);
    how.open(folder).unwrap().set_modified(time(0)).unwrap();
}

#[test]
fn a_keep_that_fails_leaves_the_shelf_as_it_was() {
    let port = Port::new();
    // The place of the copy is below a file, so nothing can be written there.
    fs::write(port.at("shelf"), "").unwrap();
    let built = port.built("one");
    fs::write(built.join("libraries-of-page.txt"), "a").unwrap();
    let libraries = Libraries::of(LOCK);
    let kept = port.shelf().keep("page", &PAGE, "a", &built, &libraries);
    assert!(kept.is_err());
    assert_eq!(fs::read_to_string(port.at("shelf")).unwrap(), "");
}

#[test]
fn a_worktree_without_a_build_of_the_page_keeps_none() {
    let port = Port::new();
    let nothing = Done::Nothing("nothing of it was built here");
    assert_eq!(port.keep("a", &port.at("none")), nothing);
    // Only our own crates.
    let target = port.at("one");
    for profile in PAGE {
        port.unit(&target.join(profile), "kangentic-app", "0.74.0", MARKS[0]);
    }
    assert_eq!(port.keep("a", &target), nothing);
    // A build that was stopped before the first library of the page itself.
    port.unit(&target.join(PAGE[0]), "serde", "1.0.2", MARKS[1]);
    assert_eq!(port.keep("a", &target), nothing);
    assert!(port.copies().is_empty());
}

/// As a script calls it: in this checkout, with a shelf and a `target` in a folder of the test.
// runs-here: it starts this very program, which only copies files between those two and asks the compiler for its version.
#[test]
fn the_command_keeps_and_takes() {
    let port = Port::new();
    let built = port.at("one").join("debug");
    let run = |words: &str, worktree: &str| {
        let mut command = std::process::Command::new(crate::PROGRAM);
        let homes = ["LOCALAPPDATA", "HOME", "XDG_DATA_HOME"];
        command
            .arg("libraries")
            .args(words.split(' '))
            .current_dir(crate::checkout())
            .env("CARGO_TARGET_DIR", port.at(worktree))
            .envs(homes.map(|name| (name, port.at("home"))));
        // The compiler is found through the home folder.
        for name in ["RUSTUP_HOME", "CARGO_HOME"] {
            let folder = if name == "RUSTUP_HOME" {
                ".rustup"
            } else {
                ".cargo"
            };
            let own = std::env::home_dir().unwrap().join(folder);
            command.env(name, std::env::var_os(name).unwrap_or(own.into()));
        }
        ended(&mut command, "")
    };
    // Before anything is built, as the scripts do.
    let asked = run("take", "one");
    assert!(
        asked
            .stdout
            .contains("nobody has kept any for these versions yet")
    );
    port.unit(&built, "serde_json", "0.0.0", MARKS[0]);
    port.unit(&built, "kangentic-app", "0.74.0", MARKS[1]);
    // Of a version that `Cargo.lock` really has, whichever that is.
    fs::remove_file(built.join(format!("deps/libserde_json-{}.d", MARKS[0]))).unwrap();
    let kept = run("keep", "one");
    assert_eq!(kept.code, 0, "{}", kept.stderr);
    assert!(
        kept.stdout
            .starts_with("Kept the finished libraries of the program: 3 files")
    );
    assert!(
        kept.stdout
            .contains("of the page: nothing of it was built here")
    );
    let taken = run("take", "two");
    assert!(
        taken
            .stdout
            .starts_with("Took the finished libraries of the program: 3 files")
    );
    assert_eq!(names_in(&port.at("two/debug/.fingerprint")).len(), 1);
    let refused = run("drop", "two");
    assert_eq!(refused.code, 1);
    assert!(refused.stderr.contains("say `take` or `keep`"));

    // One group alone, and a failure of the first does not keep the second from its turn.
    let alone = run("take page", "three");
    assert!(alone.stdout.starts_with("The libraries of the page:"));
    assert_eq!(run("take pages", "three").code, 1);
    let marker = port.at("four/libraries-of-program.txt");
    fs::create_dir_all(marker).unwrap();
    let failed = run("take", "four");
    assert_eq!(failed.code, 1);
    assert!(failed.stdout.contains("The libraries of the page:"));
}
