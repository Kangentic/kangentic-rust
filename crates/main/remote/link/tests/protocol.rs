//! The frames, the parts and the messages, against what the originals returned.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use bytes::Bytes;
use kangentic_port_fixtures::{Case, load};
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::protocol::frame_codec::{
    FrameDecoder, FrameErrorCode, encode_frame, frame_kind, frame_overflow_size, is_sequenced_kind,
};
use kangentic_remote_link::protocol::host_reply_too_large::host_reply_too_large_error;
use kangentic_remote_link::protocol::message_parts::{
    MAX_SPLIT_MESSAGE_BYTES, MessagePartJoiner, PartHeader, packed_message_bytes, split_message,
};
use kangentic_remote_link::protocol::messages::{
    HelperMethod, HelperToLinkMessage, JsonObject, LinkToHelperMessage, PortMessage,
    host_command_reply_of, is_host_command_not_started, join_port_message, split_port_message,
};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

fn cases(fixture: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), fixture)
}

fn bytes_of(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A JSON argument, or `None` for `undefined`.
fn json_argument(case: &Case, index: usize) -> Option<Value> {
    let is_undefined = case
        .raw_argument(index)
        .is_none_or(|value| value.get("$js").is_some());
    (!is_undefined).then(|| case.argument(index))
}

#[test]
fn encodes_the_same_bytes() {
    for case in cases("encode-frame") {
        let json = json_argument(&case, 2);
        let raw = bytes_of(&case.argument::<Option<String>>(3).unwrap_or_default());
        let frame = encode_frame(case.argument(0), case.argument(1), json.as_ref(), &raw).unwrap();
        case.assert_returns(&hex_of(&frame));
    }
}

/// The text is what `JSON.stringify` gives in Node. A recording cannot hold the input, because its own JSON is
/// in this order already.
#[test]
fn writes_a_body_as_json_stringify_does() {
    let body = json!({ "b": 1.0, "10": 1e21, "2": [] });
    let text = br#"{"2":[],"10":1e+21,"b":1}"#;
    let frame = encode_frame(frame_kind::MESSAGE, 0, Some(&body), &[]).unwrap();
    assert!(frame.ends_with(text));
    let parts = split_message(1, &body, &[], 1024);
    assert!(parts[0].raw.ends_with(text));
}

#[test]
fn names_the_size_of_a_body_that_does_not_fit() {
    for case in cases("encode-frame-overflow") {
        let text = Value::String("x".repeat(case.argument(0)));
        let raw = vec![0; case.argument(1)];
        let failure = encode_frame(frame_kind::MESSAGE, 0, Some(&text), &raw).err();
        case.assert_returns(&failure.map(|error| {
            assert!(frame_overflow_size(&error.to_string()).is_some());
            json!({
                "message": error.to_string(),
                "jsonBytes": error.json_bytes,
                "rawBytes": error.raw_bytes,
                "packed": packed_message_bytes(error.json_bytes, error.raw_bytes),
            })
        }));
    }
}

#[test]
fn reads_the_size_an_older_helper_names() {
    for case in cases("frame-overflow-size") {
        case.assert_returns(&frame_overflow_size(&case.argument::<String>(0)));
    }
}

#[test]
fn knows_which_kinds_are_sequenced() {
    for case in cases("is-sequenced-kind") {
        case.assert_returns(&is_sequenced_kind(case.argument(0)));
    }
}

#[test]
fn decodes_the_same_frames_and_finds_the_same_damage() {
    for case in cases("decode-frames") {
        let mut decoder = FrameDecoder::new(case.argument(0));
        let pushed: Vec<Value> = case
            .argument::<Vec<String>>(1)
            .iter()
            .map(|chunk| match decoder.push(&bytes_of(chunk)) {
                Ok(frames) => frames
                    .into_iter()
                    .map(|frame| {
                        let mut seen = Map::new();
                        seen.insert("kind".into(), frame.kind.into());
                        seen.insert("sequenced".into(), frame.is_sequenced().into());
                        seen.insert("offset".into(), frame.offset.into());
                        if let Some(json) = frame.json {
                            seen.insert("json".into(), json);
                        }
                        seen.insert("raw".into(), hex_of(&frame.raw).into());
                        seen.insert("byteLength".into(), frame.byte_length.into());
                        Value::Object(seen)
                    })
                    .collect(),
                Err(error) => {
                    let message = (error.code != FrameErrorCode::BadJson).then_some(error.message);
                    json!({ "code": error.code.as_str(), "message": message })
                }
            })
            .collect();
        case.assert_returns(&json!({
            "pushed": pushed,
            "nextOffset": decoder.next_offset(),
            "bufferedBytes": decoder.buffered_bytes(),
        }));
    }
}

#[test]
fn splits_a_message_into_the_same_parts() {
    for case in cases("split-message") {
        let raw = bytes_of(&case.argument::<String>(2));
        let parts = split_message(case.argument(0), &case.argument(1), &raw, case.argument(3));
        let parts: Vec<Value> = parts
            .iter()
            .map(|part| json!({ "json": part.header.to_json(), "raw": hex_of(&part.raw) }))
            .collect();
        case.assert_returns(&parts);
    }
}

#[test]
fn joins_parts_and_drops_the_rest_of_a_broken_message() {
    for case in cases("join-parts") {
        let max_bytes = case
            .argument::<Option<usize>>(0)
            .unwrap_or(MAX_SPLIT_MESSAGE_BYTES);
        let mut joiner = MessagePartJoiner::new(max_bytes);
        let results: Vec<Value> = case
            .argument::<Vec<Value>>(1)
            .iter()
            .map(|step| {
                if step == "abandon" {
                    joiner.abandon();
                    return Value::Null;
                }
                let header = PartHeader {
                    split_id: step["splitId"].as_u64().unwrap(),
                    index: step["index"].as_u64().unwrap(),
                    last: step["last"].as_bool().unwrap(),
                };
                match joiner.push(header, &bytes_of(step["hex"].as_str().unwrap())) {
                    Ok(None) => Value::Null,
                    Ok(Some(message)) => {
                        json!({ "json": message.json, "raw": hex_of(&message.raw) })
                    }
                    Err(error) => json!({ "error": error.to_string() }),
                }
            })
            .collect();
        case.assert_returns(&results);
    }
}

#[test]
fn names_a_reply_that_is_too_large() {
    for case in cases("host-reply-too-large") {
        let error = host_reply_too_large_error(&case.argument::<String>(0), case.argument(1));
        case.assert_returns(
            &json!({ "name": error.name, "code": error.code, "message": error.message }),
        );
    }
}

#[test]
fn reads_what_a_link_sends() {
    for case in cases("parse-link-message") {
        case.assert_returns(
            &LinkToHelperMessage::parse(case.argument(0)).map(LinkToHelperMessage::into_json),
        );
    }
}

#[test]
fn reads_what_a_helper_sends() {
    for case in cases("parse-helper-message") {
        case.assert_returns(
            &HelperToLinkMessage::parse(case.argument(0)).map(HelperToLinkMessage::into_json),
        );
    }
}

#[test]
fn moves_a_port_messages_text_out_and_back() {
    for case in cases("split-port-message") {
        let (body, raw) = split_port_message(PortMessage(case.argument(0)));
        case.assert_returns(&json!({ "body": body, "raw": raw.map(|raw| hex_of(&raw)) }));
    }
    for case in cases("join-port-message") {
        let raw = bytes_of(&case.argument::<String>(1));
        case.assert_returns(&join_port_message(PortMessage(case.argument(0)), &raw));
    }
}

#[test]
fn reads_a_host_commands_answers() {
    for case in cases("host-command-reply-of") {
        let reply: Option<JsonObject> =
            host_command_reply_of(&case.argument::<String>(0), case.argument(1));
        case.assert_returns(&reply);
    }
    for case in cases("is-host-command-not-started") {
        case.assert_returns(&is_host_command_not_started(&case.argument::<String>(0)));
    }
}

#[test]
fn knows_when_each_method_shipped() {
    let since: Map<String, Value> = HelperMethod::ALL
        .iter()
        .map(|method| {
            assert_eq!(HelperMethod::from_name(method.as_str()), Some(*method));
            (method.as_str().to_owned(), method.since().into())
        })
        .collect();
    cases("helper-method-since")[0].assert_returns(&since);
}

#[test]
fn carries_an_error_over_the_wire() {
    for case in cases("pty-host-error") {
        case.assert_returns(&RemoteError::from_wire(&case.argument(0)).to_wire());
    }
}

proptest! {
    /// Whatever pieces a stream arrives in, the frames are those that were sent.
    #[test]
    fn decodes_what_was_encoded_in_any_pieces(
        messages in prop::collection::vec((".{0,12}", prop::collection::vec(any::<u8>(), 0..80)), 1..8),
        cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..12),
    ) {
        let mut stream = Vec::new();
        for (text, raw) in &messages {
            let frame = encode_frame(frame_kind::MESSAGE, stream.len() as u64, Some(&json!(text)), raw).unwrap();
            stream.extend_from_slice(&frame);
        }
        let mut cuts: Vec<usize> = cuts.iter().map(|cut| cut.index(stream.len())).collect();
        cuts.extend([0, stream.len()]);
        cuts.sort_unstable();
        let mut decoder = FrameDecoder::new(0);
        let mut decoded = Vec::new();
        for piece in cuts.windows(2) {
            decoded.extend(decoder.push(&stream[piece[0]..piece[1]]).unwrap());
        }
        let decoded: Vec<(Option<Value>, Bytes)> =
            decoded.into_iter().map(|frame| (frame.json, frame.raw)).collect();
        let sent: Vec<(Option<Value>, Bytes)> =
            messages.into_iter().map(|(text, raw)| (Some(json!(text)), raw.into())).collect();
        prop_assert_eq!(decoded, sent);
    }

    /// A stream that lost bytes in the middle never gives a frame that was not sent.
    #[test]
    fn never_gives_a_frame_from_a_damaged_stream(
        sizes in prop::collection::vec(0_usize..300, 1..12),
        start in any::<prop::sample::Index>(),
        lost in 1_usize..600,
    ) {
        let mut stream = Vec::new();
        for (index, size) in sizes.iter().enumerate() {
            let raw = vec![index as u8; *size];
            let frame = encode_frame(frame_kind::MESSAGE, stream.len() as u64, Some(&json!(index)), &raw).unwrap();
            stream.extend_from_slice(&frame);
        }
        let start = start.index(stream.len());
        let mut decoder = FrameDecoder::new(0);
        let whole = decoder.push(&stream[..start]).unwrap();
        for (index, frame) in whole.iter().enumerate() {
            prop_assert_eq!(&frame.json, &Some(json!(index)));
        }
        let after = decoder.push(&stream[stream.len().min(start + lost)..]);
        prop_assert!(after.is_err() || after.is_ok_and(|frames| frames.is_empty()));
    }

    #[test]
    fn joins_what_was_split(text in ".{0,40}", raw in prop::collection::vec(any::<u8>(), 0..200), part in 1_usize..50) {
        let mut joiner = MessagePartJoiner::default();
        let mut joined = None;
        for piece in split_message(7, &json!({ "text": text }), &raw, part) {
            prop_assert!(joined.is_none());
            joined = joiner.push(piece.header, &piece.raw).unwrap();
        }
        let joined = joined.unwrap();
        prop_assert_eq!(joined.json, json!({ "text": text }));
        prop_assert_eq!(joined.raw, Bytes::from(raw));
    }
}
