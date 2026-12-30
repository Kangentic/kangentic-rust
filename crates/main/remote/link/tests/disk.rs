//! The helper's real disk, in a folder of its own. Its errors have to read as Node's do, because the app
//! tells them apart by their code.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::host_files::{Disk, FileKind, HostFiles};

fn in_folder(folder: &Path, name: &str) -> String {
    folder.join(name).to_str().unwrap().to_owned()
}

fn text_at(path: &str) -> String {
    fs::read_to_string(path).unwrap()
}

#[track_caller]
fn assert_failed<T>(answer: Result<T, RemoteError>, code: &str, message: &str) {
    let error = answer.err().unwrap();
    assert_eq!(error.message, message);
    assert_eq!(error.code.as_deref(), Some(code));
}

#[test]
fn files_are_written_read_listed_and_moved() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| in_folder(folder.path(), name);
    let disk = Disk;

    disk.make_folder(&at("one")).unwrap();
    disk.make_folders(&at("two/deep/er")).unwrap();
    assert_eq!(
        disk.facts(&at("two/deep/er")).unwrap().kind,
        FileKind::Folder
    );

    // A shorter text leaves nothing of the longer one behind.
    disk.write(&at("a.json"), b"a much longer first text", 0o600)
        .unwrap();
    disk.write(&at("a.json"), "short \u{e4}".as_bytes(), 0o600)
        .unwrap();
    assert_eq!(disk.read(&at("a.json")).unwrap(), "short \u{e4}".as_bytes());
    let facts = disk.facts(&at("a.json")).unwrap();
    assert_eq!((facts.kind, facts.size), (FileKind::File, 8));
    assert_eq!(disk.link_facts(&at("a.json")).unwrap().kind, FileKind::File);
    disk.access(&at("a.json")).unwrap();
    disk.set_mode(&at("a.json"), 0o600).unwrap();

    disk.write(&at("B"), b"", 0o600).unwrap();
    disk.write(&at("\u{e4}"), b"", 0o600).unwrap();
    let listed: Vec<(String, FileKind)> = disk
        .read_folder(folder.path().to_str().unwrap())
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name, entry.kind))
        .collect();
    let listed: Vec<(&str, FileKind)> = listed
        .iter()
        .map(|(name, kind)| (name.as_str(), *kind))
        .collect();
    // By the bytes of the names, as Node lists them on Linux.
    assert_eq!(
        listed,
        [
            ("B", FileKind::File),
            ("a.json", FileKind::File),
            ("one", FileKind::Folder),
            ("two", FileKind::Folder),
            ("\u{e4}", FileKind::File),
        ]
    );

    let real = disk.real_path(&at("one/../a.json")).unwrap();
    assert_eq!(
        Path::new(&real),
        fs::canonicalize(folder.path().join("a.json")).unwrap()
    );

    disk.hard_link(&at("a.json"), &at("second-name")).unwrap();
    disk.rename(&at("a.json"), &at("moved.json")).unwrap();
    assert_eq!(text_at(&at("moved.json")), "short \u{e4}");
    assert_eq!(text_at(&at("second-name")), "short \u{e4}");
    assert!(!Path::new(&at("a.json")).exists());

    disk.remove_file(&at("second-name")).unwrap();
    disk.remove_folder(&at("one")).unwrap();
    disk.remove_all(&at("two")).unwrap();
    disk.remove_all(&at("moved.json")).unwrap();
    disk.remove_all(&at("was-never-there")).unwrap();
    for gone in ["second-name", "one", "two", "moved.json"] {
        assert!(!Path::new(&at(gone)).exists(), "{gone} is still there");
    }
}

#[test]
fn a_refused_call_is_named_as_node_names_it_and_changes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| in_folder(folder.path(), name);
    let disk = Disk;
    let (missing, kept, full) = (at("missing"), at("kept"), at("full"));
    disk.write(&kept, b"the user's text", 0o600).unwrap();
    disk.make_folder(&full).unwrap();
    disk.write(&at("full/inside"), b"x", 0o600).unwrap();

    let gone = |call: &str| format!("ENOENT: no such file or directory, {call} '{missing}'");
    assert_failed(disk.facts(&missing), "ENOENT", &gone("stat"));
    assert_failed(disk.link_facts(&missing), "ENOENT", &gone("lstat"));
    assert_failed(disk.access(&missing), "ENOENT", &gone("access"));
    assert_failed(disk.real_path(&missing), "ENOENT", &gone("realpath"));
    assert_failed(disk.read(&missing), "ENOENT", &gone("open"));
    assert_failed(disk.open(&missing), "ENOENT", &gone("open"));
    assert_failed(disk.read_folder(&missing), "ENOENT", &gone("scandir"));
    assert_failed(disk.remove_folder(&missing), "ENOENT", &gone("rmdir"));
    assert_failed(disk.remove_file(&missing), "ENOENT", &gone("unlink"));
    let inside = at("missing/file");
    assert_failed(
        disk.write(&inside, b"x", 0o600),
        "ENOENT",
        &format!("ENOENT: no such file or directory, open '{inside}'"),
    );
    let to = at("to");
    assert_failed(
        disk.rename(&missing, &to),
        "ENOENT",
        &format!("ENOENT: no such file or directory, rename '{missing}' -> '{to}'"),
    );

    let taken = |call: &str| format!("EEXIST: file already exists, {call} '{full}'");
    assert_failed(disk.make_folder(&full), "EEXIST", &taken("mkdir"));
    let under_a_file = at("kept/child");
    assert!(disk.make_folders(&under_a_file).is_err());

    // A second name is never put over a file that has it.
    let other = at("other");
    disk.write(&other, b"new text", 0o600).unwrap();
    assert_failed(
        disk.hard_link(&other, &kept),
        "EEXIST",
        &format!("EEXIST: file already exists, link '{other}' -> '{kept}'"),
    );
    assert_eq!(text_at(&kept), "the user's text");

    // A folder with something in it stays.
    assert_failed(
        disk.remove_folder(&full),
        "ENOTEMPTY",
        &format!("ENOTEMPTY: directory not empty, rmdir '{full}'"),
    );
    assert!(disk.remove_file(&full).is_err());
    assert_eq!(text_at(&at("full/inside")), "x");
}

#[test]
fn times_are_milliseconds_since_1970() {
    let folder = tempfile::tempdir().unwrap();
    let path = in_folder(folder.path(), "aged");
    fs::write(&path, b"x").unwrap();
    let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
    let written = 1_767_225_600_000_u64;
    file.set_modified(UNIX_EPOCH + Duration::from_millis(written))
        .unwrap();
    assert_eq!(Disk.facts(&path).unwrap().modified_ms, 1_767_225_600_000.0);
    file.set_modified(UNIX_EPOCH - Duration::from_secs(1))
        .unwrap();
    assert_eq!(Disk.facts(&path).unwrap().modified_ms, -1000.0);

    let since = |time: SystemTime| time.duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0;
    let before = since(SystemTime::now());
    let now = Disk.now_ms();
    assert!(before <= now && now <= since(SystemTime::now()), "{now}");
}

#[test]
fn an_open_file_is_read_from_any_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = in_folder(folder.path(), "log");
    fs::write(&path, b"0123456789").unwrap();
    let mut file = Disk.open(&path).unwrap();
    let facts = file.facts().unwrap();
    assert_eq!((facts.kind, facts.size), (FileKind::File, 10));
    assert_eq!(file.read(7, 100).unwrap(), b"789");
    assert_eq!(file.read(2, 3).unwrap(), b"234");
    assert_eq!(file.read(10, 4).unwrap(), b"");
    assert_eq!(file.read(50, 4).unwrap(), b"");
}

/// What only the helper's own system has: links, permission bits and file numbers.
#[cfg(unix)]
mod on_the_host {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn a_link_is_told_apart_from_what_it_leads_to() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| in_folder(folder.path(), name);
        fs::create_dir(at("target")).unwrap();
        fs::write(at("target/work"), b"the user's work").unwrap();
        symlink(at("target"), at("link")).unwrap();

        assert_eq!(Disk.facts(&at("link")).unwrap().kind, FileKind::Folder);
        assert_eq!(Disk.link_facts(&at("link")).unwrap().kind, FileKind::Link);
        let listed = Disk.read_folder(folder.path().to_str().unwrap()).unwrap();
        assert_eq!(listed[0].kind, FileKind::Link);

        // Only the link goes, never what it points to.
        Disk.remove_all(&at("link")).unwrap();
        assert!(fs::symlink_metadata(at("link")).is_err());
        assert_eq!(text_at(&at("target/work")), "the user's work");

        assert_eq!(Disk.facts("/dev/null").unwrap().kind, FileKind::Other);
    }

    #[test]
    fn a_file_keeps_its_bits_and_its_number() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| in_folder(folder.path(), name);
        Disk.write(&at("secret"), b"one", 0o600).unwrap();
        assert_eq!(Disk.facts(&at("secret")).unwrap().mode, 0o600);
        // The mode is for a file that the write makes.
        Disk.write(&at("secret"), b"two", 0o644).unwrap();
        assert_eq!(Disk.facts(&at("secret")).unwrap().mode, 0o600);
        Disk.set_mode(&at("secret"), 0o700).unwrap();
        assert_eq!(Disk.facts(&at("secret")).unwrap().mode, 0o700);

        Disk.write(&at("another"), b"one", 0o600).unwrap();
        Disk.hard_link(&at("secret"), &at("same")).unwrap();
        let identity = |name: &str| Disk.facts(&at(name)).unwrap().identity;
        assert_eq!(identity("secret"), identity("same"));
        assert_ne!(identity("secret"), identity("another"));

        // What is read stays one file when another takes its name.
        let mut open = Disk.open(&at("secret")).unwrap();
        Disk.rename(&at("another"), &at("secret")).unwrap();
        assert_eq!(open.read(0, 10).unwrap(), b"two");
    }

    #[test]
    fn a_refusal_that_is_no_missing_file_is_reported() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| in_folder(folder.path(), name);
        fs::write(at("file"), b"x").unwrap();
        let below = at("file/child");
        assert_failed(
            Disk.remove_all(&below),
            "ENOTDIR",
            &format!("ENOTDIR: not a directory, rm '{below}'"),
        );
        let missing = at("missing");
        assert_failed(
            Disk.set_mode(&missing, 0o600),
            "ENOENT",
            &format!("ENOENT: no such file or directory, chmod '{missing}'"),
        );
        assert_failed(
            Disk.read(folder.path().to_str().unwrap()),
            "EISDIR",
            "EISDIR: illegal operation on a directory, read",
        );
    }
}
