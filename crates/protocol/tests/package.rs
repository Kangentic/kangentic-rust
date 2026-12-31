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

use crate::payloads::{answers_without_a_reader, read, samples_without_a_member};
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
    True,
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

/// How a value of the crate has a member of a type of the package.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    Written,
    /// The type has it, and this value does not.
    LeftOut,
    /// It is not there, and the type does not say what it left out.
    Absent,
}

type IsKind = fn(&Kind) -> bool;

/// What one side does alone, done to what the package says.
type Change = fn(&mut Package);

/// The types with their members, as the values of the crate have them.
type Seen = Vec<(String, String, Way)>;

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
            | (Kind::Flag, Shape::Flag(_))
            | (Kind::True, Shape::Flag(true))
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
                // For an object or a list, report why its type does not fit, not that it is no text.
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
        let Some(members) = self.types.get(name) else {
            return Err(format!("the package has no type {name}"));
        };
        let mut seen = Vec::new();
        let written = object.members.iter().map(|(name, _)| (name, Way::Written));
        let left_out = object.left_out.iter().map(|name| (name, Way::LeftOut));
        for (member, way) in written.chain(left_out) {
            if member_of(members, member).is_none() {
                return Err(format!("{name} has no {member} in the package"));
            }
            if way == Way::LeftOut && members.contains_key(member) {
                return Err(format!(
                    "{name}.{member} is always there in the package, and can be missing here"
                ));
            }
            seen.push((name.to_owned(), member.clone(), way));
        }
        for member in members.keys() {
            let (member, is_optional) = named(member);
            if seen.iter().any(|(_, there, _)| there == member) {
                continue;
            }
            // A type that does not say what it left out can miss an optional member. Another value has it.
            if object.is_whole || !is_optional {
                return Err(format!("{name} has {member} in the package, and not here"));
            }
            seen.push((name.to_owned(), member.to_owned(), Way::Absent));
        }
        for (member, shape) in &object.members {
            if let Some(kind) = member_of(members, member) {
                seen.extend(self.fit(kind, shape, &format!("{name}.{member}"))?);
            }
        }
        Ok(seen)
    }

    /// The members that take this kind, by their types.
    fn places_of(&self, is_it: IsKind) -> BTreeSet<String> {
        let members = self.types.iter().flat_map(|(name, members)| {
            members
                .iter()
                .filter(move |(_, kind)| kind.holds(is_it))
                .map(move |(member, _)| format!("{name}.{}", named(member).0))
        });
        members.collect()
    }
}

impl Kind {
    fn holds(&self, is_it: IsKind) -> bool {
        is_it(self)
            || match self {
                Self::List(kind) | Self::Map(kind) => kind.holds(is_it),
                Self::Either(kinds) => kinds.iter().any(|kind| kind.holds(is_it)),
                _ => false,
            }
    }

    /// The names of the types it can be.
    fn type_names(&self) -> BTreeSet<&str> {
        match self {
            Self::Type(name) => BTreeSet::from([name.as_str()]),
            Self::Either(kinds) => kinds.iter().flat_map(Self::type_names).collect(),
            _ => BTreeSet::new(),
        }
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

/// Names every form of an enum with its type in the package. The samples show the members of a form, and
/// nothing shows a form that has no sample, so a new one does not compile here until it has a name. The
/// package has to have a type of that name then, and that type needs a sample in
/// `fixtures/record-payloads.ts`.
macro_rules! every_form {
    ($($type:ident { $($form:pat => $name:literal,)+ })+) => {{
        $(const _: fn(&$type) = |form| match form { $($form => {})+ };)+
        [$((stringify!($type), vec![$($name),+])),+]
    }};
}

fn forms() -> [(&'static str, Vec<&'static str>); 17] {
    every_form! {
        BridgeMessage {
            BridgeMessage::Heartbeat => "HeartbeatMessage",
            BridgeMessage::CapabilityRequest { .. } => "CapabilityRequestMessage",
            BridgeMessage::CapabilityResponse { .. } => "CapabilityResponseMessage",
            BridgeMessage::Event { .. } => "EventMessage",
        }
        BridgeEvent {
            BridgeEvent::Transcript { .. } => "TranscriptEvent",
            BridgeEvent::Activity { .. } => "ActivityEvent",
            BridgeEvent::Terminal { .. } => "TerminalEvent",
            BridgeEvent::TerminalResize { .. } => "TerminalResizeEvent",
            BridgeEvent::Board { .. } => "BoardEvent",
            BridgeEvent::Diff { .. } => "DiffEvent",
        }
        ActivityEventPayload {
            ActivityEventPayload::Activity { .. } => "ActivityEventPayload(activity)",
            ActivityEventPayload::Usage { .. } => "ActivityEventPayload(usage)",
            ActivityEventPayload::Event { .. } => "ActivityEventPayload(event)",
            ActivityEventPayload::Permission { .. } => "ActivityEventPayload(permission)",
            ActivityEventPayload::SessionEnded { .. } => "ActivityEventPayload(session-ended)",
            ActivityEventPayload::Status { .. } => "ActivityEventPayload(status)",
            ActivityEventPayload::MessagePreview { .. } => "ActivityEventPayload(message-preview)",
        }
        TranscriptEventPayload {
            TranscriptEventPayload::Delta { .. } => "TranscriptEventPayload(delta)",
            TranscriptEventPayload::Reset { .. } => "TranscriptEventPayload(reset)",
        }
        TranscriptBlock {
            TranscriptBlock::Text { .. } => "TranscriptBlockWire(text)",
            TranscriptBlock::Thinking { .. } => "TranscriptBlockWire(thinking)",
            TranscriptBlock::ToolUse { .. } => "TranscriptBlockWire(tool_use)",
        }
        TranscriptEntry {
            TranscriptEntry::User { .. } => "TranscriptEntryWire(user)",
            TranscriptEntry::Assistant { .. } => "TranscriptEntryWire(assistant)",
            TranscriptEntry::ToolResult { .. } => "TranscriptEntryWire(tool_result)",
            TranscriptEntry::System { .. } => "TranscriptEntryWire(system)",
        }
        ActivityReason {
            ActivityReason::Idle { .. } => "ActivityReasonWire(idle)",
            ActivityReason::Permission { .. } => "ActivityReasonWire(permission)",
            ActivityReason::Tool { .. } => "ActivityReasonWire(tool)",
            ActivityReason::Subagent { .. } => "ActivityReasonWire(subagent)",
            ActivityReason::BackgroundShell { .. } => "ActivityReasonWire(background-shell)",
            ActivityReason::TurnActive { .. } => "ActivityReasonWire(turn-active)",
        }
        TaskReportSummaryState {
            TaskReportSummaryState::Written { .. } => "TaskReportSummaryStateWire(written)",
            TaskReportSummaryState::Pending => "TaskReportSummaryStateWire(pending)",
            TaskReportSummaryState::Off => "TaskReportSummaryStateWire(off)",
            TaskReportSummaryState::IndexingOff => "TaskReportSummaryStateWire(indexing-off)",
        }
        ReadBoardResponse {
            ReadBoardResponse::Projects(_) => "ReadBoardProjectListResponsePayload",
            ReadBoardResponse::Snapshot(_) => "ReadBoardSnapshotResponsePayload",
            ReadBoardResponse::Archived(_) => "ReadBoardArchivedResponsePayload",
        }
        ReadDiffResponse {
            ReadDiffResponse::Files(_) => "DiffFileListWire",
            ReadDiffResponse::Content(_) => "DiffFileContentWire",
        }
        SendUserMessageRequest {
            SendUserMessageRequest::Message(_) => "SendUserMessageRequestPayload",
            SendUserMessageRequest::PullRequestProblems(_) =>
                "SendPullRequestProblemsRequestPayload",
        }
        InteractiveTerminalAction {
            InteractiveTerminalAction::Write { .. } => "InteractiveTerminalRequestPayload(write)",
            InteractiveTerminalAction::Resize { .. } => "InteractiveTerminalRequestPayload(resize)",
            InteractiveTerminalAction::ReleaseSize =>
                "InteractiveTerminalRequestPayload(release-size)",
        }
        InteractiveTerminalResponse {
            InteractiveTerminalResponse::Write { .. } =>
                "InteractiveTerminalResponsePayload(written)",
            InteractiveTerminalResponse::Resize { .. } =>
                "InteractiveTerminalResponsePayload(resized)",
            InteractiveTerminalResponse::ReleaseSize { .. } =>
                "InteractiveTerminalResponsePayload(released)",
        }
        CommandTerminalRequest {
            CommandTerminalRequest::Start { .. } => "CommandTerminalRequestPayload(start)",
            CommandTerminalRequest::Resume { .. } => "CommandTerminalRequestPayload(resume)",
            CommandTerminalRequest::ListEarlier { .. } =>
                "CommandTerminalRequestPayload(list-earlier)",
            CommandTerminalRequest::Stop { .. } => "CommandTerminalRequestPayload(stop)",
        }
        CommandTerminalResponse {
            CommandTerminalResponse::Start(_) => "CommandTerminalStartResponsePayload",
            CommandTerminalResponse::Stop(_) => "CommandTerminalStopResponsePayload",
            CommandTerminalResponse::Earlier(_) => "CommandTerminalEarlierResponsePayload",
        }
        UploadAttachmentRequest {
            UploadAttachmentRequest::Begin { .. } => "UploadAttachmentRequestPayload(begin)",
            UploadAttachmentRequest::Piece { .. } => "UploadAttachmentRequestPayload(piece)",
            UploadAttachmentRequest::Status { .. } => "UploadAttachmentRequestPayload(status)",
            UploadAttachmentRequest::Finish { .. } => "UploadAttachmentRequestPayload(finish)",
            UploadAttachmentRequest::Discard { .. } => "UploadAttachmentRequestPayload(discard)",
            UploadAttachmentRequest::Paste { .. } => "UploadAttachmentRequestPayload(paste)",
        }
        UploadAttachmentResponse {
            UploadAttachmentResponse::Begin(_) => "UploadAttachmentBeginResponsePayload",
            UploadAttachmentResponse::Piece(_) => "UploadAttachmentPieceResponsePayload",
            UploadAttachmentResponse::Status(_) => "UploadAttachmentStatusResponsePayload",
            UploadAttachmentResponse::Finish(_) => "UploadAttachmentFinishResponsePayload",
            UploadAttachmentResponse::Discard(_) => "UploadAttachmentDiscardResponsePayload",
            UploadAttachmentResponse::Paste(_) => "UploadAttachmentPasteResponsePayload",
        }
    }
}

/// What the desktop answers to each verb, by the names of the package.
const ANSWERS: [(CapabilityVerb, &[&str]); 14] = [
    (
        CapabilityVerb::ReadStream,
        &[
            "ReadStreamResponsePayload",
            "TranscriptWindowResponsePayload",
        ],
    ),
    (
        CapabilityVerb::ReadBoard,
        &[
            "ReadBoardProjectListResponsePayload",
            "ReadBoardSnapshotResponsePayload",
            "ReadBoardArchivedResponsePayload",
        ],
    ),
    (
        CapabilityVerb::ReadDiff,
        &[
            "DiffFileListWire",
            "DiffFileContentWire",
            "PullRequestChecksResponsePayload",
        ],
    ),
    (
        CapabilityVerb::SendUserMessage,
        &[
            "SendUserMessageResponsePayload",
            "SendPullRequestProblemsResponsePayload",
        ],
    ),
    (CapabilityVerb::MoveTask, &["MoveTaskResponsePayload"]),
    (
        CapabilityVerb::AnswerPermissionPrompt,
        &["AnswerPermissionPromptResponsePayload"],
    ),
    (
        CapabilityVerb::InteractiveTerminal,
        &[
            "InteractiveTerminalResponsePayload(written)",
            "InteractiveTerminalResponsePayload(resized)",
            "InteractiveTerminalResponsePayload(released)",
        ],
    ),
    (CapabilityVerb::BoardToolRead, &["BoardToolResponsePayload"]),
    (
        CapabilityVerb::BoardToolWrite,
        &["BoardToolResponsePayload"],
    ),
    (
        CapabilityVerb::RegisterPush,
        &["RegisterPushResponsePayload"],
    ),
    (
        CapabilityVerb::StartSession,
        &["StartSessionResponsePayload"],
    ),
    (
        CapabilityVerb::PauseSession,
        &["PauseSessionResponsePayload"],
    ),
    (
        CapabilityVerb::CommandTerminal,
        &[
            "CommandTerminalStartResponsePayload",
            "CommandTerminalStopResponsePayload",
            "CommandTerminalEarlierResponsePayload",
        ],
    ),
    (
        CapabilityVerb::UploadAttachment,
        &[
            "UploadAttachmentBeginResponsePayload",
            "UploadAttachmentPieceResponsePayload",
            "UploadAttachmentStatusResponsePayload",
            "UploadAttachmentFinishResponsePayload",
            "UploadAttachmentDiscardResponsePayload",
            "UploadAttachmentPasteResponsePayload",
        ],
    ),
];

/// The members that hold any JSON. A value of the crate does not show that its member takes all others too.
const HOLD_ANYTHING: [&str; 5] = [
    "BoardToolRequestPayload.params",
    "BoardToolResponsePayload.result",
    "CapabilityRequestMessage.payload",
    "CapabilityResponseMessage.payload",
    "TranscriptBlockWire(tool_use).input",
];

/// The members that are `AlwaysTrue` in the crate, and one that it writes only when it is true.
const ALWAYS_TRUE: [&str; 4] = [
    "ActivityReasonWire(idle).stopped",
    "CommandTerminalEarlierResponsePayload.ok",
    "CommandTerminalStartResponsePayload.ok",
    "CommandTerminalStopResponsePayload.ok",
];

/// Members that the package lets a value miss, and that the crate always writes: as `null` when an older
/// desktop did not send them, and the action by its name.
const ALWAYS_WRITTEN: [&str; 16] = [
    "BoardColumnWire.spawns_session",
    "BoardTaskWire.artifacts",
    "BoardTaskWire.automations_disabled",
    "BoardTaskWire.issue_links",
    "BoardTaskWire.pausable",
    "BoardTaskWire.paused",
    "BoardTaskWire.paused_by",
    "BoardTaskWire.paused_session_id",
    "BoardTaskWire.pr_merge_readiness",
    "BoardTaskWire.queue_place",
    "BoardTaskWire.resumable",
    "BoardTaskWire.spawn_progress",
    "BoardTaskWire.start_blocked_reason",
    "BoardTaskWire.workflow",
    "BoardTaskWorkflowWire.automations_pausable",
    "InteractiveTerminalRequestPayload(write).action",
];

/// A type the package has for what a value was read as.
fn type_kind(name: &str) -> Kind {
    Kind::Type(name.to_owned())
}

fn messages() -> [(&'static str, BridgeMessage); 5] {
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
            "CapabilityResponseMessage",
            BridgeMessage::CapabilityResponse {
                request_id: "r-1".to_owned(),
                ok: true,
                payload: None,
                error: None,
                code: None,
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

/// The subject of a diff event is flattened into it, so the event does not say what it left out.
fn diff_event() -> Vec<&'static str> {
    const _: fn(&BridgeEvent) = |event| {
        if let BridgeEvent::Diff {
            subject,
            payload: (),
        } = event
        {
            match subject {
                DiffSubject::Task { task_id: _ } | DiffSubject::Project { project_id: _ } => {}
            }
        }
    };
    vec!["kind", "payload", "task_id", "project_id"]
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

/// Every value of the crate that is held against the package, by what read it.
struct Values {
    read: Vec<(String, Shape)>,
    /// The functions of the package that a sample was given to.
    played: BTreeSet<String>,
}

impl Values {
    fn load() -> Self {
        let recorded = cases("payload-changes")
            .into_iter()
            .chain(cases("payload-singles"))
            .map(|case| (case.argument(0), case.argument(1)));
        let mut values = Self {
            read: Vec::new(),
            played: BTreeSet::new(),
        };
        for (name, value) in recorded.chain(samples_without_a_member()) {
            let (name, value): (String, Value) = (name, value);
            let shape = match name.as_str() {
                "isBridgeEvent" => parse_bridge_event(&value).map(|event| shape_of(&event)),
                // It only says yes or no. `parseActivityReasonWire` reads the same.
                "isActivityReasonWire" => None,
                _ => read(&name, &value).ok().map(|written| written.shape),
            };
            values.played.insert(name.clone());
            values.read.extend(shape.map(|shape| (name, shape)));
        }
        values
    }
}

/// All that only one side has, or has in another way.
fn differences(package: &Package, values: &Values) -> BTreeSet<String> {
    let mut wrong = BTreeSet::new();
    let mut seen: BTreeSet<(String, String, Way)> = BTreeSet::new();
    let mut compare = |name: &str, kind: &Kind, shape: &Shape| match package.fit(kind, shape, name)
    {
        Ok(members) => seen.extend(members),
        Err(error) => {
            wrong.insert(format!("{name}: {error}"));
        }
    };
    for (name, shape) in &values.read {
        let kind = package.requests.get(name);
        compare(name, kind.unwrap_or_else(|| &package.readers[name]), shape);
    }
    for (verb, written) in answers_without_a_reader() {
        compare(verb, &package.responses[verb], &written.shape);
    }
    for (name, message) in messages() {
        compare(name, &type_kind(name), &shape_of(&message));
    }
    wrong.extend(differences_by_name(package));
    wrong.extend(differences_of_what_is_there(package, &seen));
    let unplayed = package
        .readers
        .keys()
        .filter(|name| !values.played.contains(*name));
    wrong.extend(unplayed.map(|name| format!("{name}: no sample is given to it")));
    wrong
}

/// What no value of the crate shows: its forms, its answers, and the types that do not say what they left out.
fn differences_by_name(package: &Package) -> BTreeSet<String> {
    let mut wrong = BTreeSet::new();
    for (of, names) in forms() {
        let missing = names
            .iter()
            .filter(|name| !package.types.contains_key(**name));
        wrong.extend(missing.map(|name| format!("{of}: the package has no type {name}")));
        if names.iter().collect::<BTreeSet<_>>().len() < names.len() {
            wrong.insert(format!("{of}: two of its forms have one name"));
        }
    }
    for (verb, answers) in ANSWERS {
        let there = package.responses[verb.as_str()].type_names();
        let here = answers.iter().copied().collect();
        if there != here {
            wrong.insert(format!(
                "{verb} is answered with {there:?} in the package, and here with {here:?}"
            ));
        }
    }
    let kinds: [(&str, IsKind, &[&str]); 2] = [
        (
            "hold any value",
            |kind| matches!(kind, Kind::Anything),
            &HOLD_ANYTHING,
        ),
        (
            "are always true",
            |kind| matches!(kind, Kind::True),
            &ALWAYS_TRUE,
        ),
    ];
    for (what, is_it, here) in kinds {
        let there = package.places_of(is_it);
        let here: BTreeSet<String> = here.iter().map(|&place| place.to_owned()).collect();
        if there != here {
            wrong.insert(format!(
                "{there:?} {what} in the package, and here {here:?}"
            ));
        }
    }

    let mut same_members = |name: &str, members: Vec<&str>, there: BTreeSet<String>| {
        let here: BTreeSet<String> = members.into_iter().map(in_package_style).collect();
        if here != there {
            wrong.insert(format!(
                "{name}: {there:?} in the package, and here {here:?}"
            ));
        }
    };
    let there = |name: &str| package.types.get(name).into_iter().flat_map(BTreeMap::keys);
    for (name, members) in sent_as_bytes() {
        // None of them can be missing, so the mark of an optional one is a difference too.
        same_members(name, members, there(name).cloned().collect());
    }
    for (name, members) in members_beside_unknown()
        .into_iter()
        .chain([("DiffEvent", diff_event())])
    {
        let there = there(name).map(|member| named(member).0.to_owned());
        same_members(name, members, there.collect());
    }
    wrong
}

/// What the types of the package say and no value of the crate has shown.
fn differences_of_what_is_there(
    package: &Package,
    seen: &BTreeSet<(String, String, Way)>,
) -> BTreeSet<String> {
    let bytes: BTreeSet<&str> = sent_as_bytes().iter().map(|(name, _)| *name).collect();
    let has = |name: &str, member: &str, ways: [Way; 2]| {
        ways.iter()
            .any(|way| seen.contains(&(name.to_owned(), member.to_owned(), *way)))
    };
    let mut wrong = BTreeSet::new();
    let mut always_written = BTreeSet::new();
    for (name, members) in &package.types {
        if bytes.contains(name.as_str()) {
            continue;
        }
        for member in members.keys() {
            let (member, is_optional) = named(member);
            let place = format!("{name}.{member}");
            if !has(name, member, [Way::Written, Way::LeftOut]) {
                wrong.insert(format!("{place}: only the package has it"));
            } else if is_optional && !has(name, member, [Way::LeftOut, Way::Absent]) {
                always_written.insert(place);
            }
        }
    }
    let here: BTreeSet<String> = ALWAYS_WRITTEN
        .iter()
        .map(|&place| place.to_owned())
        .collect();
    for place in always_written.symmetric_difference(&here) {
        wrong.insert(format!(
            "{place}: it can be missing on one side only, or no sample is without it"
        ));
    }
    wrong
}

#[test]
fn every_message_has_the_members_of_the_package_and_no_other() {
    let wrong: Vec<String> = differences(&Package::load(), &Values::load())
        .into_iter()
        .collect();
    assert!(
        wrong.is_empty(),
        "the crate and the package differ:\n{}",
        wrong.join("\n")
    );
}

/// Each change is one that the package can make alone, or that leaves the crate alone with what it has.
#[test]
fn a_change_of_one_side_alone_is_a_difference() {
    fn rename(package: &mut Package, name: &str, from: &str, to: &str) {
        let members = package.types.get_mut(name).unwrap();
        let kind = members.remove(from).unwrap();
        members.insert(to.to_owned(), kind);
    }
    fn set(package: &mut Package, name: &str, member: &str, kind: Kind) {
        let members = package.types.get_mut(name).unwrap();
        members.insert(member.to_owned(), kind);
    }
    let changes: [(&str, Change); 15] = [
        ("a form of the crate alone", |package| {
            package.types.remove("TerminalResizeEvent").unwrap();
        }),
        (
            "a form of the crate alone that no reader takes",
            |package| {
                package
                    .types
                    .remove("InteractiveTerminalResponsePayload(released)")
                    .unwrap();
            },
        ),
        ("a type of the package alone", |package| {
            package.types.insert(
                "LaterEvent".to_owned(),
                BTreeMap::from([("kind".to_owned(), Kind::Text)]),
            );
        }),
        ("a member of the crate alone", |package| {
            package
                .types
                .get_mut("BoardTaskWire")
                .unwrap()
                .remove("title")
                .unwrap();
        }),
        ("a member of the package alone", |package| {
            set(package, "BoardTaskArtifactWire", "addedOn?", Kind::Text);
        }),
        ("a member that only the package can miss", |package| {
            rename(
                package,
                "SendUserMessageResponsePayload",
                "delivered",
                "delivered?",
            );
        }),
        ("a member that only the crate can miss", |package| {
            rename(
                package,
                "SendUserMessageRequestPayload",
                "uploadIds?",
                "uploadIds",
            );
        }),
        ("a member of a diff event in the crate alone", |package| {
            package
                .types
                .get_mut("DiffEvent")
                .unwrap()
                .remove("projectId?")
                .unwrap();
        }),
        (
            "a member of the pairing code that can be missing",
            |package| {
                rename(package, "PairingQrPayload", "expiresAt", "expiresAt?");
            },
        ),
        ("another answer to a verb", |package| {
            let other = package.responses["pause-session"].clone();
            package.responses.insert("start-session".to_owned(), other);
        }),
        ("one answer to a verb less", |package| {
            let one = type_kind("ReadStreamResponsePayload");
            package.responses.insert("read-stream".to_owned(), one);
        }),
        ("a reader without a sample", |package| {
            let one = type_kind("PriorityLevelWire");
            package
                .readers
                .insert("parsePriorityLevelWire".to_owned(), one);
        }),
        ("a member that takes any value", |package| {
            set(package, "TerminalEvent.payload", "data", Kind::Anything);
        }),
        ("a member that was always true", |package| {
            set(
                package,
                "CommandTerminalStopResponsePayload",
                "ok",
                Kind::Flag,
            );
        }),
        ("a member of another kind", |package| {
            set(
                package,
                "MoveTaskRequestPayload",
                "targetPosition",
                Kind::Text,
            );
        }),
    ];
    let values = Values::load();
    let before = differences(&Package::load(), &values);
    for (what, change) in changes {
        let mut package = Package::load();
        change(&mut package);
        assert_ne!(
            differences(&package, &values),
            before,
            "nobody notices {what}"
        );
    }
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
