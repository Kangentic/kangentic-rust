use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_launch::conversation::*;
use kangentic_agent_launch::disk::Disk;
use kangentic_shared_types::{
    SubmissionContext, TranscriptEntry, TranscriptPageDirection, TranscriptPageUnavailableReason,
};
use proptest::prelude::*;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::{assert_constant, each_case};

const FILE: &str = "/s/a.jsonl";

fn cursor_json(cursor: JsonlCursor) -> Value {
    json!({ "byte": cursor.byte, "line": cursor.line })
}

#[test]
fn reads_parts_of_a_file() {
    assert_constant("session-scan-head-bytes", &SESSION_SCAN_HEAD_BYTES);
    each_case("read-parts", |case| {
        let disk = FakeDisk::of(case);
        let reads: Vec<(String, u64)> = case.argument(1);
        let texts = reads.iter().map(|(kind, bytes)| match kind.as_str() {
            "head" => read_head_bytes(&disk, FILE, *bytes),
            "tail" => read_tail_bytes(&disk, FILE, *bytes),
            _ => read_whole_file(&disk, FILE),
        });
        case.assert_returns(&texts.collect::<Vec<_>>());
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowOptions {
    start_byte: Option<u64>,
    max_bytes: u64,
    #[serde(default)]
    count_omitted_lines: bool,
}

#[test]
fn reads_a_window_of_whole_lines() {
    each_case("read-jsonl-window", |case| {
        let disk = FakeDisk::of(case);
        let windows = case
            .argument::<Vec<WindowOptions>>(1)
            .into_iter()
            .map(|asked| {
                let options = JsonlWindowOptions {
                    start_byte: asked.start_byte,
                    max_bytes: asked.max_bytes,
                    count_omitted_lines: asked.count_omitted_lines,
                };
                let window = read_jsonl_window(&disk, FILE, options);
                json!({
                    "text": window.text,
                    "startByte": window.start_byte,
                    "nextByteOffset": window.next_byte_offset,
                    "endByte": window.end_byte,
                    "omittedBytes": window.omitted_bytes,
                    "omittedLineCount": window.omitted_line_count,
                    "totalBytes": window.total_bytes,
                })
            });
        case.assert_returns(&windows.collect::<Vec<_>>());
    });
    each_case("count-newlines-before", |case| {
        let disk = FakeDisk::of(case);
        let ends: Vec<u64> = case.argument(1);
        let counts = ends
            .iter()
            .map(|end| count_newlines_before(&disk, FILE, *end));
        case.assert_returns(&counts.collect::<Vec<_>>());
    });
}

#[test]
fn parses_the_records_of_a_text() {
    each_case("parse-jsonl-records", |case| {
        case.assert_returns(&parse_jsonl_records(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    });
}

/// The indexes and line numbers `stream_jsonl_records` hands over, and what it answers.
fn streamed(text: &str, stop_after: usize) -> (Vec<(Value, u64)>, bool) {
    let disk = FakeDisk::default();
    disk.put(FILE, text);
    let mut seen = Vec::new();
    let is_whole = stream_jsonl_records(&disk, FILE, |record, line| {
        seen.push((record["index"].clone(), line));
        if seen.len() < stop_after {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    });
    (seen, is_whole)
}

/// Not recorded, because the recorder has no file streams. The cases are those of
/// `tests/unit/jsonl-window-stream.test.ts`.
#[test]
fn streams_the_records_of_a_file() {
    let record = |index: usize| json!({ "index": index, "payload": "x" }).to_string();
    let blanks = format!("{}\n\n{{not json\n{}\n", record(0), record(1));
    assert_eq!(
        streamed(&blanks, 9),
        (vec![(json!(0), 0), (json!(1), 3)], true)
    );
    let ended_by_two = format!("{}\r\n{}\r\n", record(0), record(1));
    assert_eq!(
        streamed(&ended_by_two, 9),
        (vec![(json!(0), 0), (json!(1), 1)], true)
    );
    let other_values = format!("42\n\"a string\"\n[1,2]\n{}\n", record(7));
    assert_eq!(streamed(&other_values, 9), (vec![(json!(7), 3)], true));
    let hundred: String = (0..100)
        .map(|index| format!("{}\n", record(index)))
        .collect();
    let (seen, is_whole) = streamed(&hundred, 3);
    assert_eq!((seen.len(), is_whole), (3, false));
    assert!(!stream_jsonl_records(&FakeDisk::default(), FILE, |_, _| {
        ControlFlow::Break(())
    }));
}

/// What Node's own `readline` gives for `['a\u2028b\r', '\nc\rd\n\ne\r']`.
#[test]
fn ends_a_line_where_the_line_reader_of_node_does() {
    let lines = ["0", "1\r\n2", "3\r4\n\n6\r"];
    let text = lines
        .join("\u{2028}")
        .replace(|text: char| text.is_ascii_digit(), "#");
    let mut index = 0;
    let numbered: String = text
        .chars()
        .map(|character| {
            if character == '#' {
                index += 1;
                json!({ "index": index }).to_string()
            } else {
                character.to_string()
            }
        })
        .collect();
    let seen = vec![
        (json!(1), 0),
        (json!(2), 1),
        (json!(3), 2),
        (json!(4), 3),
        (json!(5), 4),
        (json!(6), 6),
    ];
    assert_eq!(streamed(&numbered, 99), (seen, true));
}

proptest! {
    /// Lines that end where a chunk does are read as in one piece.
    #[test]
    fn a_stream_reads_the_same_lines_wherever_a_chunk_ends(pad in 65_500_usize..65_540, end in prop::sample::select(vec!["\n", "\r\n", "\r", "\u{2028}"])) {
        let text = format!("{}{{\"index\":1}}{end}{{\"index\":2}}{end}", " ".repeat(pad));
        prop_assert_eq!(streamed(&text, 9), (vec![(json!(1), 0), (json!(2), 1)], true));
    }
}

#[test]
fn writes_and_reads_a_cursor() {
    each_case("encode-jsonl-cursor", |case| {
        #[derive(Deserialize)]
        struct Cursor {
            byte: u64,
            line: Option<i64>,
        }
        let Cursor { byte, line } = case.argument(0);
        case.assert_returns(&JsonlCursor { byte, line }.encode());
    });
    each_case("decode-jsonl-cursor", |case| {
        let cursor = JsonlCursor::decode(&case.argument::<String>(0));
        case.assert_returns(&cursor.map(cursor_json));
    });
    each_case("jsonl-earlier-history", |case| {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Window {
            start_byte: u64,
            omitted_line_count: u64,
        }
        let Window {
            start_byte,
            omitted_line_count,
        } = case.argument(1);
        let window = JsonlWindow {
            start_byte,
            omitted_line_count,
            ..JsonlWindow::default()
        };
        let history = jsonl_earlier_history(&case.argument::<String>(0), &window, case.argument(2));
        case.assert_returns(
            &json!({ "conversationId": history.conversation_id, "cursor": history.cursor }),
        );
    });
}

#[test]
fn splits_a_window_into_lines() {
    each_case("split-jsonl-lines", |case| {
        let text: String = case.argument(0);
        let lines = split_jsonl_lines(&text, case.argument(1), case.argument(2));
        let lines = lines
            .iter()
            .map(|line| json!({ "text": line.text, "byte": line.byte, "line": line.line }));
        case.assert_returns(&lines.collect::<Vec<_>>());
    });
}

/// One entry for each line, named by its number. A line that starts with a dash yields none.
fn numbered(lines: &[JsonlLine<'_>]) -> Vec<TranscriptEntry> {
    let entries = lines
        .iter()
        .filter(|line| !line.text.is_empty() && !line.text.starts_with('-'));
    entries
        .map(|line| {
            let text: String = line.text.chars().take(12).collect();
            let number = line.line.map_or("null".to_owned(), |line| line.to_string());
            let mut entry = [TranscriptEntry::User {
                uuid: format!("line-{number}"),
                ts: 0.0.into(),
                ts_precision: None,
                text,
                origin: None,
                interrupt: None,
            }];
            stamp_origin(&mut entry, "c-1", line.byte);
            let [entry] = entry;
            entry
        })
        .collect()
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageRequest {
    direction: TranscriptPageDirection,
    cursor: Option<String>,
    position: Option<u64>,
    until_position: Option<u64>,
    max_bytes: u64,
    source_token: Option<String>,
    #[serde(default)]
    probe: bool,
    count_lines: Option<bool>,
    #[serde(default)]
    clock_step: i64,
}

fn page_json(read: TranscriptPageRead) -> Value {
    match read {
        TranscriptPageRead::Reset => json!({ "status": "reset" }),
        TranscriptPageRead::Unavailable(reason) => {
            json!({ "status": "unavailable", "reason": reason })
        }
        TranscriptPageRead::Page(page) => {
            let mut page = serde_json::to_value(page.of_conversation("c-1".to_owned())).unwrap();
            page.as_object_mut().unwrap().shift_remove("conversationId");
            json!({ "status": "ok", "page": page })
        }
    }
}

#[test]
fn reads_a_page_of_history() {
    assert_constant("page-read-budget-ms", &PAGE_READ_BUDGET_MS);
    each_case("read-jsonl-history-page", |case| {
        let disk = FakeDisk::of(case);
        let answers = case
            .argument::<Vec<PageRequest>>(1)
            .into_iter()
            .map(|asked| {
                let clock = Cell::new(0);
                let now_ms = || {
                    clock.set(clock.get() + asked.clock_step);
                    clock.get()
                };
                let request = TranscriptPageReadRequest {
                    direction: asked.direction,
                    cursor: asked.cursor.clone(),
                    position: asked.position,
                    until_position: asked.until_position,
                    max_bytes: asked.max_bytes,
                    source_token: asked.source_token.clone(),
                    probe: asked.probe,
                };
                let history = JsonlHistory {
                    disk: &disk,
                    path: FILE,
                    now_ms: &now_ms,
                    count_lines: asked.count_lines.unwrap_or(true),
                };
                // The number of the first line of every window that was parsed.
                let mut parsed = Vec::new();
                let answer = read_jsonl_history_page(&history, &request, &mut |lines| {
                    parsed.push(lines.first().map_or(Some(-1), |line| line.line));
                    numbered(lines)
                });
                json!({ "answer": page_json(answer), "parsed": parsed })
            });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

proptest! {
    /// Pages from the end to the start cover the file once, and name every entry as one read of the whole does.
    #[test]
    fn pages_cover_a_file_once(lengths in prop::collection::vec(0_usize..30, 1..60), page in 31_u64..200) {
        let text: String = lengths.iter().map(|length| format!("{}\n", "a".repeat(*length))).collect();
        let disk = FakeDisk::default();
        disk.put(FILE, &text);
        let history = JsonlHistory { disk: &disk, path: FILE, now_ms: &|| 0, count_lines: true };
        let whole = numbered(&split_jsonl_lines(&text, 0, Some(0)));
        let mut cursor = JsonlCursor { byte: text.len() as u64, line: Some(lengths.len() as i64) }.encode();
        let mut end = text.len() as u64;
        let mut entries = Vec::new();
        while end > 0 {
            let request = TranscriptPageReadRequest {
                direction: TranscriptPageDirection::Before,
                cursor: Some(cursor),
                position: None,
                until_position: None,
                max_bytes: page,
                source_token: None,
                probe: false,
            };
            let TranscriptPageRead::Page(page) = read_jsonl_history_page(&history, &request, &mut numbered) else {
                return Err(TestCaseError::fail("no page"));
            };
            prop_assert_eq!(page.end_position, end);
            prop_assert!(page.start_position < end);
            entries.splice(0..0, page.entries);
            end = page.start_position;
            cursor = page.start_cursor;
        }
        prop_assert_eq!(entries, whole);
    }
}

#[derive(Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
enum Step {
    Write {
        write: String,
        changed_at: Option<i64>,
        inode: Option<u64>,
    },
    Append {
        append: String,
        changed_at: Option<i64>,
    },
    Read {
        read: (Option<f64>, Option<f64>),
    },
    Remove {
        #[serde(rename = "remove")]
        _remove: bool,
    },
}

thread_local! {
    static APPLIED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn apply_line(cursor: &mut ToolCallCursor, line: &str) {
    APPLIED.with_borrow_mut(|applied| applied.push(line.to_owned()));
    let Ok(Value::Object(record)) = serde_json::from_str(line) else {
        return;
    };
    if let Some(id) = record.get("result").and_then(Value::as_str) {
        if let Some(call) = cursor.call_mut(id) {
            call.result_tokens = record["tokens"].as_f64().map(Into::into);
        }
        return;
    }
    let entry = ToolCallEntry {
        timestamp_ms: tool_call_timestamp_ms(record.get("ts"), &TimeZone::UTC),
        tool_name: record["name"].as_str().unwrap().to_owned(),
        result_tokens: None,
        extra: (),
    };
    cursor.add(record["id"].as_str().unwrap(), entry);
}

#[test]
fn reads_on_from_the_last_tool_call() {
    assert_constant("tool-call-read-chunk-bytes", &TOOL_CALL_READ_CHUNK_BYTES);
    each_case("tool-call-timestamp-ms", |case| {
        let new_york = TimeZone::get("America/New_York").unwrap();
        let argument: Option<Value> = case.argument(0);
        case.assert_returns(&tool_call_timestamp_ms(argument.as_ref(), &new_york));
    });
    each_case("tool-call-cursors", |case| {
        let disk = FakeDisk::default();
        let cursors = ToolCallCursors::new(apply_line);
        let mut text = String::new();
        let (mut time, mut node) = (RECORDED_AT_MS, 1);
        let mut answers = Vec::new();
        for step in case.argument::<Vec<Step>>(0) {
            match step {
                Step::Read {
                    read: (since_ms, until_ms),
                } => {
                    let window = CallWindow { since_ms, until_ms };
                    let seen = cursors.read(&disk, FILE, |cursor| {
                        Some(json!({
                            "offset": cursor.offset(),
                            "counts": cursor.tool_counts_in(window),
                            "tokens": cursor.result_tokens_in(window),
                        }))
                    });
                    answers.push(json!({ "seen": seen, "applied": APPLIED.take() }));
                    continue;
                }
                Step::Remove { .. } => {
                    disk.remove(FILE);
                    text.clear();
                    continue;
                }
                Step::Write {
                    write,
                    changed_at,
                    inode,
                } => {
                    text = write;
                    time = changed_at.unwrap_or(time);
                    node = inode.unwrap_or(node);
                }
                Step::Append { append, changed_at } => {
                    text += &append;
                    time = changed_at.unwrap_or(time);
                }
            }
            disk.put_at(FILE, &text, time, node);
        }
        case.assert_returns(&answers);
    });
}

/// Two files with one size, time and end are told apart by their number, on Windows too.
#[test]
fn notices_that_another_file_took_the_place() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let time = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_767_225_600);
    for (name, tool) in [("a", "Read"), ("b", "Bash")] {
        let mut text = format!("{}\n", json!({ "id": "1", "name": tool }));
        text += &format!("{}\n", json!({ "id": "2", "name": "x".repeat(100) }));
        std::fs::write(path(name), text).unwrap();
        let file = std::fs::File::options()
            .write(true)
            .open(path(name))
            .unwrap();
        file.set_modified(time).unwrap();
    }
    let cursors = ToolCallCursors::new(apply_line);
    let first_tool = || {
        cursors.read(&SystemFiles, &path("a"), |cursor| {
            Some(cursor.calls()[0].tool_name.clone())
        })
    };
    assert_eq!(first_tool().as_deref(), Some("Read"));
    std::fs::rename(path("b"), path("a")).unwrap();
    assert_eq!(first_tool().as_deref(), Some("Bash"));
}

/// One page of a long conversation costs no more than one of a short one.
#[test]
fn a_page_parses_only_its_own_lines() {
    let disk = FakeDisk::default();
    let line = "0123456789\n";
    disk.put(FILE, line.repeat(10_000));
    let history = JsonlHistory {
        disk: &disk,
        path: FILE,
        now_ms: &|| 0,
        count_lines: true,
    };
    let end = JsonlCursor {
        byte: 10_000 * line.len() as u64,
        line: Some(10_000),
    };
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Before,
        cursor: Some(end.encode()),
        position: None,
        until_position: None,
        max_bytes: 100 * line.len() as u64,
        source_token: None,
        probe: false,
    };
    let mut parsed = 0;
    let read = read_jsonl_history_page(&history, &request, &mut |lines| {
        parsed += lines.len();
        numbered(lines)
    });
    assert!(matches!(read, TranscriptPageRead::Page(_)));
    assert!((1..=100).contains(&parsed), "{parsed} lines");
}

/// A file can be made shorter while it is read, as when a CLI writes it anew.
#[test]
fn reads_nothing_past_the_end_of_a_file_that_got_shorter() {
    let disk = FakeDisk::default();
    disk.put_shrunk(FILE, "a\nb\n", 100);
    assert_eq!(read_tail_bytes(&disk, FILE, 10), "");
    assert_eq!(count_newlines_before(&disk, FILE, 100), 2);
}

#[test]
fn reads_no_window_of_no_bytes() {
    let disk = FakeDisk::default();
    disk.put(FILE, "a\nb\n");
    let options = JsonlWindowOptions {
        start_byte: Some(0),
        max_bytes: 0,
        count_omitted_lines: true,
    };
    assert_eq!(
        read_jsonl_window(&disk, FILE, options),
        JsonlWindow::default()
    );
}

/// An entry of a kind this app does not know is named by its place too, and says when it was written.
#[test]
fn places_and_times_an_entry_of_a_kind_it_does_not_know() {
    let unknown = |value: Value| serde_json::from_value::<TranscriptEntry>(value).unwrap();
    let written = json!({ "kind": "later-kind", "uuid": "u", "ts": 5 });
    let mut entries = [unknown(written.clone())];
    stamp_origin(&mut entries, "c-1", 7);
    let stamped = serde_json::to_value(&entries[0]).unwrap();
    assert_eq!(stamped["origin"]["conversationId"], "c-1");
    assert_eq!(stamped["origin"]["position"].as_f64(), Some(7.0));

    let older = unknown(json!({ "kind": "later-kind", "uuid": "o".repeat(200), "ts": 4 }));
    let kept = cap_to_newest_entries(vec![older, unknown(written)], 100);
    assert_eq!(kept.len(), 2);
    assert_eq!(
        serde_json::to_value(&kept[0]).unwrap()["ts"].as_f64(),
        Some(5.0)
    );
}

/// From the original: a tail that starts inside one long line has no whole line.
#[test]
fn keeps_nothing_of_a_line_that_is_longer_than_the_tail() {
    let disk = FakeDisk::default();
    disk.put(FILE, "x".repeat(usize::try_from(TAIL_BYTES).unwrap() + 10));
    let lines = TranscriptTailCache::default().read_lines(&disk, FILE);
    assert_eq!(*lines.unwrap(), [String::new()]);
}

fn one_page_before(disk: &FakeDisk, end: u64, now_ms: &dyn Fn() -> i64) -> TranscriptPageRead {
    let history = JsonlHistory {
        disk,
        path: FILE,
        now_ms,
        count_lines: false,
    };
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Before,
        cursor: Some(
            JsonlCursor {
                byte: end,
                line: None,
            }
            .encode(),
        ),
        position: None,
        until_position: None,
        max_bytes: 100,
        source_token: None,
        probe: false,
    };
    read_jsonl_history_page(&history, &request, &mut numbered)
}

/// The screen says it could not read the history, and shows no page that looks whole.
#[test]
fn says_when_a_page_cannot_be_read() {
    let failed = TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::ReadFailed);
    let disk = FakeDisk::default();
    disk.put(FILE, "a\nb\n");
    disk.fail("read", FILE, ErrorKind::PermissionDenied);
    assert_eq!(one_page_before(&disk, 4, &|| 0), failed);

    // The file is emptied after its start was read, in either direction.
    for direction in [
        TranscriptPageDirection::Before,
        TranscriptPageDirection::After,
    ] {
        let disk = FakeDisk::default();
        disk.put(FILE, "a\nb\n");
        let asked = Cell::new(0);
        let now_ms = || {
            asked.set(asked.get() + 1);
            if asked.get() == 2 {
                disk.put(FILE, "");
            }
            0
        };
        let history = JsonlHistory {
            disk: &disk,
            path: FILE,
            now_ms: &now_ms,
            count_lines: false,
        };
        let request = TranscriptPageReadRequest {
            direction,
            cursor: Some(
                JsonlCursor {
                    byte: 2,
                    line: None,
                }
                .encode(),
            ),
            position: None,
            until_position: None,
            max_bytes: 100,
            source_token: None,
            probe: false,
        };
        let read = read_jsonl_history_page(&history, &request, &mut numbered);
        assert_eq!(read, failed, "{direction:?}");
    }
}

/// A line that is larger than all a page may pass over ends the read, forwards and back.
#[test]
fn gives_up_on_a_line_too_large_to_pass_over() {
    const SIZE: u64 = 600 * 1024 * 1024;
    let too_large =
        TranscriptPageRead::Unavailable(TranscriptPageUnavailableReason::RecordTooLarge);
    let disk = FakeDisk::default();
    disk.put_long_line(FILE, SIZE);
    for (direction, byte) in [
        (TranscriptPageDirection::Before, SIZE),
        (TranscriptPageDirection::After, 1),
    ] {
        let history = JsonlHistory {
            disk: &disk,
            path: FILE,
            now_ms: &|| 0,
            count_lines: false,
        };
        let request = TranscriptPageReadRequest {
            direction,
            cursor: Some(JsonlCursor { byte, line: None }.encode()),
            position: None,
            until_position: None,
            max_bytes: 150 * 1024 * 1024,
            source_token: None,
            probe: false,
        };
        let read = read_jsonl_history_page(&history, &request, &mut numbered);
        assert_eq!(read, too_large, "{direction:?}");
    }
}

/// A file that lost its end while it was read ends the page. The read does not ask for it again and again.
#[test]
fn ends_a_page_where_a_file_got_shorter() {
    let disk = FakeDisk::default();
    disk.put_shrunk(FILE, "", 500);
    let history = JsonlHistory {
        disk: &disk,
        path: FILE,
        now_ms: &|| 0,
        count_lines: false,
    };
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some(
            JsonlCursor {
                byte: 1,
                line: None,
            }
            .encode(),
        ),
        position: None,
        until_position: None,
        max_bytes: 100,
        source_token: None,
        probe: false,
    };
    let read = read_jsonl_history_page(&history, &request, &mut numbered);
    let TranscriptPageRead::Page(page) = read else {
        unreachable!("no page");
    };
    assert!(page.entries.is_empty());
}

#[test]
fn numbers_no_line_past_the_largest_number() {
    let lines = split_jsonl_lines("a\nb", 0, Some(i64::MAX));
    assert_eq!(lines[1].line, Some(i64::MAX));
}

/// From the original's own rule: a line may be longer than what is read at once.
#[test]
fn reads_a_line_that_is_longer_than_a_chunk() {
    let disk = FakeDisk::default();
    let long = "x".repeat(usize::try_from(TOOL_CALL_READ_CHUNK_BYTES).unwrap() * 2 + 5);
    let text = format!("a\n{long}\nb\nhalf");
    disk.put(FILE, &text);
    let file = disk.open(FILE).unwrap();
    let mut lengths = Vec::new();
    let end = for_each_complete_line(&*file, FILE, 0, text.len() as u64, |line| {
        lengths.push(line.len())
    });
    assert_eq!(lengths, [1, long.len(), 1]);
    assert_eq!(end.unwrap(), (text.len() - "half".len()) as u64);
    let too_far = for_each_complete_line(&*file, FILE, 0, text.len() as u64 + 1, |_| {});
    assert_eq!(
        too_far.unwrap_err().to_string(),
        "short read on /s/a.jsonl: expected 15 bytes, got 14"
    );
}

/// Two reads of one file never read the same lines twice.
#[test]
fn reads_of_one_file_take_turns() {
    fn count_line(cursor: &mut ToolCallCursor, line: &str) {
        LINES.lock().unwrap().push(line.to_owned());
        cursor.add(
            line,
            ToolCallEntry {
                timestamp_ms: 0.0,
                tool_name: String::new(),
                result_tokens: None,
                extra: (),
            },
        );
    }
    static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let disk = Arc::new(FakeDisk::default());
    let text: String = (0..500).map(|index| format!("{index}\n")).collect();
    disk.put(FILE, text);
    let cursors = Arc::new(ToolCallCursors::new(count_line));
    let readers: Vec<_> = (0..8)
        .map(|_| {
            let (disk, cursors) = (Arc::clone(&disk), Arc::clone(&cursors));
            std::thread::spawn(move || {
                cursors.read(&*disk, FILE, |cursor| Some(cursor.calls().len()))
            })
        })
        .collect();
    for reader in readers {
        assert_eq!(reader.join().unwrap(), Some(500));
    }
    assert_eq!(LINES.lock().unwrap().len(), 500);
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TailStep {
    path: String,
    write: Option<String>,
    lines: Option<(usize, usize)>,
    changed_at: Option<i64>,
}

#[test]
fn keeps_the_end_of_a_conversation() {
    assert_constant(
        "transcript-tail-limits",
        &json!([TAIL_BYTES, TAIL_CACHE_LIMIT]),
    );
    each_case("read-transcript-tail-lines", |case| {
        let disk = FakeDisk::default();
        let cache = TranscriptTailCache::default();
        let mut time = RECORDED_AT_MS;
        let mut texts: HashMap<String, String> = HashMap::new();
        let mut answers = Vec::new();
        for step in case.argument::<Vec<TailStep>>(0) {
            time = step.changed_at.unwrap_or(time);
            if let Some(text) = step.write {
                texts.insert(step.path.clone(), text);
            }
            if let Some((count, width)) = step.lines {
                let text = format!("{}\n", "é".repeat(width)).repeat(count);
                texts.insert(step.path.clone(), text);
            }
            // The recorder gives every file one time.
            for (path, text) in &texts {
                disk.put_at(path, text, time, 1);
            }
            let lines = cache.read_lines(&disk, &step.path);
            answers.push(lines.map(|lines| {
                if lines.len() > 20 {
                    json!({ "count": lines.len(), "first": lines[0].chars().count(), "last": lines[lines.len() - 1] })
                } else {
                    json!(*lines)
                }
            }));
        }
        case.assert_returns(&answers);
    });
}

#[test]
fn finds_a_text_the_app_typed() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Turn {
        role: Option<String>,
        text: String,
        timestamp_ms: Option<f64>,
    }
    fn extract_user_turn(line: &str) -> Option<UserTurnRecord> {
        let turn: Turn = serde_json::from_str(line).ok()?;
        turn.role.is_none().then_some(UserTurnRecord {
            timestamp_ms: turn.timestamp_ms,
            text: turn.text,
        })
    }
    each_case("submitted-text", |case| {
        let disk = FakeDisk::of(case);
        let cache = TranscriptTailCache::default();
        let seen = Mutex::new(Vec::new());
        let reader = SubmittedTextReader {
            cache: &cache,
            disk: &disk,
            resolve_path: &|agent_session_id, cwd, target| {
                seen.lock()
                    .unwrap()
                    .push(json!([agent_session_id, cwd, target.is_none()]));
                (agent_session_id != "nowhere").then(|| format!("{cwd}/{agent_session_id}.jsonl"))
            },
            extract_user_turn,
        };
        let submitted = reader.is_submitted(&case.argument::<SubmissionContext>(1), RECORDED_AT_MS);
        case.assert_returns(&json!({ "submitted": submitted, "seen": *seen.lock().unwrap() }));
    });
}
