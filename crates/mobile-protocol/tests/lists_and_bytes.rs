//! The small parts everything else is built on: the version, base64url, session frames, relay addresses,
//! fingerprints and the capability lists.

use kangentic_mobile_protocol::capabilities::board_tools::{BoardToolReadName, BoardToolWriteName};
use kangentic_mobile_protocol::capabilities::levels::{
    MOBILE_CONTROL_VERBS, MOBILE_VIEW_VERBS, MobileAccessLevel, capabilities_for_level,
    level_for_capabilities, same_verb_set,
};
use kangentic_mobile_protocol::capabilities::verbs::{CapabilitySet, CapabilityVerb};
use kangentic_mobile_protocol::pairing::relay_address::{MAX_RELAY_ADDRESS_LENGTH, is_secure_relay_address};
use kangentic_mobile_protocol::roster::fingerprint::format_key_fingerprint;
use kangentic_mobile_protocol::version::{PROTOCOL_VERSION, encode_protocol_version};
use kangentic_mobile_protocol::wire::base64url::{base64_url_decode, base64_url_encode};
use kangentic_mobile_protocol::wire::json_value::{decode_text, parse_json, to_json_bytes};
use kangentic_mobile_protocol::wire::session_frame::{
    SessionFrameKind, unwrap_session_frame, wrap_session_frame,
};
use kangentic_port_fixtures::{Case, load};
use serde_json::json;

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[test]
fn constants() {
    for case in cases("constants") {
        case.assert_returns(&json!({
            "protocolVersion": PROTOCOL_VERSION,
            "maxRelayAddressLength": MAX_RELAY_ADDRESS_LENGTH,
            "capabilityVerbs": CapabilityVerb::ALL,
            "viewVerbs": MOBILE_VIEW_VERBS,
            "controlVerbs": MOBILE_CONTROL_VERBS,
            "boardToolReadNames": BoardToolReadName::ALL,
            "boardToolWriteNames": BoardToolWriteName::ALL,
        }));
    }
}

#[test]
fn protocol_version() {
    for case in cases("encode-protocol-version") {
        case.assert_returns(&encode_protocol_version(&case.argument::<String>(0)));
    }
}

#[test]
fn base64url() {
    for case in cases("base64-url-encode") {
        case.assert_returns(&base64_url_encode(&case.argument::<Vec<u8>>(0)));
    }
    for case in cases("base64-url-decode") {
        case.assert_result(&base64_url_decode(&case.argument::<String>(0)));
    }
}

#[test]
fn json() {
    for case in cases("json-text") {
        let value = parse_json(&case.argument::<String>(0)).unwrap();
        case.assert_returns(&String::from_utf8(to_json_bytes(&value).unwrap()).unwrap());
    }
    for case in cases("json-half-emoji") {
        case.assert_result(&parse_json(&case.argument::<String>(0)));
    }
    for case in cases("decode-text") {
        case.assert_returns(&decode_text(&case.argument::<Vec<u8>>(0)));
    }
}

#[test]
fn session_frames() {
    for case in cases("wrap-session-frame") {
        let kind = match case.argument::<u8>(0) {
            0 => SessionFrameKind::Handshake,
            _ => SessionFrameKind::Application,
        };
        case.assert_returns(&wrap_session_frame(kind, &case.argument::<Vec<u8>>(1)));
    }
    for case in cases("unwrap-session-frame") {
        let frame = case.argument::<Vec<u8>>(0);
        case.assert_result(
            &unwrap_session_frame(&frame)
                .map(|(kind, payload)| json!({ "kind": kind as u8, "payload": payload })),
        );
    }
}

#[test]
fn relay_addresses() {
    for case in cases("is-secure-relay-address") {
        case.assert_returns(&is_secure_relay_address(&case.argument::<String>(0)));
    }
}

#[test]
fn fingerprints() {
    for case in cases("format-key-fingerprint") {
        case.assert_returns(&format_key_fingerprint(
            &case.argument::<String>(0),
            case.argument(1),
        ));
    }
}

#[test]
fn capability_lists() {
    for case in cases("capability-set-from-array") {
        case.assert_returns(&CapabilitySet::from_names(case.argument::<Vec<String>>(0)).to_vec());
    }
    for case in cases("capabilities-for-level") {
        case.assert_returns(&capabilities_for_level(case.argument::<MobileAccessLevel>(0)));
    }
    for case in cases("same-verb-set") {
        case.assert_returns(&same_verb_set(
            &case.argument::<Vec<String>>(0),
            &case.argument::<Vec<String>>(1),
        ));
    }
    for case in cases("level-for-capabilities") {
        case.assert_returns(&level_for_capabilities(&case.argument::<Vec<String>>(0)));
    }
}

proptest::proptest! {
    #[test]
    fn base64url_reads_back_what_it_wrote(bytes: Vec<u8>) {
        proptest::prop_assert_eq!(base64_url_decode(&base64_url_encode(&bytes)), Ok(bytes));
    }
}
