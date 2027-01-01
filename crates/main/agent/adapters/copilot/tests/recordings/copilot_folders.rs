//! What the app does with whole folders of Copilot's, and with the time of a file. The recorder's disk copies no
//! folder and has one time for all files, so these are the cases of the original's own tests.

use std::io::ErrorKind;

use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget, SshCliPlace};
use kangentic_agent_common::files::Files;
use kangentic_agent_copilot::copilot::*;
use kangentic_agent_copilot::{SpawnCommandOptions, TranscriptSource};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_domain::conversation::build_results_by_use_id;
use kangentic_shared_types::{
    PermissionMode, TranscriptBlock, TranscriptEntry, TranscriptPageDirection,
    TranscriptPageUnavailableReason,
};
use serde_json::{Value, json};

use crate::computer::{Computer, LINUX, SetClock, WINDOWS, ubuntu};
use crate::each_case;
use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::outside::logged;

const ID: &str = "11111111-2222-4333-8444-555555555555";
const SESSIONS: &str = "C:/p/.kangentic/sessions";
const OWN_HOME: &str = "/home/dev/.copilot";
/// `.seeding-` and what follows it, where a copy is made.
const STAGING: &str = "C:/p/.kangentic/sessions/record-9/copilot-config/.seeding-*";
const LATER_MS: i64 = RECORDED_AT_MS + 60_000;
/// The original checks an id before it reaches a path.
const UNSAFE_IDS: [&str; 4] = ["../escape", "..", ".", "nested/child"];

fn home_of(record: &str) -> String {
    format!("{SESSIONS}/{record}/copilot-config")
}

fn session_in(home: &str) -> String {
    format!("{home}/session-state/{ID}")
}

/// A folder of a launch with the session in it.
fn put_session(disk: &FakeDisk, record: &str, text: &str, changed_at_ms: i64) -> String {
    let folder = session_in(&home_of(record));
    disk.put_at(&format!("{folder}/events.jsonl"), text, changed_at_ms, 1);
    disk.put(&format!("{folder}/checkpoints/index.md"), "checkpoint");
    folder
}

struct Seeding {
    computer: Computer,
}

impl Seeding {
    fn on(platform: Platform) -> Self {
        let computer = Computer::new(platform, FakeDisk::default()).at(SetClock::at(LATER_MS));
        Self { computer }
    }

    fn disk(&self) -> &FakeDisk {
        &self.computer.disk
    }

    /// Resumes the session as `record-9`, and answers with the lines of the log.
    fn seed(&self, id: &str, place: Option<&CliPlace>) -> Vec<String> {
        let (machine, home) = (&self.computer.machine, home_of("record-9"));
        logged(|| seed_resumed_session_state(machine, &home, id, SESSIONS, place)).1
    }

    /// The conversation the new launch has.
    fn seeded(&self) -> Option<String> {
        self.disk().files().remove(&format!(
            "{}/events.jsonl",
            session_in(&home_of("record-9"))
        ))
    }

    /// Whether a copy that was not finished is still there.
    fn has_staging(&self) -> bool {
        self.disk()
            .files()
            .keys()
            .any(|path| path.contains(".seeding-"))
    }
}

/// `seedResumedSessionState` of `copilot-session-state.test.ts`
#[test]
fn brings_a_session_into_the_launch_that_resumes_it() {
    let seeding = Seeding::on(LINUX);
    let disk = seeding.disk();
    let own = format!("{OWN_HOME}/session-state/{ID}/events.jsonl");
    disk.put(&own, "own");
    let older = put_session(disk, "record-1", "older", 1_000_000);
    let newer = put_session(disk, "record-2", "newer", 2_000_000);
    disk.put_folder(&session_in(&home_of("record-3")));
    let before = disk.files();
    assert!(seeding.seed(ID, None).is_empty());
    assert_eq!(seeding.seeded().as_deref(), Some("newer"));
    let target = session_in(&home_of("record-9"));
    let files = disk.files();
    assert_eq!(
        files[&format!("{target}/checkpoints/index.md")],
        "checkpoint"
    );
    // Every source stays, and nothing else is made.
    assert!(before.iter().all(|(path, text)| files[path] == *text));
    assert_eq!(files.len(), before.len() + 2);
    // The copy is the newest now, so it is what is read and what the next launch goes on with.
    let changed = |folder: &str| {
        disk.stat(&format!("{folder}/events.jsonl"))
            .unwrap()
            .modified_ns
    };
    assert_eq!(changed(&target), i128::from(LATER_MS) * 1_000_000);
    let located = |reported| {
        let worktree = "C:/p/.kangentic/worktrees/task-1";
        locate_copilot_events_file(&seeding.computer.machine, ID, worktree, None, reported)
    };
    assert_eq!(located(None), Some(format!("{target}/events.jsonl")));
    let reported = format!("{older}/events.jsonl");
    assert_eq!(located(Some(&reported)), Some(reported.clone()));
    let folders = |exclude| kangentic_session_folders(disk, LINUX, SESSIONS, ID, exclude);
    let empty = session_in(&home_of("record-3"));
    assert_eq!(
        folders(None),
        [target, newer.clone(), older.clone(), empty.clone()]
    );
    assert_eq!(folders(Some(&home_of("record-9"))), [newer, older, empty]);
}

/// The recording has one time for all, so the order of folders without a conversation is only told apart here.
#[test]
fn takes_the_time_of_the_folder_where_there_is_no_conversation() {
    let disk = FakeDisk::default();
    let folders = [
        ("record-1", 1_000),
        ("record-2", 3_000),
        ("record-3", 2_000),
    ]
    .map(|(record, time)| {
        let folder = session_in(&home_of(record));
        disk.put_folder(&folder);
        disk.put_folder_time(&folder, time);
        folder
    });
    let [first, second, third] = folders;
    assert_eq!(
        kangentic_session_folders(&disk, LINUX, SESSIONS, ID, None),
        [second, third, first]
    );
}

/// A resume through `buildCommand`. On a host the copy is the relay's to make.
#[test]
fn a_launch_that_resumes_brings_its_session() {
    let host = CliPlace::Ssh(SshCliPlace {
        host_id: "host-1".to_owned(),
        home: "/home/dev".to_owned(),
        shell_name: "bash".to_owned(),
        local_home: r"C:\hosts\host-1\home".to_owned(),
        roots: Vec::new(),
        linux_cli_path: None,
        files: None,
    });
    for (platform, place, resume, text) in [
        (LINUX, None, true, Some("whole")),
        (LINUX, None, false, None),
        (WINDOWS, Some(ubuntu()), true, Some("whole")),
        (WINDOWS, Some(host), true, None),
    ] {
        let seeding = Seeding::on(platform);
        put_session(seeding.disk(), "record-1", "whole", 1_000_000);
        let adapter = CopilotAdapter::new(seeding.computer.services());
        let options = SpawnCommandOptions {
            session_id: Some(ID.to_owned()),
            resume,
            events_output_path: Some(format!("{SESSIONS}/record-9/events.jsonl")),
            cli_target: place.map(|place| CliTarget::new(place, "/usr/bin/copilot")),
            ..SpawnCommandOptions::new("copilot", "C:/p", PermissionMode::Default)
        };
        adapter.build_command(&options).unwrap();
        assert_eq!(seeding.seeded().as_deref(), text);
    }
}

/// The original copies a link as a link. Here a file it leads to is copied, and nothing else, so that a link that
/// leads back does not copy for ever.
#[test]
fn copies_no_folder_a_link_leads_to() {
    let seeding = Seeding::on(LINUX);
    let disk = seeding.disk();
    let source = put_session(disk, "record-1", "whole", 1_000_000);
    disk.put("/elsewhere/notes.md", "notes");
    disk.put_link(&format!("{source}/notes.md"), "/elsewhere/notes.md");
    disk.put_link(&format!("{source}/folder"), "/elsewhere");
    disk.put_link(&format!("{source}/back"), &source);
    disk.put_link(&format!("{source}/nowhere"), "/none");
    assert!(seeding.seed(ID, None).is_empty());
    let target = session_in(&home_of("record-9"));
    let files = disk.files();
    let copied = files.keys().filter_map(|path| path.strip_prefix(&target));
    assert_eq!(
        copied.collect::<Vec<_>>(),
        ["/checkpoints/index.md", "/events.jsonl", "/notes.md"]
    );
}

#[test]
fn brings_a_session_from_the_home_of_its_own_place() {
    for (platform, place, text) in [
        (LINUX, None, Some("own")),
        (WINDOWS, Some(ubuntu()), Some("distro")),
        (WINDOWS, None, None),
    ] {
        let seeding = Seeding::on(platform);
        for (home, text) in [
            (OWN_HOME, "own"),
            ("//wsl.localhost/Ubuntu/home/dev/.copilot", "distro"),
        ] {
            seeding
                .disk()
                .put(&format!("{}/events.jsonl", session_in(home)), text);
        }
        assert!(seeding.seed(ID, place.as_ref()).is_empty());
        assert_eq!(seeding.seeded().as_deref(), text);
    }
}

#[test]
fn leaves_what_it_may_not_copy() {
    // The launch has the session already.
    let seeding = Seeding::on(LINUX);
    put_session(seeding.disk(), "record-9", "own", 1_000_000);
    put_session(seeding.disk(), "record-1", "other", 2_000_000);
    let writes = seeding.disk().count("write");
    assert!(seeding.seed(ID, None).is_empty());
    assert_eq!(seeding.seeded().as_deref(), Some("own"));
    assert_eq!(seeding.disk().count("write"), writes);

    for id in UNSAFE_IDS {
        let seeding = Seeding::on(LINUX);
        let source = format!("{}/session-state/{id}/events.jsonl", home_of("record-1"));
        seeding.disk().put(&source, "escaped");
        assert!(seeding.seed(id, None).is_empty());
        assert_eq!(seeding.disk().files().len(), 1);
        assert!(!seeding.disk().exists(&format!("{SESSIONS}/record-9")));
        let machine = &seeding.computer.machine;
        assert_eq!(
            locate_copilot_events_file(machine, id, "C:/p", None, None),
            None
        );
    }

    // Only `.kangentic/sessions` holds launches of the app.
    let computer = Computer::new(LINUX, FakeDisk::default());
    let source = session_in("/scratch/record-1/copilot-config");
    computer.disk.put(&format!("{source}/events.jsonl"), "x");
    let home = "/scratch/record-2/copilot-config";
    seed_resumed_session_state(&computer.machine, home, ID, "/scratch", None);
    assert_eq!(computer.disk.files().len(), 1);
}

#[test]
fn says_that_a_session_starts_empty_when_its_copy_failed() {
    let empty = |lines: &[String]| {
        assert_eq!(lines.len(), 1);
        let start = "[copilot] could not bring session 11111111 into its new config home; it resumes empty: ";
        assert!(lines[0].starts_with(start), "{}", lines[0]);
    };
    let with_source = |platform| {
        let seeding = Seeding::on(platform);
        put_session(seeding.disk(), "record-1", "whole", 1_000_000);
        seeding
    };

    // How often a rename is refused, how often it is tried, and whether it went through.
    for (platform, kind, refused, tried, is_seeded) in [
        (LINUX, ErrorKind::CrossesDevices, 1, 1, false),
        (LINUX, ErrorKind::PermissionDenied, 1, 1, false),
        (WINDOWS, ErrorKind::CrossesDevices, 1, 1, false),
        (WINDOWS, ErrorKind::PermissionDenied, 2, 3, true),
        (WINDOWS, ErrorKind::PermissionDenied, 3, 3, false),
    ] {
        let seeding = with_source(platform);
        seeding
            .disk()
            .fail_times("rename", STAGING, kind, Some(refused));
        let lines = seeding.seed(ID, None);
        assert_eq!(seeding.disk().count("rename"), tried);
        assert_eq!(seeding.seeded().is_some(), is_seeded);
        assert!(!seeding.has_staging());
        if is_seeded {
            assert!(lines.is_empty());
        } else {
            empty(&lines);
        }
    }

    // A copy that stopped halfway leaves nothing, and the next one is whole.
    let seeding = with_source(LINUX);
    let halfway = format!("{STAGING}/events.jsonl");
    seeding
        .disk()
        .fail_times("write", &halfway, ErrorKind::StorageFull, Some(1));
    empty(&seeding.seed(ID, None));
    assert!(seeding.seeded().is_none() && !seeding.has_staging());
    assert!(seeding.seed(ID, None).is_empty());
    assert_eq!(seeding.seeded().as_deref(), Some("whole"));

    // `keeps the session in place and does not say it resumes empty when only the restamp fails`
    let seeding = with_source(LINUX);
    let events = format!("{}/events.jsonl", session_in(&home_of("record-9")));
    seeding
        .disk()
        .fail("touch", &events, ErrorKind::PermissionDenied);
    let lines = seeding.seed(ID, None);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with(
        "[copilot] brought session 11111111 into its new config home but could not restamp its event log: "
    ));
    assert_eq!(seeding.seeded().as_deref(), Some("whole"));
}

/// `copilot-project-relocation.test.ts`
#[test]
fn moves_the_sessions_of_a_project_with_it() {
    for (fixture, platform) in [
        ("copilot-relocate-linux", LINUX),
        ("copilot-relocate-win32", WINDOWS),
    ] {
        each_case(fixture, |case| {
            let computer = Computer::of(platform, case);
            let [from, to]: [String; 2] = [case.argument(0), case.argument(1)];
            let ((), lines) =
                logged(|| migrate_copilot_project_data(&computer.machine, &from, &to));
            assert!(lines.is_empty(), "{lines:?}");
            case.assert_files(&computer.disk.files());
        });
    }
    let computer = Computer::new(LINUX, FakeDisk::default());
    let disk = &computer.disk;
    let at = |session: &str| format!("{OWN_HOME}/session-state/{session}/workspace.yaml");
    let in_launch = "/new/.kangentic/sessions/r1/copilot-config/session-state/k/workspace.yaml";
    let cases = [
        (
            at("whole"),
            "id: a\ncwd: /old\ngit_root: /old\nrepository: Owner/repo\nbranch: main\n",
            "id: a\ncwd: /new\ngit_root: /new\nrepository: Owner/repo\nbranch: main\n",
        ),
        (
            at("worktree"),
            "cwd: /old/.kangentic/worktrees/x\n",
            "cwd: /new/.kangentic/worktrees/x\n",
        ),
        (at("other"), "cwd: /other\n", "cwd: /other\n"),
        (at("sibling"), "cwd: /old2\n", "cwd: /old2\n"),
        (at("quoted"), "cwd: \"/old\"\n", "cwd: \"/new\"\n"),
        (in_launch.to_owned(), "cwd: /old\n", "cwd: /new\n"),
    ];
    for (path, before, _) in &cases {
        disk.put(path, before);
    }
    disk.put(&format!("{OWN_HOME}/session-store.db"), "cwd: /old\n");
    let adapter = CopilotAdapter::new(computer.services());
    adapter.on_project_relocated("/old", "/new");
    let files = disk.files();
    for (path, _, after) in &cases {
        assert_eq!(files[path], *after);
    }
    assert_eq!(
        files[&format!("{OWN_HOME}/session-store.db")],
        "cwd: /old\n"
    );
    // No backup, and no file on the way to one.
    assert_eq!(files.len(), cases.len() + 1);

    // `finds the project's config homes from a renamed worktree too`
    let [old, new] =
        ["old-slug", "new-slug"].map(|slug| format!("/new/.kangentic/worktrees/{slug}"));
    disk.put(in_launch, format!("cwd: {old}\n"));
    migrate_copilot_project_data(&computer.machine, &old, &new);
    assert_eq!(disk.files()[in_launch], format!("cwd: {new}\n"));

    migrate_copilot_project_data(
        &Computer::new(LINUX, FakeDisk::default()).machine,
        "/old",
        "/new",
    );
}

const SUCCESS: &str = include_str!(
    "../../../../../../../tests/fixtures/copilot-events/copilot-1.0.88-tool-success-events.jsonl"
);
const FAILURE: &str = include_str!(
    "../../../../../../../tests/fixtures/copilot-events/copilot-1.0.88-tool-failure-events.jsonl"
);
const DOCUMENTED: &str =
    include_str!("../../../../../../../tests/fixtures/copilot-events/doc-shaped-events.jsonl");

/// The recorder has no file streams, so these are the cases of `copilot-transcript-parser.test.ts`.
#[test]
fn counts_the_tokens_and_the_tools_of_a_session() {
    let file = "/s/events.jsonl";
    let computer = Computer::new(LINUX, FakeDisk::default());
    let machine = &computer.machine;
    let tool = |name: &str, count: u32| json!({ "toolName": name, "callCount": count, "totalDurationMs": 0, "interruptedCount": 0 });
    let counted = |text: &str| -> [Value; 2] {
        computer.disk.put(file, text);
        [
            json!(copilot_transcript_usage(machine, file)),
            json!(copilot_transcript_tool_counts(machine, file)),
        ]
    };
    for (text, tokens, tools) in [
        (SUCCESS, (19_872, 27), vec![tool("probe-lookup_code", 1)]),
        (
            FAILURE,
            (36_459, 290),
            vec![tool("powershell", 1), tool("apply_patch", 1)],
        ),
        (
            DOCUMENTED,
            (1_600, 80),
            vec![tool("view", 2), tool("powershell", 1), tool("edit", 1)],
        ),
    ] {
        let calls: u64 = tools
            .iter()
            .filter_map(|tool| tool["callCount"].as_u64())
            .sum();
        let usage = json!({ "inputTokens": tokens.0, "outputTokens": tokens.1 });
        let tools = json!({ "toolCallCount": calls, "toolBreakdown": tools });
        assert_eq!(counted(text), [usage, tools]);
    }

    let shutdown = json!({ "modelMetrics": { "model-a": { "usage": { "inputTokens": 5, "outputTokens": 1 } } } });
    let shutdown = json!({ "type": "session.shutdown", "data": shutdown });
    let start = json!({ "type": "tool.execution_start", "data": { "toolCallId": "call-1", "toolName": "view" } });
    let text = format!("{shutdown}\n{start}\n{start}\n");
    let one_call = json!({ "toolCallCount": 1, "toolBreakdown": [tool("view", 1)] });
    assert_eq!(
        counted(&text),
        [json!({ "inputTokens": 5, "outputTokens": 1 }), one_call]
    );
    // A later end that tells nothing takes nothing back.
    let silent = [
        "{}",
        "{\"modelMetrics\":[]}",
        "{\"modelMetrics\":{\"model-a\":{\"usage\":{}}}}",
    ]
    .map(|data| format!("{{\"type\":\"session.shutdown\",\"data\":{data}}}\n"));
    assert_eq!(
        counted(&(text.clone() + &silent.concat()))[0],
        json!({ "inputTokens": 5, "outputTokens": 1 })
    );
    let used = json!({ "model": "gpt-5-mini", "inputTokens": 10, "outputTokens": 2 });
    let ephemeral = json!({ "type": "assistant.usage", "ephemeral": true, "data": used });
    assert_eq!(
        counted(&format!("{ephemeral}\n")),
        [Value::Null, Value::Null]
    );
    // `a partial read of the event log` gives no smaller total.
    computer.disk.put(file, &text);
    computer.disk.fail("read", file, ErrorKind::ResourceBusy);
    assert_eq!(copilot_transcript_usage(machine, file), None);
    assert!(copilot_transcript_tool_counts(machine, file).is_none());
    assert_eq!(copilot_transcript_usage(machine, "/none"), None);
}

/// Pages that are joined again are the whole conversation, and a call finds its result on the next page.
#[test]
fn a_call_and_its_result_may_lie_on_two_pages() {
    const CALL: &str = "00000000-0000-4000-8000-000000000010";
    let computer = Computer::new(LINUX, FakeDisk::default());
    let adapter = CopilotAdapter::new(computer.services());
    let file = "/reported/events.jsonl";
    computer.disk.put(file, SUCCESS);
    let mut request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some("j:0".to_owned()),
        position: None,
        until_position: None,
        // As much as the call and what comes before it.
        max_bytes: 1_700,
        source_token: None,
        probe: false,
    };
    let mut pages: Vec<Vec<TranscriptEntry>> = Vec::new();
    loop {
        let read = adapter.read_transcript_page(ID, "C:/p", &request, None, Some(file));
        let TranscriptPageRead::Page(page) = read else {
            panic!("the conversation has no page {}", pages.len());
        };
        request.cursor = Some(page.end_cursor);
        pages.push(page.entries);
        if page.reached_end {
            break;
        }
        assert!(pages.len() < 10, "the pages never end");
    }
    let has_call = |entry: &TranscriptEntry| {
        let TranscriptEntry::Assistant { blocks, .. } = entry else {
            return false;
        };
        let mut calls = blocks.iter().filter_map(|block| match block {
            TranscriptBlock::ToolUse { id, .. } => Some(id.as_str()),
            _ => None,
        });
        calls.any(|id| id == CALL)
    };
    let call_page = pages.iter().position(|page| page.iter().any(has_call));
    let result_page = pages
        .iter()
        .position(|page| build_results_by_use_id(page).contains_key(CALL));
    assert_eq!((call_page, result_page), (Some(0), Some(1)));

    let joined = pages.concat();
    let results = build_results_by_use_id(&joined);
    assert_eq!(results[CALL].content, "Sanitized result content.");
    let whole = adapter.parse_transcript(ID, "C:/p", None, Some(file));
    assert_eq!(joined, whole.entries);
}

/// `the Copilot adapter's transcript` of the original's tests: which file each reader takes.
#[test]
fn reads_a_session_by_its_id() {
    let computer = Computer::new(LINUX, FakeDisk::default());
    let adapter = CopilotAdapter::new(computer.services());
    let read = |place: Option<&CliPlace>, reported: Option<&str>| {
        let parsed = adapter.parse_transcript(ID, "C:/p", place, reported);
        (parsed.source_path, parsed.entries.len())
    };
    let page = |reported: Option<&str>| {
        let request = TranscriptPageReadRequest {
            direction: TranscriptPageDirection::After,
            cursor: Some("j:0".to_owned()),
            position: None,
            until_position: None,
            max_bytes: 65_536,
            source_token: None,
            probe: false,
        };
        adapter.read_transcript_page(ID, "C:/p", &request, None, reported)
    };
    assert_eq!(read(None, None), (None, 0));
    let missing = TranscriptPageUnavailableReason::FileMissing;
    assert!(matches!(page(None), TranscriptPageRead::Unavailable(reason) if reason == missing));

    let folder = session_in(&home_of("record-1"));
    let (located, reported) = (format!("{folder}/events.jsonl"), "/reported/events.jsonl");
    computer.disk.put(&located, SUCCESS);
    computer.disk.put(reported, FAILURE);
    assert_eq!(read(None, None), (Some(located.clone()), 4));
    assert_eq!(read(None, Some(reported)), (Some(reported.to_owned()), 6));
    for (path, entries) in [(None, 4), (Some(reported), 6)] {
        let TranscriptPageRead::Page(page) = page(path) else {
            panic!("the conversation has no page");
        };
        let page = serde_json::to_value(page.of_conversation(ID.to_owned())).unwrap();
        assert_eq!(page["entries"].as_array().unwrap().len(), entries);
    }

    let tokens = |transcript_path, agent_session_id, cwd| {
        let source = TranscriptSource {
            transcript_path,
            agent_session_id,
            cwd,
            place: None,
        };
        let calls = adapter.transcript_tool_counts(source);
        let usage = adapter.transcript_usage(source)?;
        Some(json!([usage.input_tokens, calls?.tool_call_count]))
    };
    let of_reported = Some(json!([36_459, 2]));
    assert_eq!(tokens(Some(reported), Some(ID), Some("C:/p")), of_reported);
    assert_eq!(tokens(Some(reported), None, None), of_reported);
    assert_eq!(
        tokens(None, Some(ID), Some("C:/p")),
        Some(json!([19_872, 1]))
    );
    assert_eq!(tokens(None, Some(ID), None), None);
    assert_eq!(tokens(None, None, Some("C:/p")), None);

    // A session in a distro is in the home there.
    let computer = Computer::new(WINDOWS, FakeDisk::default());
    let home = "//wsl.localhost/Ubuntu/home/dev/.copilot";
    computer
        .disk
        .put(&format!("{}/events.jsonl", session_in(home)), DOCUMENTED);
    let adapter = CopilotAdapter::new(computer.services());
    let entries =
        |place: Option<&CliPlace>| adapter.parse_transcript(ID, "C:/p", place, None).entries;
    assert_eq!(entries(Some(&ubuntu())).len(), 9);
    assert!(entries(None).is_empty());
}

/// A socket in a session cannot be copied, so the session resumes empty. The half copy is removed, also when
/// something holds it for a moment, and after four tries it is left.
#[test]
fn takes_away_the_half_copy_of_a_session_it_could_not_copy_whole() {
    for (refused, tried, stays) in [(Some(2), 3, false), (None, 4, true)] {
        let seeding = Seeding::on(LINUX);
        let source = put_session(seeding.disk(), "record-1", "whole", 1_000_000);
        seeding.disk().put_other(&format!("{source}/socket"));
        seeding
            .disk()
            .fail_times("remove", STAGING, ErrorKind::PermissionDenied, refused);
        let lines = seeding.seed(ID, None);
        assert!(lines.concat().contains("it resumes empty"), "{lines:?}");
        assert_eq!(seeding.seeded(), None);
        assert_eq!(seeding.disk().count("remove"), tried);
        assert_eq!(seeding.has_staging(), stays);
    }
}
