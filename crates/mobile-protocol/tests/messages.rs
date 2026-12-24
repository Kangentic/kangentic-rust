//! Messages and their frames, the QR code, the signed roster and sealed push notifications.
#![expect(clippy::unwrap_used, reason = "the helpers here run only in tests")]

mod support;

use jiff::Timestamp;
use kangentic_mobile_protocol::crypto::primitives::Ed25519KeyPair;
use kangentic_mobile_protocol::crypto::push::{
    PUSH_CLEAR_DATA_KEY, PUSH_ENVELOPE_DATA_KEY, PUSH_ENVELOPE_MAX_AGE_MS, PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS,
    PushCategory, PushError, PushSessionKind, open_push_clear, open_push_envelope,
    parse_push_clear_plaintext, parse_push_envelope_plaintext, seal_push_clear, seal_push_envelope,
    sealed_push_blob_length,
};
use kangentic_mobile_protocol::events::event::parse_bridge_event;
use kangentic_mobile_protocol::pairing::qr::{
    PAIRING_URI_SCHEME, PairingQrPayload, decode_pairing_qr_payload, encode_pairing_qr_payload,
};
use kangentic_mobile_protocol::roster::entry::{
    DeviceRoster, RosterDevice, RosterDeviceEntry, roster_capabilities,
};
use kangentic_mobile_protocol::wire::framing::{
    COMPRESSION_THRESHOLD, DecodeError, MAX_DECODED_LENGTH, MAX_FRAME_LENGTH, decode_message, encode_message,
    encode_message_failure,
};
use kangentic_mobile_protocol::wire::messages::{BridgeMessage, CapabilityErrorCode, ReceivedEvent};
use kangentic_port_fixtures::Case;
use serde::Deserialize;
use serde_json::{Value, json};
use support::{CountingRandom, bytes, cases, hex, recorded_key, unhex};

fn array<const N: usize>(text: &str) -> [u8; N] {
    unhex(text).try_into().unwrap()
}

#[test]
fn constants() {
    let mut codes: Vec<&str> = CapabilityErrorCode::ALL
        .iter()
        .map(|code| code.as_str())
        .collect();
    codes.sort_unstable();
    for case in cases("message-constants") {
        case.assert_returns(&json!({
            "maxFrameLength": MAX_FRAME_LENGTH,
            "maxDecodedLength": MAX_DECODED_LENGTH,
            "compressionThreshold": COMPRESSION_THRESHOLD,
            "errorCodes": codes,
            "pairingUriScheme": PAIRING_URI_SCHEME,
            "pushCategories": PushCategory::ALL,
            "pushSessionKinds": PushSessionKind::ALL,
            "pushMaxAgeMs": PUSH_ENVELOPE_MAX_AGE_MS,
            "pushMaxFutureSkewMs": PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS,
            "pushDataKeys": [PUSH_ENVELOPE_DATA_KEY, PUSH_CLEAR_DATA_KEY],
        }));
    }
}

// === The QR code ===

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct QrInput {
    key: String,
    token: String,
    relay_address: String,
    expires_at: String,
    protocol_version: String,
}

#[test]
fn pairing_qr_codes() {
    for case in cases("encode-pairing-qr") {
        let input: QrInput = case.argument(0);
        case.assert_result(&encode_pairing_qr_payload(&PairingQrPayload {
            desktop_static_public_key: array(&input.key),
            pairing_token: array(&input.token),
            relay_address: input.relay_address,
            expires_at: input.expires_at,
            protocol_version: input.protocol_version,
        }));
    }
    for case in cases("decode-pairing-qr") {
        case.assert_result(
            &decode_pairing_qr_payload(&case.argument::<String>(0)).map(|payload| {
                json!({
                    "desktopStaticPublicKey": hex(payload.desktop_static_public_key),
                    "pairingToken": hex(payload.pairing_token),
                    "relayAddress": payload.relay_address,
                    "expiresAt": payload.expires_at,
                    "protocolVersion": payload.protocol_version,
                })
            }),
        );
    }
}

#[test]
fn a_qr_payload_does_not_show_its_token() {
    let payload = PairingQrPayload {
        desktop_static_public_key: [1; 32],
        pairing_token: [0xab; 32],
        relay_address: "wss://relay.example.com".to_owned(),
        expires_at: String::new(),
        protocol_version: "3".to_owned(),
    };
    let shown = format!("{payload:?}");
    assert!(shown.contains("wss://relay.example.com"));
    assert!(!shown.contains("171"), "{shown}");
}

// === The roster ===

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RosterInput {
    device_id: String,
    key: String,
    display_name: String,
    capabilities: Vec<String>,
    paired_at: String,
    expires_at: Option<String>,
}

impl From<RosterInput> for RosterDevice {
    fn from(input: RosterInput) -> Self {
        Self {
            device_id: input.device_id,
            static_public_key: array(&input.key),
            display_name: input.display_name,
            capabilities: input.capabilities,
            paired_at: input.paired_at,
            expires_at: input.expires_at,
        }
    }
}

fn changed(entry: &RosterDeviceEntry, change: impl FnOnce(&mut RosterDevice)) -> RosterDeviceEntry {
    let mut entry = entry.clone();
    change(&mut entry.device);
    entry
}

#[test]
fn roster_entries() {
    for case in cases("roster-entry") {
        let device = RosterDevice::from(case.argument::<RosterInput>(0));
        let secret = bytes(&case, 1);
        let entry = device.clone().sign(&secret).unwrap();
        let verify = |public_key: &[u8], entry: &RosterDeviceEntry| match entry.verify(public_key) {
            Ok(valid) => json!(valid),
            Err(error) => json!({ "error": error.to_string() }),
        };
        let own = Ed25519KeyPair::from_secret_key(secret.try_into().unwrap()).public_key;
        let other = Ed25519KeyPair::from_secret_key(recorded_key(9)).public_key;
        case.assert_returns(&json!({
            "signingBytes": hex(device.signing_bytes()),
            "signature": hex(entry.signature),
            "verified": [
                verify(&own, &entry),
                verify(&other, &entry),
                verify(&own, &changed(&entry, |device| device.display_name = "Another".to_owned())),
                verify(&own, &changed(&entry, |device| device.capabilities.reverse())),
                verify(&[0], &entry),
            ],
            "capabilities": roster_capabilities(&device.capability_set()),
        }));
    }
}

fn device(id: &str) -> RosterDevice {
    RosterDevice {
        device_id: id.to_owned(),
        static_public_key: [0; 32],
        display_name: String::new(),
        capabilities: Vec::new(),
        paired_at: String::new(),
        expires_at: None,
    }
}

#[test]
fn roster_expiry() {
    for case in cases("roster-entry-expired") {
        let device = RosterDevice {
            expires_at: case.argument(0),
            ..device("d-1")
        };
        case.assert_returns(&device.is_expired(case.argument::<Timestamp>(1)));
    }
}

#[test]
fn finding_a_roster_device() {
    for case in cases("find-roster-device") {
        let ids: Vec<String> = case.argument(0);
        let devices = ids.iter().enumerate().map(|(index, id)| RosterDeviceEntry {
            device: RosterDevice {
                display_name: index.to_string(),
                ..device(id)
            },
            signature: [0; 64],
        });
        let roster = DeviceRoster {
            master_signing_public_key: [0; 32],
            devices: devices.collect(),
        };
        let found = roster.find(&case.argument::<String>(1));
        case.assert_returns(&found.map(|entry| &entry.device.display_name));
    }
}

// === Push ===

/// The clock and the keys of the recordings: `key(3)` for the push key, `key(1)` for the phone.
const NOW_MS: f64 = 1_783_987_200_000.0;

#[test]
fn sealing_a_push() {
    for case in cases("seal-push") {
        let plaintext: Value = case.argument(1);
        let (key, phone, random) = (recorded_key(3), recorded_key(1), CountingRandom::default());
        let (blob, length) = if case.argument::<String>(0) == "clear" {
            let clear = parse_push_clear_plaintext(&plaintext).unwrap();
            (
                seal_push_clear(&key, &phone, &clear, &random),
                sealed_push_blob_length(&clear),
            )
        } else {
            let envelope = parse_push_envelope_plaintext(&plaintext).unwrap();
            (
                seal_push_envelope(&key, &phone, &envelope, &random),
                sealed_push_blob_length(&envelope),
            )
        };
        let blob = blob.unwrap();
        assert_eq!(blob.len(), length.as_ref().copied().unwrap());
        case.assert_returns(&json!({ "blob": blob, "length": length.unwrap() }));
    }
}

#[test]
fn opening_a_push() {
    let read = |case: &Case| {
        let key: [u8; 32] = array(&case.argument::<String>(0));
        (key, bytes(case, 1), case.argument::<String>(2))
    };
    for case in cases("open-push-envelope") {
        let (key, phone, blob) = read(&case);
        case.assert_result(&open_push_envelope(&key, &phone, &blob, NOW_MS));
    }
    for case in cases("open-push-clear") {
        let (key, phone, blob) = read(&case);
        case.assert_result(&open_push_clear(&key, &phone, &blob, NOW_MS));
    }
}

#[test]
fn a_sealed_text_that_is_not_json_does_not_open() {
    let key = recorded_key(3);
    let sealed = kangentic_mobile_protocol::crypto::primitives::xaead_encrypt(&key, &[0; 24], &[], b"no");
    let blob = [&[0; 24][..], &sealed.unwrap()].concat();
    let blob = kangentic_mobile_protocol::wire::base64url::base64_url_encode(&blob);
    let opened = open_push_envelope(&key, &[], &blob, NOW_MS);
    assert!(matches!(opened, Err(PushError::Json(_))));
}

// === Messages ===

/// The message to send that a recorded one is, made through this crate's own types.
fn to_send(received: BridgeMessage<ReceivedEvent>) -> BridgeMessage {
    match received {
        BridgeMessage::Heartbeat => BridgeMessage::Heartbeat,
        BridgeMessage::CapabilityRequest {
            request_id,
            verb,
            payload,
        } => BridgeMessage::CapabilityRequest {
            request_id,
            verb,
            payload,
        },
        BridgeMessage::CapabilityResponse {
            request_id,
            ok,
            payload,
            error,
            code,
        } => BridgeMessage::CapabilityResponse {
            request_id,
            ok,
            payload,
            error,
            code,
        },
        BridgeMessage::Event { event } => BridgeMessage::Event {
            event: parse_bridge_event(&Value::Object(event)).unwrap(),
        },
    }
}

#[test]
fn encoding_messages() {
    for case in cases("encode-message") {
        let recorded = case.argument::<Value>(0).to_string();
        let message = to_send(decode_message(recorded.as_bytes()).unwrap());
        assert!(encode_message_failure(&message).is_none());
        case.assert_returns(&String::from_utf8(encode_message(&message).unwrap()).unwrap());
    }
}

#[test]
fn decoding_messages() {
    for case in cases("decode-message") {
        let decoded = decode_message(case.argument::<String>(0).as_bytes());
        case.assert_returns(&match decoded {
            Ok(message) => serde_json::to_value(message).unwrap(),
            Err(error) => {
                let text = error.to_string();
                match error {
                    DecodeError::UnsupportedVerb { request_id, verb } => {
                        json!({ "error": text, "requestId": request_id, "verb": verb })
                    }
                    _ => json!({ "error": text }),
                }
            }
        });
    }
}

#[test]
fn decoding_frames() {
    for case in cases("decode-frame") {
        case.assert_result(&decode_message(&case.argument::<Vec<u8>>(0)));
    }
    // The error's text is the JSON reader's or the unpacker's own, so only the failure is compared.
    for case in cases("decode-corrupt-frame") {
        case.assert_returns(&decode_message(&case.argument::<Vec<u8>>(0)).is_ok());
    }
    // The two libraries differ on these, and no sender makes them. See `unpack`.
    for case in cases("decode-hand-made-frame") {
        case.assert_returns(&decode_message(&case.argument::<Vec<u8>>(0)).is_err());
    }
    for case in cases("frame-limit") {
        let (head, tail) = (r#"{"type":"heartbeat""#, "}");
        let padding = " ".repeat(case.argument::<usize>(0) - head.len() - tail.len());
        case.assert_result(&decode_message([head, &padding, tail].concat().as_bytes()));
    }
}

/// The recorder's `messageOfSize`.
fn message_of_size(size: usize, packs: bool) -> BridgeMessage {
    let message = |payload: String| BridgeMessage::CapabilityResponse {
        request_id: "r".to_owned(),
        ok: true,
        payload: Some(payload.into()),
        error: None,
        code: None,
    };
    let length = size - encode_message(&message(String::new())).unwrap().len();
    if packs {
        return message("a".repeat(length));
    }
    let mut state: u32 = 1;
    let letters = (0..length).map(|_| {
        state = state.wrapping_mul(48271);
        char::from(35 + u8::try_from((state >> 16) % 57).unwrap())
    });
    message(letters.collect())
}

#[test]
fn message_sizes() {
    for case in cases("message-size") {
        let message = message_of_size(case.argument(0), case.argument(1));
        let failure = encode_message_failure(&message).map(|error| error.to_string());
        if let Some(failure) = failure {
            assert_eq!(encode_message(&message).unwrap_err().to_string(), failure);
            case.assert_returns(&json!({ "failure": failure }));
            continue;
        }
        let frame = encode_message(&message).unwrap();
        let read = to_send(decode_message(&frame).unwrap());
        case.assert_returns(&json!({ "failure": null, "packed": frame[0] == 1, "same": read == message }));
    }
}

proptest::proptest! {
    /// A phone that is not paired can send any bytes to the relay.
    #[test]
    fn no_bytes_make_a_reader_panic(first in 0_u8..3, rest: Vec<u8>, text: String) {
        let _ = decode_message(&[&[first], &rest[..]].concat());
        let _ = decode_message(format!("{{{text}").as_bytes());
        let _ = decode_pairing_qr_payload(&text);
        let code = kangentic_mobile_protocol::wire::base64url::base64_url_encode(&[&[1; 65][..], &rest[..]].concat());
        let _ = decode_pairing_qr_payload(&format!("{PAIRING_URI_SCHEME}://{code}"));
    }
}
