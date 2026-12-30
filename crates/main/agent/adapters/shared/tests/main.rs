//! What the adapters share, with the real disk in a folder of its own.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::fs;
use std::time::{Duration, UNIX_EPOCH};

use kangentic_agent_adapters_shared::antigravity_qwen::js::in_order;
use kangentic_agent_adapters_shared::antigravity_qwen::spawn::system_birth_time;
use kangentic_agent_adapters_shared::claude_droid_warp::{HomeDisk, Machine as HomeMachine};
use kangentic_agent_adapters_shared::codex_aider::machine::Machine;
use kangentic_agent_adapters_shared::copilot_kimi_cursor::FileTimes;
use kangentic_agent_adapters_shared::gemini_grok::disk::remove_tree_when_free;
use kangentic_agent_adapters_shared::opencode_goose::paging::{Extents, MessageKey};
use kangentic_agent_adapters_shared::{claude_kilo_ollama, copilot_kimi_cursor, gemini_grok};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use serde_json::json;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

fn path_in(folder: &tempfile::TempDir, name: &str) -> String {
    folder.path().join(name).to_string_lossy().into_owned()
}

#[test]
fn the_computer_of_the_app_reads_its_own_disk() {
    let folder = folder();
    let file = path_in(&folder, "settings.json");
    fs::write(&file, "kept").unwrap();
    let home = folder.path().to_string_lossy().into_owned();
    let machine = Machine::system(home.clone(), home.clone());
    assert_eq!(machine.disk.read_text(&file).unwrap(), "kept");
    assert_eq!(machine.platform, Platform::current());
    assert_eq!((machine.home, machine.temp), (home.clone(), home));
}

#[tokio::test]
async fn hands_back_what_the_work_on_the_disk_gave() {
    let machine = Machine::system("home", "temp");
    assert_eq!(
        machine.blocking(|machine| machine.home.clone()).await,
        "home"
    );
    assert_eq!(claude_kilo_ollama::blocking(|| 1).await, 1);
    assert_eq!(copilot_kimi_cursor::blocking(|| 2).await, 2);
    assert_eq!(gemini_grok::blocking(|| 3).await, 3);
}

/// A fault in the work is not lost: it reaches the one who waits.
#[tokio::test]
async fn hands_on_a_panic_of_the_work() {
    let waits = [
        tokio::spawn(async {
            let machine = Machine::system("home", "temp");
            machine.blocking::<()>(|_| panic!("the work broke")).await;
        }),
        tokio::spawn(async {
            let machine = HomeMachine::system("home");
            machine.blocking::<()>(|_| panic!("the work broke")).await;
        }),
        tokio::spawn(claude_kilo_ollama::blocking::<()>(|| {
            panic!("the work broke")
        })),
        tokio::spawn(copilot_kimi_cursor::blocking::<()>(|| {
            panic!("the work broke")
        })),
        tokio::spawn(gemini_grok::blocking::<()>(|| panic!("the work broke"))),
    ];
    for wait in waits {
        assert!(wait.await.unwrap_err().is_panic());
    }
}

#[test]
fn copies_to_a_new_file_and_never_over_one() {
    let folder = folder();
    let (from, to) = (path_in(&folder, "from"), path_in(&folder, "to"));
    fs::write(&from, "new").unwrap();
    SystemFiles.copy_new(&from, &to).unwrap();
    assert_eq!(fs::read_to_string(&to).unwrap(), "new");
    fs::write(&from, "newer").unwrap();
    assert!(SystemFiles.copy_new(&from, &to).is_err());
    assert_eq!(fs::read_to_string(&to).unwrap(), "new");
}

/// A folder opens as a file on Linux and macOS, and then cannot be copied.
#[cfg(unix)]
#[test]
fn leaves_no_half_copy_behind() {
    let folder = folder();
    let (from, to) = (path_in(&folder, "from"), path_in(&folder, "to"));
    fs::create_dir(&from).unwrap();
    assert!(SystemFiles.copy_new(&from, &to).is_err());
    assert!(!std::path::Path::new(&to).exists());
}

#[test]
fn marks_a_file_as_changed_at_the_time_it_is_given() {
    let folder = folder();
    let file = path_in(&folder, "session");
    fs::write(&file, "x").unwrap();
    SystemFiles.set_changed_ms(&file, 1_000_000_000).unwrap();
    let changed = fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(changed, UNIX_EPOCH + Duration::from_secs(1_000_000));
}

#[test]
fn says_when_a_file_was_made_where_the_disk_keeps_that() {
    let folder = folder();
    let file = path_in(&folder, "session");
    fs::write(&file, "x").unwrap();
    let kept = fs::metadata(&file).unwrap().created().ok();
    let expected = kept.map(|made| made.duration_since(UNIX_EPOCH).unwrap().as_secs_f64() * 1000.0);
    let read = system_birth_time();
    assert_eq!(read(&file), expected);
    assert_eq!(read(&path_in(&folder, "absent")), None);
}

/// Windows removes no file that a program holds open. The CLI of a run may hold its own for a moment after its end.
#[cfg(windows)]
#[test]
fn removes_a_tree_once_its_files_are_free_and_gives_up_after_a_while() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let folder = folder();
    let (run, file) = (path_in(&folder, "run"), path_in(&folder, "run/log"));
    fs::create_dir(&run).unwrap();
    fs::write(&file, "x").unwrap();
    let held = || {
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap()
    };

    let never_free = held();
    remove_tree_when_free(&SystemFiles, &run);
    assert!(fs::exists(&file).unwrap());
    drop(never_free);

    let free_soon = held();
    let frees = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        drop(free_soon);
    });
    remove_tree_when_free(&SystemFiles, &run);
    assert!(!fs::exists(&run).unwrap());
    frees.join().unwrap();
}

/// A path below a file is removed by no try. It waits between the tries as Node does, and then gives up.
#[cfg(unix)]
#[test]
fn gives_up_on_a_tree_that_cannot_be_removed() {
    let folder = folder();
    let file = path_in(&folder, "log");
    fs::write(&file, "x").unwrap();
    let start = std::time::Instant::now();
    remove_tree_when_free(&SystemFiles, &path_in(&folder, "log/below"));
    assert!(start.elapsed() >= Duration::from_millis(600));
    assert!(fs::exists(&file).unwrap());
}

#[test]
fn orders_the_members_of_objects_in_a_list_as_javascript_does() {
    let ordered = in_order(json!([{ "b": 1, "2": 0 }]));
    assert_eq!(ordered.to_string(), r#"[{"2":0,"b":1}]"#);
}

#[derive(PartialEq)]
struct Numbered(usize);

impl MessageKey for Numbered {
    const END_CURSOR: &'static str = "end";

    fn cursor(&self) -> String {
        self.0.to_string()
    }

    fn from_cursor(cursor: &str) -> Option<Self> {
        cursor.parse().ok().map(Self)
    }
}

#[test]
fn a_span_that_ends_before_it_starts_holds_nothing() {
    let extents = Extents::new([(Numbered(1), 10), (Numbered(2), 5)]);
    assert_eq!(extents.span(0, 2), 15);
    assert_eq!(extents.span(2, 1), 0);
    assert_eq!(extents.span(1, 1), 0);
}
