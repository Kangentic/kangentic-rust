//! The hook of a whole process, so this is a program of its own.

use std::panic::{catch_unwind, set_hook, take_hook};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use kangentic_crash_reports::{Build, Hook, Kind, ProgramName, Spool};

#[test]
fn a_panic_that_is_caught_is_written_down_with_its_place_and_the_hook_from_before_hears_it_too() {
    let heard = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&heard);
    set_hook(Box::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    }));
    let folder = tempfile::tempdir().unwrap();
    let spool = Spool::in_data_folder(folder.path());
    let build = Build {
        version: "0.74.0".to_owned(),
        commit: None,
    };
    let _hook = Hook::install(ProgramName::SearchWorker, build, spool.clone());
    let line = line!() + 1;
    let caught = catch_unwind(|| panic!("a title of the user"));
    // The rest of this test says its failures as usual.
    drop(take_hook());
    assert!(caught.is_err());
    assert_eq!(heard.load(Ordering::SeqCst), 1);

    let kept = spool.waiting();
    assert_eq!(kept.len(), 1);
    let Kind::Panic {
        place: Some(place),
        ended_program: false,
    } = &kept[0].record.kind
    else {
        panic!("{:?}", kept[0].record.kind);
    };
    assert_eq!(place.file, "crates/main/crash-reports/tests/panics.rs");
    assert_eq!(place.line, line);
    for file in std::fs::read_dir(spool.folder()).unwrap() {
        let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!text.contains("a title of the user"), "{text}");
    }
}
