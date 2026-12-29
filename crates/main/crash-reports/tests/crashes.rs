//! Each way in which a program ends, tried with a real program. They run in the test container.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kangentic_crash_reports::{Kept, Kind, ProgramName, Spool};
use kangentic_run_guard::TestBox;

/// What the program had on its stack.
const OF_THE_USER: &str = "marker-title-of-a-secret-project";

/// Cargo puts it beside the folder of the tests.
fn program() -> PathBuf {
    let own = std::env::current_exe().unwrap();
    let built = own
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples");
    built.join(format!("crash{}", std::env::consts::EXE_SUFFIX))
}

fn crash(way: &str) -> (Output, Vec<Kept>) {
    TestBox::here().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let ended = Command::new(program())
        .arg(folder.path())
        .arg(way)
        .output()
        .unwrap();
    let spool = Spool::in_data_folder(folder.path());
    let kept = spool.waiting();
    let files = std::fs::read_dir(spool.folder()).into_iter().flatten();
    for file in files.map(|file| file.unwrap().path()) {
        let bytes = std::fs::read(&file).unwrap();
        for part in [&OF_THE_USER[..8], &OF_THE_USER[8..16], &OF_THE_USER[24..]] {
            let wide: Vec<u8> = part.encode_utf16().flat_map(u16::to_le_bytes).collect();
            for text in [part.as_bytes(), &wide] {
                let has_it = bytes.windows(text.len()).any(|window| window == text);
                assert!(!has_it, "{way}: {} has {part}", file.display());
            }
        }
        let name = file.extension().unwrap();
        assert!(
            name == "json" || name == "dmp",
            "{way} left {}",
            file.display()
        );
    }
    for kept in &kept {
        assert_eq!(kept.record.program, ProgramName::SearchWorker);
        assert_eq!(kept.record.build.version, "0.74.0");
        assert_eq!(kept.record.build.commit.as_deref(), Some("abc"));
    }
    (ended, kept)
}

#[cfg(target_os = "linux")]
fn signal(ended: &Output) -> Option<i32> {
    std::os::unix::process::ExitStatusExt::signal(&ended.status)
}

/// The number of the signal, once, and a dump.
#[cfg(target_os = "linux")]
fn ends_with(way: &str, expected: i32) {
    let (ended, kept) = crash(way);
    let errors = String::from_utf8_lossy(&ended.stderr);
    assert_eq!(signal(&ended), Some(expected), "{way}: {errors}");
    let kinds: Vec<_> = kept.iter().map(|kept| kept.record.kind.clone()).collect();
    assert_eq!(
        kinds,
        [Kind::Native {
            code: expected.into(),
            has_dump: true
        }],
        "{way}: {errors}"
    );
    let dump = kept[0].dump.as_deref().unwrap();
    println!("{way}: a dump of {} bytes", dump.len());
    let identity = kangentic_analytics::analytics::minidump::read_minidump_identity(dump).unwrap();
    assert_eq!(identity.crashed_version(), Some("0.74.0"));
    assert_eq!(identity.main_module(), Some("app/program/crash"));
    let others = identity
        .module_names
        .iter()
        .filter(|name| !name.starts_with(kangentic_crash_reports::OWN_FOLDER));
    assert!(others.clone().count() > 2 && others.clone().all(|name| !name.contains('/')));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs the VM"]
fn a_crash_below_rust_leaves_one_record_with_a_dump() {
    ends_with("access", 11);
    ends_with("c-library", 11);
    ends_with("full-stack", 11);
    ends_with("no-memory", 6);
    ends_with("abort", 6);
}

#[test]
#[ignore = "needs the VM"]
fn a_panic_leaves_one_record_with_its_place_and_not_its_words() {
    let (ended, kept) = crash("panic");
    assert_eq!(ended.status.code(), Some(101));
    assert_eq!(kept.len(), 1);
    let Kind::Panic {
        place: Some(place),
        ended_program,
    } = &kept[0].record.kind
    else {
        panic!("{:?}", kept[0]);
    };
    assert_eq!(place.file, "crates/main/crash-reports/examples/crash.rs");
    assert!(!ended_program);
    assert_eq!(kept[0].record.thread.as_deref(), Some("main"));
}

#[test]
#[ignore = "needs the VM"]
fn a_panic_in_a_panic_is_two_records_and_no_third_for_the_end() {
    let (_, kept) = crash("panic-in-panic");
    let ends: Vec<_> = kept
        .iter()
        .map(|kept| match &kept.record.kind {
            Kind::Panic { ended_program, .. } => *ended_program,
            kind => panic!("{kind:?}"),
        })
        .collect();
    assert_eq!(ends, [false, true]);
}

#[test]
#[ignore = "needs the VM"]
fn a_program_that_goes_on_reports_a_panic_all_the_same() {
    let (ended, kept) = crash("panic-on-a-thread");
    assert!(ended.status.success());
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].record.thread.as_deref(), Some("search"));
    let (ended, kept) = crash("a-thousand-panics");
    assert!(ended.status.success());
    let counts: Vec<_> = kept
        .iter()
        .map(|kept| (kept.is_count, kept.record.count))
        .collect();
    assert_eq!(counts.len(), 2);
    assert!(
        counts.contains(&(true, 999)) && counts.contains(&(false, 1)),
        "{counts:?}"
    );
}
