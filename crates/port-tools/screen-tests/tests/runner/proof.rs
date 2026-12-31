//! The runner calls a wrong case failed. One that passed it would keep the screen tests green whatever the screens do, so `cargo test`
//! plays the runner on cases that have to fail. None of them opens a browser.
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::sleep;
use std::time::Duration;

use kangentic_browser_page::Check;
use serde_json::{Value, json};

use super::{Case, Chosen, File, MadeCase, Wanted, play_in, shared};
use crate::counted::present;
use crate::expect::{poll, until_it_passes, waits_out_a_toast};
use crate::steps::{and_then_always, pause, set_timeout};

/// Longer than the times of the waits below.
const TOO_LONG: Duration = Duration::from_millis(60);

const CASES: &[Case] = &[
    ("passes, and so do its waits", passes),
    ("takes what was made before", takes),
    ("panics", panics),
    ("gets it anew after one that failed", takes_a_new_one),
    ("does all, but too late", too_late),
    ("polls for what never comes", never_right),
    ("polls for what comes too late", right_too_late),
    ("waits until what is never right", never_until),
    ("waits until what is right too late", until_too_late),
    ("tries what never passes", never_passes),
    ("tries what passes too late", passes_too_late),
    ("cleans up and fails as well", two_failures),
    ("sees no result before the last case", no_line_yet),
    ("counts what it looks at, and each wait once", counts),
];

/// The first line of each failure, in the order of the cases. An empty one is a case that passes.
const FAILURES: &[&str] = &[
    "",
    "",
    "broken on purpose",
    "",
    "it did all it should, but its time was over",
    "expect.poll: wanted 2, and it was 1 after 20 ms",
    "expect.poll: wanted 1, and it was 1 after 20 ms",
    "expect.poll: still 1 after 20 ms",
    "expect.poll: only then 1 after 20 ms",
    "it did not pass in 20 ms: no such row",
    "it passed only after its 20 ms",
    "the first",
    "",
    "",
];

/// One worker takes all of these at once, so they have what one of them made.
static WRONG: File = File::sharing(CASES);
static RIGHT: File = File::free(&[("passes", || {})]);
static WITH_TOOLS: File = File::free(&[("asks for the tools", panics)]).with_tools();
/// Two that a list makes, and a time that only one of them keeps.
static MADE_CASES: File = File::made(made_cases).lasting(Duration::from_millis(300));

fn made_cases() -> Vec<MadeCase> {
    [("stays in its time", 1), ("takes longer", 310)]
        .map(|(name, time)| MadeCase::new(name, move || sleep(Duration::from_millis(time))))
        .into()
}

static MADE: AtomicUsize = AtomicUsize::new(0);

fn make() -> usize {
    assert!(MADE.load(Ordering::Relaxed) < 100);
    MADE.fetch_add(1, Ordering::Relaxed) + 1
}

fn passes() {
    assert_eq!(*shared(make), 1);
    poll(|| 1).to_be(1);
    assert_eq!(poll(|| 2).until(|seen| *seen == 2), 2);
    until_it_passes(1_000, || {});
    pause(1);
}

fn takes() {
    assert_eq!(*shared(make), 1);
}

fn panics() {
    panic!("broken on purpose");
}

fn takes_a_new_one() {
    assert_eq!(*shared(make), 2);
}

fn too_late() {
    set_timeout(20);
    sleep(TOO_LONG);
}

fn never_right() {
    poll(|| 1).timeout(20).pauses(&[5]).to_be(2);
}

fn late_one() -> u8 {
    sleep(TOO_LONG);
    1
}

fn right_too_late() {
    poll(late_one).timeout(20).to_be(1);
}

fn never_until() {
    poll(|| 1).timeout(20).pauses(&[5]).until(|seen| *seen == 2);
}

fn until_too_late() {
    poll(late_one).timeout(20).until(|seen| *seen == 1);
}

fn never_passes() {
    until_it_passes(20, || panic!("no such row"));
}

fn passes_too_late() {
    until_it_passes(20, || sleep(TOO_LONG));
}

fn two_failures() {
    and_then_always::<()>(|| panic!("the first"), || panic!("the second"));
}

fn no_line_yet() {
    assert!(!folder().join("cases.jsonl").exists());
}

/// Claims of each kind, and more of them inside the waits, which look several times.
fn counts() {
    assert!(present(Some(true), "answer"));
    assert_ne!(1, 2);
    let mut turn = 0;
    let read = || {
        turn += 1;
        assert!(turn < 100);
        turn
    };
    poll(read).pauses(&[1]).until(|turn| {
        assert!(*turn < 100);
        *turn == 3
    });
    poll(|| present(Some(1), "answer")).to_be(1);
    until_it_passes(1_000, || {
        assert_eq!(poll(|| 1).until(|seen| *seen == 1), 1);
    });
    // Counting goes on after a wait.
    assert_eq!(turn, 3);
}

/// Each way to wait until a toast is gone, and what looks like one.
fn prove_toasts() {
    let toast = r#"internal:testid=[data-testid="toast"s]"#;
    for selector in [
        toast,
        "[data-testid='toast']",
        r#"internal:testid=[data-testid="toast-title"s]"#,
        r#"css=p >> internal:or="internal:testid=[data-testid=\"toast\"s]""#,
    ] {
        assert!(
            waits_out_a_toast(selector, &Check::Hidden, false),
            "{selector}"
        );
    }
    for (check, is_not) in [
        (Check::Count(0), false),
        (Check::Texts(Vec::new()), false),
        (Check::Visible, true),
        (Check::Attached, true),
    ] {
        assert!(waits_out_a_toast(toast, &check, is_not), "{check:?}");
        assert!(!waits_out_a_toast(toast, &check, !is_not), "{check:?}");
    }
    assert!(!waits_out_a_toast(toast, &Check::Count(1), false));
    for selector in [
        r#"internal:testid=[data-testid="toasts"s]"#,
        r#"internal:testid=[data-testid="notify-channel-onAgentIdle-toast"s]"#,
    ] {
        assert!(
            !waits_out_a_toast(selector, &Check::Hidden, false),
            "{selector}"
        );
    }
}

fn folder() -> PathBuf {
    std::env::temp_dir().join(format!("screen-tests-proof-{}", std::process::id()))
}

fn run(file: &'static File, output: PathBuf) -> bool {
    let wanted = Wanted {
        spec: "ui/runner_proof.rs".to_owned(),
        text: json!(""),
    };
    play_in(&[Chosen::new(wanted, file)], output, 1)
}

pub fn prove() {
    prove_toasts();
    let output = folder();
    // There is one only when a run before had the same number and ended halfway.
    let _ = fs::remove_dir_all(&output);
    println!("The runner, on cases that have to fail:");
    assert!(
        !run(&WRONG, output.clone()),
        "a run with failed cases is no pass"
    );

    let line = fs::read_to_string(output.join("cases.jsonl")).expect("the results");
    let line: Value = serde_json::from_str(&line).expect("one line for the one file");
    let cases = line["cases"].as_array().expect("its cases");
    assert_eq!(cases.len(), FAILURES.len());
    for (place, (case, wanted)) in cases.iter().zip(FAILURES).enumerate() {
        let name = CASES[place].0;
        let error = case["errors"][0].as_str().unwrap_or_default();
        let status = if wanted.is_empty() {
            "passed"
        } else {
            "failed"
        };
        assert_eq!(case["status"], status, "{name}: {error}");
        assert_eq!(error.lines().next().unwrap_or_default(), *wanted, "{name}");
        let kept = output
            .join("failures")
            .join(format!("runner_proof-{}.json", place + 1));
        assert_eq!(
            kept.exists(),
            !wanted.is_empty(),
            "{name}: what is kept of a failure"
        );
    }
    let last = cases.last().expect("the case that counts");
    assert_eq!(
        last["counted"],
        json!({ "poll": 2, "toPass": 1, "value": 4 })
    );
    // It made what the cases share, which has a claim of its own.
    assert_eq!(cases[3]["counted"], json!({ "value": 1 }));
    let said = cases[2]["errors"][0].as_str().unwrap_or_default();
    assert!(
        said.contains("\nat proof.rs:"),
        "no line of the case: {said}"
    );

    assert!(
        run(&RIGHT, output.join("right")),
        "a run with no failed case is a pass"
    );
    let without = output.join("without");
    assert!(
        run(&WITH_TOOLS, without.clone()),
        "a program without the tools fails no case that needs them"
    );
    let line = fs::read_to_string(without.join("cases.jsonl")).expect("the results");
    let line: Value = serde_json::from_str(&line).expect("one line for the one file");
    assert_eq!(line["cases"][0]["status"], "skipped");
    assert_eq!(MADE_CASES.names(), ["stays in its time", "takes longer"]);
    let made = output.join("made");
    assert!(!run(&MADE_CASES, made.clone()), "one of them is too late");
    let line = fs::read_to_string(made.join("cases.jsonl")).expect("the results");
    let line: Value = serde_json::from_str(&line).expect("one line for the one file");
    assert_eq!(line["cases"][0]["status"], "passed");
    assert_eq!(line["cases"][1]["name"], "takes longer");
    assert_eq!(line["cases"][1]["status"], "failed");
    // What stays behind is a few small files in the folder for temporary ones.
    let _ = fs::remove_dir_all(&output);
}
