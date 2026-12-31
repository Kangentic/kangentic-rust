//! What each side reads of the other's payloads: whole samples, and every member of them taken out, set to
//! a wrong value, or joined by one that is not known.

use kangentic_port_fixtures::{Case, load};
use kangentic_protocol::capabilities::task_report::parse_task_report;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::push::{
    parse_push_clear_entries, parse_push_clear_plaintext, parse_push_envelope_plaintext,
};
use kangentic_protocol::events::event::{parse_activity_event_payload, parse_bridge_event};
use kangentic_protocol::events::payloads::{
    BOARD_TASK_ARTIFACT_URL_MAX_LENGTH, BOARD_TASK_ARTIFACTS_MAX,
    BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH, BOARD_TASK_ISSUE_LINKS_MAX, BoardColumnRole,
    DiffFileStatus, PausedBy, PermissionWaitKind, is_activity_reason, is_done_role, is_todo_role,
    parse_activity_reason, parse_backlog_item, parse_board_column, parse_board_task,
    parse_board_task_artifacts, parse_board_task_issue_links, parse_board_task_queue_place,
    parse_board_task_workflow, parse_command_terminal, parse_diff_file_content,
    parse_diff_file_list, parse_session_event, parse_session_summary, parse_session_usage,
    parse_terminal_dimensions, parse_transcript_entries, parse_transcript_event_payload,
};
use kangentic_protocol::wire::PayloadError;
use kangentic_protocol::wire::payloads::{
    AlwaysTrue, AnswerPermissionPromptResponse, BoardToolResponse, CommandTerminalResponse,
    CommandTerminalStopResponse, InteractiveTerminalResponse, MoveTaskResponse,
    PRIORITY_FALLBACK_COLOR, PULL_REQUEST_CHECKS_POLL_MS, PULL_REQUEST_CHECKS_SHARED_READ_MS,
    PULL_REQUEST_CHECKS_TIMEOUT_MS, PULL_REQUEST_PROBLEMS_TIMEOUT_MS, PullRequestCheckStatus,
    RegisterPushResponse, SendUserMessageResponse, UPLOAD_ATTACHMENT_MAX_BYTES,
    UPLOAD_IDS_PER_REQUEST_MAX, UPLOAD_PIECE_MAX_BYTES, UploadAttachmentResponse,
    UploadDiscardResponse, UploadPasteResponse, parse_capability_request_payload,
    parse_command_terminal_earlier_response, parse_command_terminal_start_response,
    parse_pause_session_response, parse_pull_request_checks_response, parse_read_board_response,
    parse_read_diff_response, parse_read_stream_response, parse_register_push_request,
    parse_send_pull_request_problems_response, parse_start_session_response,
    parse_transcript_window_response, parse_unsaved_work_refusal, parse_upload_begin_response,
    parse_upload_finish_response, parse_upload_piece_response, parse_upload_status_response,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::shape::{Shape, shape_of};

/// What the port wrote for a payload, as JSON and with the members it left out.
pub struct Written {
    pub value: Value,
    pub shape: Shape,
}

type Parsed = Result<Value, String>;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

fn written(value: &impl Serialize) -> Written {
    Written {
        value: serde_json::to_value(value).unwrap(),
        shape: shape_of(value),
    }
}

fn checked<T: Serialize>(result: Result<T, PayloadError>) -> Result<Written, String> {
    match result {
        Ok(value) => Ok(written(&value)),
        Err(error) => Err(error.to_string()),
    }
}

fn always<T: Serialize>(result: T) -> Result<Written, String> {
    Ok(written(&result))
}

fn parse(name: &str, value: &Value) -> Parsed {
    read(name, value).map(|written| written.value)
}

/// The port's parser for a name in the recording: the original function's, or a request's verb.
pub fn read(name: &str, value: &Value) -> Result<Written, String> {
    if let Some(verb) = CapabilityVerb::from_wire(name) {
        return checked(parse_capability_request_payload(verb, value));
    }
    match name {
        "isActivityReasonWire" => always(is_activity_reason(value)),
        "isBridgeEvent" => always(parse_bridge_event(value).is_some()),
        "parseActivityEventPayload" => checked(parse_activity_event_payload(value)),
        "parseActivityReasonWire" => always(parse_activity_reason(value)),
        "parseBacklogItemWire" => checked(parse_backlog_item(value)),
        "parseBoardColumnWire" => checked(parse_board_column(value)),
        "parseBoardTaskArtifactsWire" => always(parse_board_task_artifacts(value)),
        "parseBoardTaskIssueLinksWire" => always(parse_board_task_issue_links(value)),
        "parseBoardTaskQueuePlaceWire" => always(parse_board_task_queue_place(value)),
        "parseBoardTaskWire" => checked(parse_board_task(value)),
        "parseBoardTaskWorkflowWire" => always(parse_board_task_workflow(value)),
        "parseCommandTerminalEarlierResponsePayload" => {
            checked(parse_command_terminal_earlier_response(value))
        }
        "parseCommandTerminalStartResponsePayload" => {
            checked(parse_command_terminal_start_response(value))
        }
        "parseCommandTerminalWire" => checked(parse_command_terminal(value)),
        "parseDiffFileContentWire" => checked(parse_diff_file_content(value)),
        "parseDiffFileListWire" => checked(parse_diff_file_list(value)),
        "parsePauseSessionResponsePayload" => checked(parse_pause_session_response(value)),
        "parsePullRequestChecksResponsePayload" => {
            checked(parse_pull_request_checks_response(value))
        }
        "parsePushClearEntries" => always(parse_push_clear_entries(value)),
        "parsePushClearPlaintext" => checked(parse_push_clear_plaintext(value)),
        "parsePushEnvelopePlaintext" => checked(parse_push_envelope_plaintext(value)),
        "parseReadBoardResponsePayload" => checked(parse_read_board_response(value)),
        "parseReadDiffResponsePayload" => checked(parse_read_diff_response(value)),
        "parseReadStreamResponsePayload" => checked(parse_read_stream_response(value)),
        "parseRegisterPushRequestPayload" => checked(parse_register_push_request(value)),
        "parseSendPullRequestProblemsResponsePayload" => {
            checked(parse_send_pull_request_problems_response(value))
        }
        "parseSessionEventWire" => checked(parse_session_event(value)),
        "parseSessionSummaryWire" => checked(parse_session_summary(value)),
        "parseSessionUsageWire" => checked(parse_session_usage(value)),
        "parseStartSessionResponsePayload" => checked(parse_start_session_response(value)),
        "parseTaskReportWire" => checked(parse_task_report(value)),
        "parseTerminalDimensionsWire" => checked(parse_terminal_dimensions(value)),
        "parseTranscriptEntriesWire" => checked(parse_transcript_entries(value)),
        "parseTranscriptEventPayload" => checked(parse_transcript_event_payload(value)),
        "parseTranscriptWindowResponsePayload" => checked(parse_transcript_window_response(value)),
        "parseUnsavedWorkRefusalPayload" => checked(parse_unsaved_work_refusal(Some(value))),
        "parseUploadAttachmentBeginResponsePayload" => checked(parse_upload_begin_response(value)),
        "parseUploadAttachmentFinishResponsePayload" => {
            checked(parse_upload_finish_response(value))
        }
        "parseUploadAttachmentPieceResponsePayload" => checked(parse_upload_piece_response(value)),
        "parseUploadAttachmentStatusResponsePayload" => {
            checked(parse_upload_status_response(value))
        }
        _ => panic!("no parser is named {name}"),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Step {
    Member(String),
    Item(usize),
}

/// The value at the path replaced, or with none, taken out.
#[derive(Deserialize)]
#[serde(untagged)]
enum Change {
    Set(Vec<Step>, Value),
    TakeOut((Vec<Step>,)),
}

fn set(sample: &Value, path: &[Step], new: Option<Value>) -> Value {
    let Some((last, steps)) = path.split_last() else {
        return new.unwrap();
    };
    let mut changed = sample.clone();
    let holder = steps.iter().fold(&mut changed, |holder, step| match step {
        Step::Member(name) => &mut holder[name.as_str()],
        Step::Item(index) => &mut holder[*index],
    });
    match (last, new) {
        (Step::Member(name), Some(value)) => holder[name.as_str()] = value,
        (Step::Item(index), Some(value)) => holder[*index] = value,
        (Step::Member(name), None) => {
            holder.as_object_mut().unwrap().shift_remove(name);
        }
        (Step::Item(_), None) => panic!("the recording takes out no items"),
    }
    changed
}

/// Every recorded sample with one of its members taken out, by the name of what reads it.
pub fn samples_without_a_member() -> Vec<(String, Value)> {
    let mut samples = Vec::new();
    for case in cases("payload-changes") {
        let name: String = case.argument(0);
        let sample: Value = case.argument(1);
        for change in case.argument::<Vec<Change>>(2) {
            let Change::TakeOut((path,)) = change else {
                continue;
            };
            // A turn's usage that lacks a number is handed on as it came, among what the reader does not know.
            let holder = path.iter().rev().nth(1);
            let in_usage = matches!(holder, Some(Step::Member(name)) if name == "usage");
            if name != "parseTranscriptEntriesWire" || !in_usage {
                samples.push((name.clone(), set(&sample, &path, None)));
            }
        }
    }
    samples
}

/// Equal, with 1 and 1.0 the same number, as in JavaScript.
fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|(left, right)| same(left, right))
        }
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len()
                && left
                    .iter()
                    .zip(right)
                    .all(|((left_key, left), (right_key, right))| {
                        left_key == right_key && same(left, right)
                    })
        }
        _ => left == right,
    }
}

/// The recorder's own list: the `kind` of every transcript entry and every activity reason.
const KINDS_WITH_UNKNOWN_MEMBERS: [&str; 10] = [
    "user",
    "assistant",
    "tool_result",
    "system",
    "idle",
    "permission",
    "tool",
    "subagent",
    "background-shell",
    "turn-active",
];

/// The recorder's own `sorted`: only those have their members put in the order of their names.
fn sorted(value: Value) -> Value {
    match value {
        Value::Array(items) => items.into_iter().map(sorted).collect(),
        Value::Object(members) => {
            let mut members: Map<String, Value> = members
                .into_iter()
                .map(|(key, member)| (key, sorted(member)))
                .collect();
            let kind = members.get("kind").and_then(Value::as_str);
            if kind.is_some_and(|kind| KINDS_WITH_UNKNOWN_MEMBERS.contains(&kind)) {
                members.sort_keys();
            }
            Value::Object(members)
        }
        _ => value,
    }
}

/// What the recorder's own `outcome` gives: the error, or only what is not as before.
fn outcome(result: Parsed, before: &Value) -> Value {
    let result = match result {
        Ok(result) => sorted(result),
        Err(error) => return json!({ "error": error }),
    };
    let (Value::Object(members), Value::Object(before_members)) = (&result, before) else {
        return if same(&result, before) {
            json!("the same")
        } else {
            json!({ "result": result })
        };
    };
    let gone: Vec<&String> = before_members
        .keys()
        .filter(|key| !members.contains_key(*key))
        .collect();
    let changed: Map<String, Value> = members
        .iter()
        .filter(|(key, member)| {
            before_members
                .get(*key)
                .is_none_or(|before| !same(member, before))
        })
        .map(|(key, member)| (key.clone(), member.clone()))
        .collect();
    json!({ "gone": gone, "members": changed })
}

#[test]
fn samples_and_every_change_to_them() {
    let mut tried = 0;
    for case in cases("payload-changes") {
        let name: String = case.argument(0);
        let sample: Value = case.argument(1);
        let parsed = parse(&name, &sample).unwrap();
        let before = sorted(parsed.clone());
        let changes: Vec<Value> = case
            .argument::<Vec<Change>>(2)
            .into_iter()
            .map(|change| {
                tried += 1;
                let changed = match change {
                    Change::Set(path, value) => set(&sample, &path, Some(value)),
                    Change::TakeOut((path,)) => set(&sample, &path, None),
                };
                outcome(parse(&name, &changed), &before)
            })
            .collect();
        case.assert_returns(&json!({ "parsed": parsed, "changes": changes }));
    }
    assert!(tried > 5000, "only {tried} changes were tried");
}

#[test]
fn single_values() {
    for case in cases("payload-singles") {
        case.assert_result(&parse(&case.argument::<String>(0), &case.argument(1)));
    }
}

/// The recorder's own `checkOrder`: the errors in the order the parser looks for them.
fn check_order(name: &str, sample: &Map<String, Value>) -> Vec<String> {
    let error_of = |wrong: &[&String]| {
        let members = sample.iter().map(|(member, value)| {
            let value = match (wrong.contains(&member), value) {
                (false, value) => value.clone(),
                (true, Value::Object(_)) => json!(5),
                (true, _) => json!({}),
            };
            (member.clone(), value)
        });
        parse(name, &members.collect()).err()
    };
    let mut errors = Vec::new();
    let mut wrong: Vec<&String> = sample.keys().collect();
    while let Some(error) = error_of(&wrong) {
        let behind = (0..wrong.len()).find(|index| {
            let mut fewer = wrong.clone();
            fewer.remove(*index);
            error_of(&fewer).as_ref() != Some(&error)
        });
        errors.push(error);
        let Some(behind) = behind else { break };
        wrong.remove(behind);
    }
    errors
}

#[test]
fn errors_come_in_the_originals_order() {
    for case in cases("payload-check-order") {
        case.assert_returns(&check_order(&case.argument::<String>(0), &case.argument(1)));
    }
}

#[test]
fn a_push_registration_does_not_show_its_token_or_key() {
    let key = "A".repeat(43);
    let request =
        json!({ "action": "register", "expoPushToken": "the-token", "pushKeyBase64": key });
    let shown = format!("{:?}", parse_register_push_request(&request).unwrap());
    assert!(shown.contains("Register"));
    assert!(
        !shown.contains("the-token") && !shown.contains(&key),
        "{shown}"
    );
}

#[test]
fn a_missing_refusal_payload_reads_as_a_bad_one() {
    assert_eq!(
        parse_unsaved_work_refusal(None),
        parse_unsaved_work_refusal(Some(&Value::Null))
    );
}

/// The desktop's answers that the phone reads with no parser, by their verb.
pub fn answers_without_a_reader() -> Vec<(&'static str, Written)> {
    vec![
        (
            "send-user-message",
            written(&SendUserMessageResponse { delivered: true }),
        ),
        ("move-task", written(&MoveTaskResponse { ok: true })),
        (
            "answer-permission-prompt",
            written(&AnswerPermissionPromptResponse { answered: true }),
        ),
        (
            "interactive-terminal",
            written(&InteractiveTerminalResponse::Write { written: true }),
        ),
        (
            "interactive-terminal",
            written(&InteractiveTerminalResponse::Resize {
                resized: true,
                cols_changed: false,
            }),
        ),
        (
            "interactive-terminal",
            written(&InteractiveTerminalResponse::ReleaseSize { released: true }),
        ),
        (
            "board-tool-read",
            written(&BoardToolResponse { result: json!([1]) }),
        ),
        (
            "board-tool-write",
            written(&BoardToolResponse { result: json!([1]) }),
        ),
        (
            "register-push",
            written(&RegisterPushResponse { registered: false }),
        ),
        (
            "command-terminal",
            written(&CommandTerminalResponse::Stop(
                CommandTerminalStopResponse { ok: AlwaysTrue },
            )),
        ),
        (
            "upload-attachment",
            written(&UploadAttachmentResponse::Discard(UploadDiscardResponse {
                discarded: true,
            })),
        ),
        (
            "upload-attachment",
            written(&UploadAttachmentResponse::Paste(UploadPasteResponse {
                pasted: true,
            })),
        ),
    ]
}

/// The members are those of the original's types.
#[test]
fn answers_without_a_parser() {
    let written: Vec<Value> = answers_without_a_reader()
        .into_iter()
        .map(|(_, written)| written.value)
        .collect();
    let original = json!([
        { "delivered": true },
        { "ok": true },
        { "answered": true },
        { "written": true },
        { "resized": true, "colsChanged": false },
        { "released": true },
        { "result": [1] },
        { "result": [1] },
        { "registered": false },
        { "ok": true },
        { "discarded": true },
        { "pasted": true },
    ]);
    assert_eq!(json!(written).to_string(), original.to_string());
}

#[test]
fn constants() {
    for case in cases("payload-constants") {
        case.assert_returns(&json!({
            "priorityFallbackColor": PRIORITY_FALLBACK_COLOR,
            "sharedReadMs": PULL_REQUEST_CHECKS_SHARED_READ_MS,
            "pollMs": PULL_REQUEST_CHECKS_POLL_MS,
            "checksTimeoutMs": PULL_REQUEST_CHECKS_TIMEOUT_MS,
            "problemsTimeoutMs": PULL_REQUEST_PROBLEMS_TIMEOUT_MS,
            "checkStatuses": PullRequestCheckStatus::ALL,
            "uploadMaxBytes": UPLOAD_ATTACHMENT_MAX_BYTES,
            "uploadPieceMaxBytes": UPLOAD_PIECE_MAX_BYTES,
            "uploadIdsMax": UPLOAD_IDS_PER_REQUEST_MAX,
            "artifactsMax": BOARD_TASK_ARTIFACTS_MAX,
            "artifactUrlMax": BOARD_TASK_ARTIFACT_URL_MAX_LENGTH,
            "issueLinksMax": BOARD_TASK_ISSUE_LINKS_MAX,
            "issueLinkUrlMax": BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH,
            "waitKinds": PermissionWaitKind::ALL,
            "pausedBy": PausedBy::ALL,
            "columnRoles": BoardColumnRole::ALL,
            "diffStatuses": DiffFileStatus::ALL,
        }));
    }
}

#[test]
fn column_roles() {
    for case in cases("column-roles") {
        let role: Option<String> = case.argument(0);
        case.assert_returns(&[is_todo_role(role.as_deref()), is_done_role(role.as_deref())]);
    }
}
