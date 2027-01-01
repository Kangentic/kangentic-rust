//! The cases of `diagnostics-async-file-queue.test.ts`, over files in memory. A write is held at one step by
//! a hook, where the original's test holds a promise.

use std::collections::BTreeMap;
use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::files::{Files as _, SystemFiles};
use kangentic_diagnostics::logs::append_queue::AppendQueue;
use tokio::runtime::Runtime;

use crate::memory::MemoryFiles;

const FILE: &str = "/logs/rot.jsonl";
const ROTATED: &str = "/logs/rot.jsonl.1";

struct Disk {
    files: Arc<MemoryFiles>,
    queue: AppendQueue,
    /// Every change so far, as `mkdir /logs`.
    changes: Arc<Mutex<Vec<String>>>,
    _runtime: Runtime,
}

type OnChange = Box<dyn Fn(&str, &str) -> io::Result<()> + Send + Sync>;

impl Disk {
    fn new(on_change: Option<OnChange>) -> Self {
        let runtime = Runtime::new().unwrap();
        let changes = Arc::new(Mutex::new(Vec::new()));
        let noted = Arc::clone(&changes);
        let files = Arc::new(MemoryFiles::with_hook(move |change, path| {
            noted.lock().unwrap().push(format!("{change} {path}"));
            on_change
                .as_ref()
                .map_or(Ok(()), |on_change| on_change(change, path))
        }));
        Self {
            queue: AppendQueue::new(files.clone(), runtime.handle().clone()),
            files,
            changes,
            _runtime: runtime,
        }
    }

    fn append(&self, path: &str, line: &str) {
        self.queue.append(path, line.to_owned());
    }

    fn append_capped(&self, line: &str, max_bytes: u64) {
        self.queue
            .append_with_rotation(FILE, line.to_owned(), max_bytes);
    }

    fn append_capped_and_wait(&self, line: &str, max_bytes: u64) {
        self.append_capped(line, max_bytes);
        self.queue.wait_until_written();
    }

    fn text(&self, path: &str) -> String {
        self.files.left().remove(path).unwrap_or_default()
    }

    fn count(&self, change: &str) -> usize {
        let changes = self.changes.lock().unwrap();
        changes
            .iter()
            .filter(|noted| noted.starts_with(change))
            .count()
    }

    fn assert_left(&self, expected: &[(&str, &str)]) {
        let own = |(path, text): &(&str, &str)| ((*path).to_owned(), (*text).to_owned());
        assert_eq!(
            self.files.left(),
            expected.iter().map(own).collect::<BTreeMap<_, _>>()
        );
    }
}

/// Holds the first change called `held` until the test lets it go.
fn held_disk(held: &'static str) -> (Disk, Receiver<()>, Sender<()>) {
    let (reached, is_reached) = channel();
    let (release, released) = channel();
    let once = Mutex::new(Some((reached, released)));
    let hook = move |change: &str, _: &str| {
        let first = if change == held {
            once.lock().unwrap().take()
        } else {
            None
        };
        if let Some((reached, released)) = first {
            reached.send(()).unwrap();
            released.recv().unwrap();
        }
        Ok(())
    };
    (Disk::new(Some(Box::new(hook))), is_reached, release)
}

#[test]
fn keeps_the_order_of_each_file_and_makes_its_folder_once() {
    let disk = Disk::new(None);
    for index in 0..10 {
        disk.append("/logs/a.log", &format!("a-{index}\n"));
        disk.append("/logs/b.log", &format!("b-{index}\n"));
    }
    disk.queue.wait_until_written();
    disk.append("/logs/c.log", "c\n");
    disk.queue.wait_until_written();
    let lines = |name: &str| {
        (0..10)
            .map(|index| format!("{name}-{index}\n"))
            .collect::<String>()
    };
    disk.assert_left(&[
        ("/logs/a.log", &lines("a")),
        ("/logs/b.log", &lines("b")),
        ("/logs/c.log", "c\n"),
    ]);
    // Two files can both find the folder missing, as in the original.
    assert!(disk.count("mkdir") <= 2);
}

#[test]
fn lines_that_wait_together_are_one_write() {
    let (disk, reached, release) = held_disk("append");
    disk.append(FILE, "first\n");
    reached.recv().unwrap();
    for index in 0..5 {
        disk.append(FILE, &format!("{index}\n"));
    }
    release.send(()).unwrap();
    disk.queue.wait_until_written();
    assert_eq!(disk.count("append"), 2);
    disk.assert_left(&[(FILE, "first\n0\n1\n2\n3\n4\n")]);
}

#[test]
fn a_write_that_fails_loses_its_lines_and_nothing_else() {
    let failed = Mutex::new(false);
    let disk = Disk::new(Some(Box::new(move |change, path| {
        let is_blocked = path.starts_with("/blocker");
        let is_first = change == "append" && !std::mem::replace(&mut *failed.lock().unwrap(), true);
        if is_blocked || is_first {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    })));
    disk.append(FILE, "first\n");
    disk.queue.wait_until_written();
    disk.append(FILE, "second\n");
    disk.append("/blocker/inner/log.log", "never\n");
    disk.queue.wait_until_written();
    disk.assert_left(&[(FILE, "second\n")]);
    // The drain goes on to the next file as well.
    disk.append("/blocker/inner/log.log", "never\n");
    disk.append(FILE, "third\n");
    disk.queue.drain();
    // A write that already runs can leave the line a second time, as in the original.
    assert!(disk.text(FILE).starts_with("second\nthird\n"));
}

#[test]
fn turns_a_full_file_over() {
    let disk = Disk::new(None);
    disk.append_capped_and_wait("aaaaa", 10);
    disk.append_capped_and_wait("bbbbb", 10);
    // Exactly at the limit is not past it.
    disk.assert_left(&[(FILE, "aaaaabbbbb")]);
    disk.append_capped_and_wait("c", 10);
    disk.assert_left(&[(FILE, "c"), (ROTATED, "aaaaabbbbb")]);
    disk.append_capped_and_wait("a longer line", 10);
    disk.assert_left(&[(FILE, "a longer line"), (ROTATED, "c")]);
}

#[test]
fn a_first_line_over_the_limit_has_nothing_to_turn_over() {
    let disk = Disk::new(None);
    disk.append_capped_and_wait("aaaaaaaaaaaaaaaaaaaa", 10);
    disk.assert_left(&[(FILE, "aaaaaaaaaaaaaaaaaaaa")]);
}

#[test]
fn counts_from_the_size_on_disk_in_bytes_and_then_in_utf16_units() {
    let disk = Disk::new(None);
    disk.files
        .write(FILE, "\u{e9}\u{e9}\u{e9}\u{e9}".as_bytes())
        .unwrap();
    // 8 bytes and 2 units are 10. By units alone it would be 6.
    disk.append_capped_and_wait("\u{e9}\u{e9}", 10);
    assert_eq!(disk.count("rename"), 0);
    disk.append_capped_and_wait("x", 10);
    disk.assert_left(&[
        (FILE, "x"),
        (ROTATED, "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"),
    ]);
}

#[test]
fn a_file_that_was_deleted_is_counted_from_zero_after_a_reset() {
    let disk = Disk::new(None);
    disk.append_capped_and_wait("older-content\n", 16);
    disk.files.remove_file(FILE).unwrap();
    disk.queue.reset_rotation(FILE);
    disk.append_capped_and_wait("fresh\n", 16);
    disk.assert_left(&[(FILE, "fresh\n")]);
    assert_eq!(disk.count("rename"), 0);
}

#[test]
fn a_file_that_cannot_be_moved_is_tried_again() {
    let failed = Mutex::new(false);
    let disk = Disk::new(Some(Box::new(move |change, _| {
        let is_first = change == "rename" && !std::mem::replace(&mut *failed.lock().unwrap(), true);
        if is_first {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            Ok(())
        }
    })));
    disk.append_capped_and_wait("0123456789", 10);
    disk.append_capped_and_wait("a", 10);
    disk.assert_left(&[(FILE, "0123456789a")]);
    disk.append_capped_and_wait("b", 10);
    disk.assert_left(&[(FILE, "b"), (ROTATED, "0123456789a")]);
}

#[test]
fn the_drain_writes_what_a_write_holds_and_the_write_leaves_it() {
    for max_bytes in [None, Some(30)] {
        let (disk, reached, release) = held_disk("mkdir");
        let append = |line: &str| match max_bytes {
            Some(max_bytes) => disk.append_capped(line, max_bytes),
            None => disk.append(FILE, line),
        };
        append("first-line-xx\n");
        reached.recv().unwrap();
        append("second-line-xxxxxx\n");
        disk.queue.drain();
        let all = "first-line-xx\nsecond-line-xxxxxx\n";
        disk.assert_left(&[(FILE, all)]);
        release.send(()).unwrap();
        disk.queue.wait_until_written();
        disk.assert_left(&[(FILE, all)]);
        assert_eq!((disk.count("append"), disk.count("rename")), (1, 0));
    }
}

#[test]
fn the_drain_during_a_turn_over_leaves_nothing_to_write() {
    let (disk, reached, release) = held_disk("rename");
    disk.append_capped_and_wait("older-content\n", 20);
    disk.append_capped("batch-two-xx\n", 20);
    reached.recv().unwrap();
    disk.append_capped("batch-three\n", 20);
    disk.queue.drain();
    let all = "older-content\nbatch-two-xx\nbatch-three\n";
    disk.assert_left(&[(FILE, all)]);
    release.send(()).unwrap();
    disk.queue.wait_until_written();
    disk.assert_left(&[(ROTATED, all)]);
    assert_eq!(disk.count("append"), 2);
}

#[test]
fn a_write_that_is_under_way_can_leave_its_lines_twice_but_never_loses_them() {
    let (disk, reached, release) = held_disk("append");
    disk.append_capped("first\n", 16);
    reached.recv().unwrap();
    disk.append_capped("second\n", 16);
    disk.queue.drain();
    assert_eq!(disk.text(FILE), "first\nsecond\n");
    release.send(()).unwrap();
    disk.queue.wait_until_written();
    assert_eq!(disk.text(FILE), "first\nsecond\nfirst\n");
    // The count starts again from the size on disk, without the lines the drain took.
    disk.append_capped_and_wait("abcd\n", 16);
    disk.assert_left(&[(FILE, "abcd\n"), (ROTATED, "first\nsecond\nfirst\n")]);
}

#[test]
fn a_drain_with_nothing_waiting_writes_nothing() {
    let disk = Disk::new(None);
    disk.queue.drain();
    disk.append(FILE, "line\n");
    disk.queue.wait_until_written();
    disk.queue.drain();
    assert_eq!(disk.count("append"), 1);
}

#[test]
fn writes_to_a_real_disk() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("nested").join("app.log");
    let path = file.to_str().unwrap();
    let runtime = Runtime::new().unwrap();
    let queue = AppendQueue::new(Arc::new(SystemFiles), runtime.handle().clone());
    queue.append_with_rotation(path, "one\n".to_owned(), 4);
    queue.wait_until_written();
    queue.append_with_rotation(path, "two\n".to_owned(), 4);
    queue.wait_until_written();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "two\n");
    assert_eq!(
        std::fs::read_to_string(format!("{path}.1")).unwrap(),
        "one\n"
    );
    // A file with no limit, because a drain during a turn over leaves its lines in the other file.
    let unlimited = folder.path().join("nested").join("other.log");
    queue.append(unlimited.to_str().unwrap(), "three\n".to_owned());
    queue.drain();
    queue.wait_until_written();
    assert!(
        std::fs::read_to_string(unlimited)
            .unwrap()
            .starts_with("three\n")
    );
}
