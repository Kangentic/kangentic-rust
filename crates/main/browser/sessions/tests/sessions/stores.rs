//! What a project keeps on disk about its panes.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use kangentic_browser_sessions::drive::drive_queue::GuestBusyError;
use kangentic_browser_sessions::pane::annotation_drafts::{
    AnnotationError, annotation_capture_path, annotation_owner_segment, normalize_annotation_draft,
    parse_annotation_draft,
};
use kangentic_browser_sessions::pane::pane_reasons::{BrowserPaneReason, PaneReasons};
use kangentic_browser_sessions::registry::state_files::{
    BrowserUrlStore, CommandTerminalBrowserStore, StateFiles, to_command_terminal_browser_state,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::BrowserPaneOpenPurpose;
use serde_json::{Value, json};

use crate::cases;

/// Files in memory, named as the recordings name them.
pub struct MemoryFiles(Mutex<BTreeMap<String, String>>);

impl MemoryFiles {
    pub fn with(files: &BTreeMap<String, String>) -> Arc<Self> {
        Arc::new(Self(Mutex::new(files.clone())))
    }

    fn all(&self) -> BTreeMap<String, String> {
        self.0.lock().unwrap().clone()
    }
}

fn name_of(file: &Path) -> String {
    file.to_str().unwrap().replace('\\', "/")
}

impl StateFiles for MemoryFiles {
    fn read(&self, file: &Path) -> Option<String> {
        self.0.lock().unwrap().get(&name_of(file)).cloned()
    }

    fn write_json(&self, file: &Path, value: &Value, _source: &'static str) {
        let text = format!("{}\n", js::stringify_pretty(value));
        self.0.lock().unwrap().insert(name_of(file), text);
    }
}

fn text(step: &Value, index: usize) -> &str {
    step[index].as_str().unwrap()
}

fn walk_urls(files: &Arc<MemoryFiles>, steps: &[Value]) -> Value {
    let store = BrowserUrlStore::new(files.clone());
    let project = Path::new("/repo");
    let answers = steps.iter().map(|step| match text(step, 0) {
        "read" => Value::Object(store.read(project)),
        "get" => json!(store.get(project, text(step, 1))),
        "set" => {
            store.set(project, text(step, 1), text(step, 2));
            Value::Null
        }
        "clear" => {
            store.clear(project, text(step, 1));
            Value::Null
        }
        "prune" => {
            let active: HashSet<String> = serde_json::from_value(step[1].clone()).unwrap();
            store.prune(project, &active);
            Value::Null
        }
        other => panic!("no step {other}"),
    });
    answers.collect()
}

#[test]
fn keeps_each_owners_page() {
    for case in cases("browser-url-store") {
        let files = MemoryFiles::with(case.files());
        case.assert_returns(&walk_urls(&files, &case.argument::<Vec<Value>>(0)));
        case.assert_files(&files.all());
    }
    let steps = [
        json!(["read"]),
        json!(["clear", "gone"]),
        json!(["set", "task-9", "nine"]),
        json!(["read"]),
    ];
    for case in cases("browser-url-store-file") {
        let files = MemoryFiles::with(case.files());
        case.assert_returns(&walk_urls(&files, &steps));
        case.assert_files(&files.all());
    }
}

#[test]
fn keeps_each_command_terminals_layout() {
    for case in cases("to-command-terminal-state") {
        case.assert_returns(&to_command_terminal_browser_state(
            &case.argument::<Value>(0),
        ));
    }
    for case in cases("command-terminal-store") {
        let files = MemoryFiles::with(case.files());
        let store = CommandTerminalBrowserStore::new(files.clone());
        let project = Path::new("/repo");
        let steps = case.argument::<Vec<Value>>(1);
        let answers = steps.iter().map(|step| match text(step, 0) {
            "get" => json!(store.get(project, text(step, 1))),
            "set" => {
                let state = serde_json::from_value(step[2].clone()).unwrap();
                store.set(project, text(step, 1), &state);
                Value::Null
            }
            "clear" => {
                store.clear(project, text(step, 1));
                Value::Null
            }
            other => panic!("no step {other}"),
        });
        case.assert_returns(&answers.collect::<Vec<Value>>());
        case.assert_files(&files.all());
    }
}

#[test]
fn names_the_folder_of_a_draft() {
    for case in cases("annotation-owner-segment") {
        case.assert_result(&annotation_owner_segment(&case.argument::<String>(0)));
    }
    for case in cases("annotation-capture-path") {
        let path = annotation_capture_path(
            Path::new("/repo"),
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        );
        case.assert_result::<_, AnnotationError>(&path.map(|path| name_of(&path)));
    }
}

#[test]
fn reads_only_what_the_pane_can_draw() {
    for case in cases("normalize-annotation-draft") {
        case.assert_returns(&normalize_annotation_draft(&case.argument::<Value>(0)));
    }
    for case in cases("parse-annotation-draft") {
        case.assert_returns(&parse_annotation_draft(&case.argument::<String>(0)));
    }
}

/// The original cuts a page's HTML after 800 units, which can leave half of an emoji. It writes that as an
/// escape and reads it again. A recording cannot hold one.
#[test]
fn reads_a_draft_with_half_an_emoji() {
    let read = |html: &str| {
        let text = r#"{"version":1,"activeId":"a","annotations":[{"id":"a","note":"C:\\ud83d","url":"u","captureId":null,
            "items":[{"id":"i","kind":"element","element":{"selector":"p","tagName":"p","classes":[],"ancestors":[],
            "computedStyles":{},"outerHTML":"@","rect":{"x":0,"y":0,"width":1,"height":1}}}]}]}"#;
        let draft = parse_annotation_draft(&text.replace('@', html))?;
        let annotation = &draft["annotations"][0];
        assert_eq!(annotation["note"], "C:\\ud83d", "no escape of a character");
        Some(
            annotation["items"][0]["element"]["outerHTML"]
                .as_str()?
                .to_owned(),
        )
    };
    for (html, expected) in [
        (r"<p>\ud83d", "<p>\u{FFFD}"),
        (
            r"\ude00\n\ud83d\ud83d\ude00\u0041",
            "\u{FFFD}\n\u{FFFD}\u{1F600}A",
        ),
        (r"\ud83d\u0041\\\ud83d", "\u{FFFD}A\\\u{FFFD}"),
    ] {
        assert_eq!(read(html).as_deref(), Some(expected), "{html}");
    }
    assert_eq!(read(r"\q\ud83d"), None);
}

#[test]
fn keeps_a_reason_on_one_line_and_forgets_it_with_its_session() {
    let reasons = PaneReasons::default();
    let give = |owner: &str, reason: &str, session: Option<&str>| {
        reasons.set(
            owner,
            BrowserPaneReason {
                purpose: BrowserPaneOpenPurpose::OwnWork,
                reason: reason.to_owned(),
                session_id: session.map(str::to_owned),
            },
        );
    };
    let words = |owner: &str| reasons.get(owner).map(|value| value.reason);
    for case in cases("pane-reason") {
        give("task-1", &case.argument::<String>(0), None);
        case.assert_returns(&words("task-1"));
    }

    give("task-a", "one", Some("sess-a"));
    give("task-b", "two", Some("sess-b"));
    give("task-c", "three", None);
    reasons.clear_for_session("sess-a");
    assert_eq!(words("task-a"), None);
    assert_eq!(words("task-b").as_deref(), Some("two"));
    reasons.clear("task-c");
    assert_eq!(words("task-c"), None);
}

#[test]
fn says_what_a_call_waited_for() {
    for case in cases("guest-busy") {
        let error = GuestBusyError {
            waited_ms: case.argument(0),
            body_started: case.argument(1),
        };
        case.assert_returns(&error.to_string());
    }
}
