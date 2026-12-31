//! The crate and the npm package `@kangentic/protocol` have the same messages, down to each member.
//!
//! `fixtures/package-types.json` is what the package's types say. `scripts/port-protocol-types.mjs` writes
//! it, and a check of each pull request fails when the package has moved on. So a member that only one
//! side has fails here or there. The crate comes first, and the page
//! `docs/integrations/mobile-bridge/changing-the-protocol.md` says how a change is made.

use std::collections::{BTreeMap, BTreeSet};

use kangentic_protocol::capabilities::board_tools::{BoardToolReadName, BoardToolWriteName};
use kangentic_protocol::capabilities::levels::{
    MOBILE_CONTROL_VERBS, MOBILE_VIEW_VERBS, MobileAccessLevel,
};
use kangentic_protocol::capabilities::task_report::{
    TaskReportChangesEmptyReason, TaskReportSummaryState,
};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::crypto::primitives::{ED25519_KEY_LENGTH, X25519_KEY_LENGTH};
use kangentic_protocol::crypto::push::{
    PUSH_CLEAR_DATA_KEY, PUSH_ENVELOPE_DATA_KEY, PUSH_ENVELOPE_MAX_AGE_MS,
    PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS, PushCategory, PushSessionKind,
};
use kangentic_protocol::crypto::secretstream::FrameTag;
use kangentic_protocol::events::event::{
    ActivityEventPayload, BoardChange, BridgeEvent, DiffSubject, parse_bridge_event,
};
use kangentic_protocol::events::payloads::{
    ActivityReason, ActivityState, BOARD_TASK_ARTIFACT_URL_MAX_LENGTH, BOARD_TASK_ARTIFACTS_MAX,
    BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH, BOARD_TASK_ISSUE_LINKS_MAX, BoardColumnRole,
    DiffFileStatus, PausedBy, PermissionWaitKind, TranscriptBlock, TranscriptEntry,
    TranscriptEventPayload, TranscriptSystemSubtype,
};
use kangentic_protocol::pairing::qr::{PAIRING_URI_SCHEME, PairingQrPayload};
use kangentic_protocol::pairing::relay_address::MAX_RELAY_ADDRESS_LENGTH;
use kangentic_protocol::roster::entry::{DeviceRoster, RosterDevice, RosterDeviceEntry};
use kangentic_protocol::version::PROTOCOL_VERSION;
use kangentic_protocol::wire::framing::{
    COMPRESSION_THRESHOLD, MAX_DECODED_LENGTH, MAX_FRAME_LENGTH,
};
use kangentic_protocol::wire::messages::{BridgeMessage, CapabilityErrorCode};
use kangentic_protocol::wire::payloads::{
    CommandTerminalRequest, CommandTerminalResponse, InteractiveTerminalAction,
    InteractiveTerminalResponse, PRIORITY_FALLBACK_COLOR, PULL_REQUEST_CHECKS_POLL_MS,
    PULL_REQUEST_CHECKS_SHARED_READ_MS, PULL_REQUEST_CHECKS_TIMEOUT_MS,
    PULL_REQUEST_PROBLEMS_TIMEOUT_MS, PullRequestCheckStatus, PullRequestProblemsOutcome,
    PushPlatform, ReadBoardAction, ReadBoardResponse, ReadBoardView, ReadDiffAction,
    ReadDiffResponse, ReadDiffScope, ReadStreamAction, RegisterPushAction, SendUserMessageRequest,
    SessionStatus, StartSessionOutcome, UPLOAD_ATTACHMENT_MAX_BYTES, UPLOAD_IDS_PER_REQUEST_MAX,
    UPLOAD_PIECE_MAX_BYTES, UploadAttachmentRequest, UploadAttachmentResponse,
};
use kangentic_protocol::wire::session_frame::SessionFrameKind;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::payloads::{answers_without_a_reader, read};
use crate::shape::{Object, Shape, shape_of};
use crate::support::cases;

/// What the package says, as the script wrote it.
#[derive(Deserialize)]
struct Package {
    requests: BTreeMap<String, Kind>,
    responses: BTreeMap<String, Kind>,
    readers: BTreeMap<String, Kind>,
    types: BTreeMap<String, BTreeMap<String, Kind>>,
    lists: BTreeMap<String, BTreeSet<String>>,
    values: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Null,
    Flag,
    Number,
    Text,
    Bytes,
    Anything,
    Texts(Vec<String>),
    List(Box<Kind>),
    Map(Box<Kind>),
    Type(String),
    Either(Vec<Kind>),
}

/// A member of a type of the package that a value of the crate has, or can have.
type Seen = Vec<(String, String)>;

impl Package {
    fn load() -> Self {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/package-types.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    /// Whether the package has a type for this value, with the same members.
    fn fit(&self, kind: &Kind, shape: &Shape, place: &str) -> Result<Seen, String> {
        match (kind, shape) {
            (Kind::Anything, _)
            | (Kind::Null, Shape::Null)
            | (Kind::Flag, Shape::Flag)
            | (Kind::Number, Shape::Number)
            | (Kind::Text, Shape::Text(_)) => Ok(Vec::new()),
            (Kind::Texts(texts), Shape::Text(text)) if texts.contains(text) => Ok(Vec::new()),
            (Kind::List(kind), Shape::List(items)) => items
                .iter()
                .map(|item| self.fit(kind, item, place))
                .collect::<Result<Vec<_>, _>>()
                .map(|seen| seen.concat()),
            (Kind::Map(kind), Shape::Object(object)) => object
                .members
                .iter()
                .map(|(_, member)| self.fit(kind, member, place))
                .collect::<Result<Vec<_>, _>>()
                .map(|seen| seen.concat()),
            (Kind::Type(name), Shape::Object(object)) => self.fit_type(name, object),
            (Kind::Either(kinds), _) => {
                // What is wrong with an object says more than that it is no text.
                let holds_more = matches!(shape, Shape::Object(_) | Shape::List(_));
                let mut wrong = Vec::new();
                for kind in kinds {
                    match self.fit(kind, shape, place) {
                        Ok(seen) => return Ok(seen),
                        Err(_) if holds_more && !matches!(kind, Kind::Type(_) | Kind::List(_)) => {}
                        Err(error) => wrong.push(error),
                    }
                }
                Err(wrong.join("\n  or "))
            }
            _ => Err(format!(
                "{place} is {kind:?} in the package, and here {shape:?}"
            )),
        }
    }

    fn fit_type(&self, name: &str, object: &Object) -> Result<Seen, String> {
        let members = &self.types[name];
        let written = object.members.iter().map(|(member, _)| member);
        let here: BTreeSet<&String> = written.chain(&object.left_out).collect();
        let mut seen = Vec::new();
        for member in &here {
            if member_of(members, member).is_none() {
                return Err(format!("{name} has no {member} in the package"));
            }
            seen.push((name.to_owned(), (*member).clone()));
        }
        for member in members.keys() {
            let (member, is_optional) = named(member);
            // A type that does not say what it left out can miss an optional member. Another value has it.
            if !here.contains(&member.to_owned()) && (object.is_whole || !is_optional) {
                return Err(format!("{name} has {member} in the package, and not here"));
            }
        }
        for (member, shape) in &object.members {
            if let Some(kind) = member_of(members, member) {
                seen.extend(self.fit(kind, shape, &format!("{name}.{member}"))?);
            }
        }
        Ok(seen)
    }
}

fn named(member: &str) -> (&str, bool) {
    member
        .strip_suffix('?')
        .map_or((member, false), |member| (member, true))
}

fn member_of<'a>(members: &'a BTreeMap<String, Kind>, member: &str) -> Option<&'a Kind> {
    members
        .get(member)
        .or_else(|| members.get(&format!("{member}?")))
}

/// Takes a value apart into all its members. A new one does not compile here until it is named, and then
/// the package has to have it.
macro_rules! members {
    ($type:ident { $($member:ident),+ $(,)? }) => {{
        const _: fn(&$type) = |$type { $($member: _),+ }| {};
        [$(stringify!($member)),+]
    }};
}

/// As [`members`], for a form of an enum with an `unknown` part. What such a form writes does not say which
/// members it left out. The tag is the member that names the form.
macro_rules! members_beside_unknown {
    ($tag:literal, $type:ident::$form:ident { $($member:ident),* $(,)? }) => {{
        const _: fn(&$type) = |value| {
            if let $type::$form { $($member: _,)* unknown: _ } = value {}
        };
        vec![$tag, $(stringify!($member)),*]
    }};
}

/// Names every form of an enum. The samples show the members of a form, and nothing shows a form that has
/// no sample, so a new one does not compile here until it is named. It needs a sample in
/// `fixtures/record-payloads.ts` then, and its type in the package.
macro_rules! every_form {
    ($($type:ident: $form:pat,)+) => {
        $(const _: fn(&$type) = |$form| {};)+
    };
}

every_form! {
    BridgeMessage: BridgeMessage::Heartbeat | BridgeMessage::CapabilityRequest { .. }
        | BridgeMessage::CapabilityResponse { .. } | BridgeMessage::Event { .. },
    BridgeEvent: BridgeEvent::Transcript { .. } | BridgeEvent::Activity { .. }
        | BridgeEvent::Terminal { .. } | BridgeEvent::TerminalResize { .. }
        | BridgeEvent::Board { .. } | BridgeEvent::Diff { subject: _, payload: () },
    DiffSubject: DiffSubject::Task { .. } | DiffSubject::Project { .. },
    ActivityEventPayload: ActivityEventPayload::Activity { .. } | ActivityEventPayload::Usage { .. }
        | ActivityEventPayload::Event { .. } | ActivityEventPayload::Permission { .. }
        | ActivityEventPayload::SessionEnded { .. } | ActivityEventPayload::Status { .. }
        | ActivityEventPayload::MessagePreview { .. },
    TranscriptEventPayload: TranscriptEventPayload::Delta { .. }
        | TranscriptEventPayload::Reset { .. },
    TranscriptBlock: TranscriptBlock::Text { .. } | TranscriptBlock::Thinking { .. }
        | TranscriptBlock::ToolUse { .. },
    TranscriptEntry: TranscriptEntry::User { .. } | TranscriptEntry::Assistant { .. }
        | TranscriptEntry::ToolResult { .. } | TranscriptEntry::System { .. },
    ActivityReason: ActivityReason::Idle { .. } | ActivityReason::Permission { .. }
        | ActivityReason::Tool { .. } | ActivityReason::Subagent { .. }
        | ActivityReason::BackgroundShell { .. } | ActivityReason::TurnActive { .. },
    TaskReportSummaryState: TaskReportSummaryState::Written { .. } | TaskReportSummaryState::Pending
        | TaskReportSummaryState::Off | TaskReportSummaryState::IndexingOff,
    ReadBoardResponse: ReadBoardResponse::Projects(_) | ReadBoardResponse::Snapshot(_)
        | ReadBoardResponse::Archived(_),
    ReadDiffResponse: ReadDiffResponse::Files(_) | ReadDiffResponse::Content(_),
    SendUserMessageRequest: SendUserMessageRequest::Message(_)
        | SendUserMessageRequest::PullRequestProblems(_),
    InteractiveTerminalAction: InteractiveTerminalAction::Write { .. }
        | InteractiveTerminalAction::Resize { .. } | InteractiveTerminalAction::ReleaseSize,
    InteractiveTerminalResponse: InteractiveTerminalResponse::Write { .. }
        | InteractiveTerminalResponse::Resize { .. }
        | InteractiveTerminalResponse::ReleaseSize { .. },
    CommandTerminalRequest: CommandTerminalRequest::Start { .. }
        | CommandTerminalRequest::Resume { .. } | CommandTerminalRequest::ListEarlier { .. }
        | CommandTerminalRequest::Stop { .. },
    CommandTerminalResponse: CommandTerminalResponse::Start(_) | CommandTerminalResponse::Stop(_)
        | CommandTerminalResponse::Earlier(_),
    UploadAttachmentRequest: UploadAttachmentRequest::Begin { .. }
        | UploadAttachmentRequest::Piece { .. } | UploadAttachmentRequest::Status { .. }
        | UploadAttachmentRequest::Finish { .. } | UploadAttachmentRequest::Discard { .. }
        | UploadAttachmentRequest::Paste { .. },
    UploadAttachmentResponse: UploadAttachmentResponse::Begin(_)
        | UploadAttachmentResponse::Piece(_) | UploadAttachmentResponse::Status(_)
        | UploadAttachmentResponse::Finish(_) | UploadAttachmentResponse::Discard(_)
        | UploadAttachmentResponse::Paste(_),
}

/// A type the package has for what a value was read as.
fn type_kind(name: &str) -> Kind {
    Kind::Type(name.to_owned())
}

fn messages() -> [(&'static str, BridgeMessage); 4] {
    let event = json!({ "kind": "diff", "taskId": "t-1", "payload": null });
    [
        ("HeartbeatMessage", BridgeMessage::Heartbeat),
        (
            "CapabilityRequestMessage",
            BridgeMessage::CapabilityRequest {
                request_id: "r-1".to_owned(),
                verb: CapabilityVerb::ReadBoard,
                payload: json!({}),
            },
        ),
        (
            "CapabilityResponseMessage",
            BridgeMessage::CapabilityResponse {
                request_id: "r-1".to_owned(),
                ok: false,
                payload: Some(json!({})),
                error: Some("refused".to_owned()),
                code: Some(CapabilityErrorCode::NotGranted.into()),
            },
        ),
        (
            "EventMessage",
            BridgeMessage::Event {
                event: parse_bridge_event(&event).unwrap(),
            },
        ),
    ]
}

/// `static_public_key` as the package writes it.
fn in_package_style(member: &str) -> String {
    let mut words = member.split('_');
    let first = words.next().unwrap_or_default().to_owned();
    words.fold(first, |name, word| {
        name + &word[..1].to_uppercase() + &word[1..]
    })
}

fn members_beside_unknown() -> Vec<(&'static str, Vec<&'static str>)> {
    macro_rules! named {
        ($($name:literal $tag:literal $type:ident::$form:ident { $($member:ident),* }),+ $(,)?) => {
            vec![$(($name, members_beside_unknown!($tag, $type::$form { $($member),* }))),+]
        };
    }
    named![
        "TranscriptBlockWire(text)" "type" TranscriptBlock::Text { text },
        "TranscriptBlockWire(thinking)" "type" TranscriptBlock::Thinking { text },
        "TranscriptBlockWire(tool_use)" "type" TranscriptBlock::ToolUse { id, name, input },
        "TranscriptEntryWire(user)" "kind" TranscriptEntry::User { uuid, ts, text },
        "TranscriptEntryWire(assistant)" "kind"
            TranscriptEntry::Assistant { uuid, ts, model, agent_name, usage, blocks },
        "TranscriptEntryWire(tool_result)" "kind"
            TranscriptEntry::ToolResult { uuid, ts, tool_use_id, content, is_error },
        "TranscriptEntryWire(system)" "kind"
            TranscriptEntry::System { uuid, ts, subtype, text },
        "ActivityReasonWire(idle)" "kind" ActivityReason::Idle { since, stopped },
        "ActivityReasonWire(permission)" "kind" ActivityReason::Permission { since, wait_kind },
        "ActivityReasonWire(tool)" "kind" ActivityReason::Tool { pending_count, current_tool },
        "ActivityReasonWire(subagent)" "kind" ActivityReason::Subagent { depth },
        "ActivityReasonWire(background-shell)" "kind"
            ActivityReason::BackgroundShell { count, ids },
        "ActivityReasonWire(turn-active)" "kind" ActivityReason::TurnActive {},
    ]
}

/// What is not sent as JSON: the code to scan, and the list of phones. Their bytes have recordings of their own.
fn sent_as_bytes() -> Vec<(&'static str, Vec<&'static str>)> {
    let entry = members!(RosterDeviceEntry { device, signature });
    let device = members!(RosterDevice {
        device_id,
        static_public_key,
        display_name,
        capabilities,
        paired_at,
        expires_at,
    });
    let entry = entry.into_iter().filter(|member| *member != "device");
    vec![
        (
            "PairingQrPayload",
            members!(PairingQrPayload {
                desktop_static_public_key,
                pairing_token,
                relay_address,
                expires_at,
                protocol_version,
            })
            .to_vec(),
        ),
        (
            "RosterDeviceEntry",
            device.into_iter().chain(entry).collect(),
        ),
        (
            "DeviceRoster",
            members!(DeviceRoster {
                master_signing_public_key,
                devices
            })
            .to_vec(),
        ),
    ]
}

#[test]
fn every_message_has_the_members_of_the_package_and_no_other() {
    let package = Package::load();
    let mut wrong = BTreeSet::new();
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    let mut compare = |name: &str, kind: &Kind, shape: &Shape| match package.fit(kind, shape, name)
    {
        Ok(members) => seen.extend(members),
        Err(error) => {
            wrong.insert(format!("{name}: {error}"));
        }
    };

    for case in cases("payload-changes")
        .iter()
        .chain(&cases("payload-singles"))
    {
        let name: String = case.argument(0);
        let value: Value = case.argument(1);
        if name == "isBridgeEvent" {
            if let Some(event) = parse_bridge_event(&value) {
                compare(&name, &package.readers[&name], &shape_of(&event));
            }
        } else if name != "isActivityReasonWire"
            && let Ok(written) = read(&name, &value)
        {
            let kind = package.requests.get(&name);
            let kind = kind.unwrap_or_else(|| &package.readers[&name]);
            compare(&name, kind, &written.shape);
        }
    }
    for (verb, written) in answers_without_a_reader() {
        compare(verb, &package.responses[verb], &written.shape);
    }
    for (name, message) in messages() {
        compare(name, &type_kind(name), &shape_of(&message));
    }
    for (name, members) in sent_as_bytes().into_iter().chain(members_beside_unknown()) {
        let here: BTreeSet<String> = members.into_iter().map(in_package_style).collect();
        let there: BTreeSet<String> = package.types[name]
            .keys()
            .map(|member| named(member).0.to_owned())
            .collect();
        if here != there {
            wrong.insert(format!(
                "{name}: {there:?} in the package, and here {here:?}"
            ));
        }
    }

    let bytes: BTreeSet<&str> = sent_as_bytes().iter().map(|(name, _)| *name).collect();
    let written = |name: &&String| !bytes.contains(name.as_str());
    for name in package.types.keys().filter(written) {
        let members = &package.types[name];
        for member in members.keys() {
            let member = named(member).0.to_owned();
            if !seen.contains(&(name.clone(), member.clone())) {
                wrong.insert(format!("{name}.{member}: only the package has it"));
            }
        }
    }
    let wrong: Vec<String> = wrong.into_iter().collect();
    assert!(
        wrong.is_empty(),
        "the crate and the package differ:\n{}",
        wrong.join("\n")
    );
}

/// The verbs each side answers. A verb without a type for its request or its answer is one that a side forgot.
#[test]
fn every_verb_has_a_request_and_an_answer_in_the_package() {
    let package = Package::load();
    let verbs: BTreeSet<&str> = CapabilityVerb::ALL
        .iter()
        .map(|verb| verb.as_str())
        .collect();
    for messages in [&package.requests, &package.responses] {
        assert_eq!(
            messages.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            verbs
        );
    }
}

#[test]
fn every_list_of_texts_is_the_packages() {
    macro_rules! lists {
        ($($name:literal: $list:ident,)+) => {
            BTreeMap::from([$(($name, texts($list::ALL)),)+])
        };
    }
    let mut here = lists! {
        "ActivityStateWire": ActivityState,
        "BoardColumnRoleWire": BoardColumnRole,
        "BoardEventPayload.change": BoardChange,
        "BoardToolReadName": BoardToolReadName,
        "BoardToolWriteName": BoardToolWriteName,
        "CapabilityErrorCode": CapabilityErrorCode,
        "CapabilityVerb": CapabilityVerb,
        "DiffFileStatusWire": DiffFileStatus,
        "MobileAccessLevel": MobileAccessLevel,
        "PausedByWire": PausedBy,
        "PermissionWaitKindWire": PermissionWaitKind,
        "PullRequestCheckStatusWire": PullRequestCheckStatus,
        "PushCategory": PushCategory,
        "PushSessionKind": PushSessionKind,
        "ReadBoardRequestPayload.action": ReadBoardAction,
        "ReadBoardView": ReadBoardView,
        "ReadDiffRequestPayload.action": ReadDiffAction,
        "ReadDiffScope": ReadDiffScope,
        "ReadStreamRequestPayload.action": ReadStreamAction,
        "ReadStreamSessionStatusWire": SessionStatus,
        "RegisterPushRequestPayload.action": RegisterPushAction,
        "RegisterPushRequestPayload.platform": PushPlatform,
        "SendPullRequestProblemsResponsePayload.outcome": PullRequestProblemsOutcome,
        "StartSessionOutcome": StartSessionOutcome,
        "TaskReportChangesEmptyReasonWire": TaskReportChangesEmptyReason,
        "TranscriptSystemSubtypeWire": TranscriptSystemSubtype,
    };
    let both = &here["BoardToolReadName"] | &here["BoardToolWriteName"];
    here.insert("BoardToolName", both);
    // The crate hands this one on as text, because a phone shows a kind it does not know all the same.
    let kinds = ["column", "global"].map(str::to_owned);
    here.insert("BoardTaskQueuePlaceWire.kind", BTreeSet::from(kinds));
    let here: BTreeMap<String, BTreeSet<String>> = here
        .into_iter()
        .map(|(name, list)| (name.to_owned(), list))
        .collect();
    assert_eq!(Package::load().lists, here);
}

fn texts<T: AsRef<str>>(list: &[T]) -> BTreeSet<String> {
    list.iter().map(|text| text.as_ref().to_owned()).collect()
}

#[test]
fn every_value_the_package_exports_is_the_crates() {
    let mut here = json!({
        "BOARD_COLUMN_ROLES": BoardColumnRole::ALL,
        "BOARD_TASK_ARTIFACTS_WIRE_MAX": BOARD_TASK_ARTIFACTS_MAX,
        "BOARD_TASK_ARTIFACT_URL_WIRE_MAX_LENGTH": BOARD_TASK_ARTIFACT_URL_MAX_LENGTH,
        "BOARD_TASK_ISSUE_LINKS_WIRE_MAX": BOARD_TASK_ISSUE_LINKS_MAX,
        "BOARD_TASK_ISSUE_LINK_URL_WIRE_MAX_LENGTH": BOARD_TASK_ISSUE_LINK_URL_MAX_LENGTH,
        "BOARD_TOOL_READ_NAMES": BoardToolReadName::ALL,
        "BOARD_TOOL_WRITE_NAMES": BoardToolWriteName::ALL,
        "CAPABILITY_VERBS": CapabilityVerb::ALL,
        "COMPRESSION_THRESHOLD": COMPRESSION_THRESHOLD,
        "ED25519_KEY_LENGTH": ED25519_KEY_LENGTH,
        "FrameTag": {
            "Message": u8::from(FrameTag::Message),
            "Rekey": u8::from(FrameTag::Rekey),
            "Final": u8::from(FrameTag::Final),
        },
        "MAX_DECODED_LENGTH": MAX_DECODED_LENGTH,
        "MAX_FRAME_LENGTH": MAX_FRAME_LENGTH,
        "MAX_RELAY_ADDRESS_LENGTH": MAX_RELAY_ADDRESS_LENGTH,
        "MOBILE_CONTROL_VERBS": MOBILE_CONTROL_VERBS,
        "MOBILE_VIEW_VERBS": MOBILE_VIEW_VERBS,
        "PAIRING_URI_SCHEME": PAIRING_URI_SCHEME,
        "PAUSED_BY_WIRE_VALUES": PausedBy::ALL,
        "PERMISSION_WAIT_KINDS": PermissionWaitKind::ALL,
        "PRIORITY_FALLBACK_COLOR": PRIORITY_FALLBACK_COLOR,
        "PROTOCOL_VERSION": PROTOCOL_VERSION,
        "PULL_REQUEST_CHECKS_POLL_MS": PULL_REQUEST_CHECKS_POLL_MS,
        "PULL_REQUEST_CHECKS_SHARED_READ_MS": PULL_REQUEST_CHECKS_SHARED_READ_MS,
        "PULL_REQUEST_CHECKS_TIMEOUT_MS": PULL_REQUEST_CHECKS_TIMEOUT_MS,
        "PULL_REQUEST_CHECK_STATUSES": PullRequestCheckStatus::ALL,
        "PULL_REQUEST_PROBLEMS_TIMEOUT_MS": PULL_REQUEST_PROBLEMS_TIMEOUT_MS,
        "PUSH_CATEGORIES": PushCategory::ALL,
        "PUSH_CLEAR_DATA_KEY": PUSH_CLEAR_DATA_KEY,
        "PUSH_ENVELOPE_DATA_KEY": PUSH_ENVELOPE_DATA_KEY,
        "PUSH_ENVELOPE_MAX_AGE_MS": PUSH_ENVELOPE_MAX_AGE_MS,
        "PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS": PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS,
        "PUSH_SESSION_KINDS": PushSessionKind::ALL,
        "SessionFrameKind": {
            "Handshake": SessionFrameKind::Handshake as u8,
            "Application": SessionFrameKind::Application as u8,
        },
        "UPLOAD_ATTACHMENT_MAX_BYTES": UPLOAD_ATTACHMENT_MAX_BYTES,
        "UPLOAD_IDS_PER_REQUEST_MAX": UPLOAD_IDS_PER_REQUEST_MAX,
        "UPLOAD_PIECE_MAX_BYTES": UPLOAD_PIECE_MAX_BYTES,
        "X25519_KEY_LENGTH": X25519_KEY_LENGTH,
    });
    for code in CapabilityErrorCode::ALL {
        let name = code.as_str().replace('-', "_").to_uppercase() + "_ERROR_CODE";
        here[name] = json!(code);
    }
    let mut there = Package::load().values;
    // The library `snow` has these two. The recordings of the handshakes hold them.
    for pattern in ["KK_PATTERN", "IKPSK0_PATTERN"] {
        assert!(there.remove(pattern).is_some(), "{pattern} is gone");
    }
    let differ: Vec<String> = there
        .iter()
        .filter(|(name, value)| !same(&here[name.as_str()], value))
        .map(|(name, value)| format!("{name}: {value} in the package, and here {}", here[name]))
        .collect();
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    let only_here: Vec<&String> = here
        .as_object()
        .unwrap()
        .keys()
        .filter(|name| !there.contains_key(*name))
        .collect();
    assert!(only_here.is_empty(), "only the crate has {only_here:?}");
}

/// Equal, with 1 and 1.0 the same number.
fn same(left: &Value, right: &Value) -> bool {
    left == right
        || left
            .as_f64()
            .is_some_and(|left| right.as_f64() == Some(left))
}
