use std::fs;
use std::path::Path;
use std::time::Duration;

use super::*;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Two crates, one on top of the other, one beside them, and no library from outside.
fn project(home: &Path) {
    let write = |file: &str, text: &str| {
        let file = home.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    write(
        "Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n",
    );
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nedition = \"2024\"\n")
    };
    write("crates/below/Cargo.toml", &package("below"));
    write(
        "crates/below/src/lib.rs",
        "pub fn number() -> u8 {\n    1\n}\n",
    );
    write("crates/beside/Cargo.toml", &package("beside"));
    write("crates/beside/src/lib.rs", "");
    let above = format!(
        "{}\n[dependencies]\nbelow = {{ path = \"../below\" }}\n",
        package("above")
    );
    write("crates/above/Cargo.toml", &above);
    write(
        "crates/above/src/lib.rs",
        "pub fn number() -> u8 {\n    below::number()\n}\n",
    );
}

/// The crates that Cargo had to compile, by name. It tells of each when it is done, and may begin the upper one before the
/// lower one is.
fn build(home: &Path) -> Vec<String> {
    let built = plain(Path::new(env!("CARGO")), home)
        .args(["build", "--offline", "--message-format=json", "-p", "above"])
        .env("CARGO_TARGET_DIR", home.join("target"))
        .env_remove("RUSTFLAGS")
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let messages = String::from_utf8(built.stdout).unwrap();
    let messages = messages
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
    let compiled = messages.filter(|message| message["fresh"] == false);
    let mut names: Vec<String> = compiled
        .map(|message| message["target"]["name"].as_str().unwrap().to_owned())
        .collect();
    names.sort();
    names
}

fn copies(home: &Path, after: Duration, takes: bool) -> Freed {
    let locked = Locked::all(&home.join("target")).unwrap().unwrap();
    locked.copies(home, SystemTime::now() + after, takes)
}

fn files_of(home: &Path, start: &str) -> usize {
    let files = units::entries(&home.join("target").join("debug").join("deps"));
    let names = files.iter().filter_map(|file| file.file_name()?.to_str());
    names.filter(|name| name.starts_with(start)).count()
}

// runs-here: Cargo compiles two crates of one line in a folder of the test, and nothing of them is run.
#[test]
fn only_what_cargo_would_compile_again_goes() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    project(home);
    assert_eq!(build(home), ["above", "below"]);
    assert_eq!(
        copies(home, DAY, true),
        Freed::default(),
        "all of it is fresh"
    );
    assert!(build(home).is_empty());

    // An edit of the lower one makes both worthless.
    std::thread::sleep(Duration::from_millis(1100));
    fs::write(
        home.join("crates/below/src/lib.rs"),
        "pub fn number() -> u8 {\n    2\n}\n",
    )
    .unwrap();
    assert_eq!(
        copies(home, Duration::ZERO, true),
        Freed::default(),
        "it is too young"
    );
    assert_eq!(copies(home, DAY, false).things, 2);
    assert!(files_of(home, "libbelow-") > 0, "it only looked");
    assert_eq!(copies(home, DAY, true).things, 2);
    assert_eq!(
        (files_of(home, "libbelow-"), files_of(home, "libabove-")),
        (0, 0)
    );
    assert_eq!(build(home), ["above", "below"]);

    // With another crate below it, it has another name, and nobody asks for the old one again.
    let manifest = home.join("crates/above/Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap();
    fs::write(&manifest, text + "beside = { path = \"../beside\" }\n").unwrap();
    assert_eq!(build(home), ["above", "beside"]);
    let before = files_of(home, "libabove-");
    assert_eq!(copies(home, DAY, true).things, 1);
    assert!(files_of(home, "libabove-") < before);
    assert!(
        build(home).is_empty(),
        "what the last build made is still there"
    );
}

/// A checkout with one cache that is old enough to go.
fn with_a_cache(home: &Path) -> PathBuf {
    fs::create_dir_all(home.join("crates/app")).unwrap();
    fs::write(home.join("crates/app/Cargo.toml"), "").unwrap();
    let git = |arguments: &[&str]| assert!(super::git(home, arguments).is_some(), "{arguments:?}");
    git(&["init", "--quiet"]);
    git(&[
        "-c",
        "user.name=dev",
        "-c",
        "user.email=dev@example.com",
        "commit",
        "--quiet",
        "--allow-empty",
        "-m",
        "first",
    ]);
    let debug = home.join("target").join("debug");
    fs::create_dir_all(debug.join(".fingerprint")).unwrap();
    let cache = debug.join("incremental").join("kangentic_board-1ab");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("part"), "12345").unwrap();
    cache
}

// runs-here: Git makes a repository in a folder of the test. What runs on the computer is made up.
#[test]
fn a_checkout_in_use_is_left_as_it_is() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let cache = with_a_cache(home);
    let build = || RunsNow::made_up(Path::new("cargo.exe"), Some(home));
    let cleaned = clean(home, "HEAD", build, true).unwrap();
    assert!(matches!(cleaned, Cleaned::InUse(_)) && cache.exists());

    let looked = clean(home, "HEAD", RunsNow::default, false).unwrap();
    let Cleaned::Took { caches, .. } = looked else {
        panic!("nothing runs there");
    };
    assert_eq!(
        caches,
        Freed {
            things: 1,
            bytes: 5
        }
    );
    assert!(cache.exists(), "it only looked");
    clean(home, "HEAD", RunsNow::default, true).unwrap();
    assert!(!cache.exists());
}

/// What lies behind a link belongs to somebody else.
// runs-here: Git makes a repository in a folder of the test. What runs on the computer is made up.
#[cfg(unix)]
#[test]
fn nothing_behind_a_link_goes() {
    use std::os::unix::fs::symlink;
    let (home, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let kept = with_a_cache(other.path());
    fs::create_dir_all(
        home.path()
            .join("target")
            .join("debug")
            .join(".fingerprint"),
    )
    .unwrap();
    symlink(
        kept.parent().unwrap(),
        home.path().join("target/debug/incremental"),
    )
    .unwrap();
    clean(home.path(), "HEAD", RunsNow::default, true).unwrap();
    assert!(kept.exists());

    let whole = tempfile::tempdir().unwrap();
    symlink(other.path().join("target"), whole.path().join("target")).unwrap();
    let cleaned = clean(whole.path(), "HEAD", RunsNow::default, true).unwrap();
    assert!(matches!(cleaned, Cleaned::NothingThere) && kept.exists());
}

#[test]
fn a_build_keeps_its_folder_from_being_cleaned() {
    let home = tempfile::tempdir().unwrap();
    let profile = home.path().join("wasm32-unknown-unknown").join("debug");
    fs::create_dir_all(profile.join(".fingerprint")).unwrap();
    let build = Locked::all(home.path()).unwrap().expect("no build has it");
    assert!(Locked::all(home.path()).unwrap().is_none());
    drop(build);
    assert!(Locked::all(home.path()).unwrap().is_some());
}

#[test]
fn a_cache_stays_while_its_crate_is_worked_on() {
    let home = tempfile::tempdir().unwrap();
    let debug = home.path().join("debug");
    fs::create_dir_all(debug.join(".fingerprint")).unwrap();
    let cache = |name: &str| debug.join("incremental").join(name);
    let names = ["kangentic_board-1ab", "kangentic_app-2cd", "rules-3ef"];
    for name in names {
        fs::create_dir_all(cache(name)).unwrap();
        fs::write(cache(name).join("part"), "12345").unwrap();
    }
    let locked = Locked::all(home.path()).unwrap().unwrap();
    let worked_on = BTreeSet::from(["kangentic_board".to_owned()]);
    let soon = SystemTime::now() + Duration::from_secs(60);
    assert_eq!(
        locked.caches(None, soon, true),
        Freed::default(),
        "nobody knows whose they are"
    );
    assert_eq!(
        locked.caches(Some(&worked_on), soon, true),
        Freed {
            things: 1,
            bytes: 5
        }
    );
    assert!(cache(names[0]).exists() && !cache(names[1]).exists() && cache(names[2]).exists());
    assert_eq!(locked.caches(Some(&worked_on), soon + DAY, true).things, 2);
}

#[test]
fn the_worktrees_are_read_from_git() {
    let list = "worktree C:/work/app\nHEAD 0123\nbranch refs/heads/main\n\nworktree C:/work/app/.w/7\nHEAD 4567\ndetached\n";
    let checkouts = Checkouts::read(list);
    assert_eq!(checkouts.main, "0123");
    assert_eq!(checkouts.folders.len(), 2);
    assert!(checkouts.folders[1].ends_with(".w/7"));
}

#[test]
fn a_crate_is_known_by_its_name_in_a_build() {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    assert_eq!(
        folder_of_crate(checkout, "crates/app/src/main.rs"),
        Some("app")
    );
    assert_eq!(
        folder_of_crate(checkout, "crates/shared/types/src/ipc.rs"),
        Some("shared/types")
    );
    assert_eq!(
        folder_of_crate(checkout, "crates/app/Cargo.toml"),
        None,
        "a new dependency is no work on it"
    );
    assert_eq!(folder_of_crate(checkout, "docs/index.md"), None);
    assert_eq!(
        name_of_crate(checkout, "app").as_deref(),
        Some("kangentic_app")
    );
    assert_eq!(name_of_crate(checkout, "not-there"), None);
}

#[test]
fn sizes_are_written_with_one_digit() {
    assert_eq!(gigabytes(0), "0.0");
    assert_eq!(gigabytes(34_960_000_000), "34.9");
}
