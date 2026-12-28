//! Keys, handshakes and the message encryption, byte for byte against the original.

#![expect(clippy::unwrap_used, reason = "the helpers here run only in tests")]

mod support;

use std::collections::HashMap;
use std::sync::Arc;

use kangentic_protocol::crypto::CryptoError;
use kangentic_protocol::crypto::cipher_state::CipherState;
use kangentic_protocol::crypto::handshake::{
    Handshake, PairingInitiatorOptions, PairingResponderOptions, SessionHandshakeOptions,
    create_pairing_initiator_handshake, create_pairing_responder_handshake,
    create_session_handshake,
};
use kangentic_protocol::crypto::primitives::{
    Ed25519KeyPair, X25519KeyPair, aead_decrypt, aead_encrypt, bytes_to_hex, derive_labeled_key,
    ed25519_sign, ed25519_verify, hex_to_bytes, x25519_public_key_from, x25519_shared_secret,
    xaead_decrypt, xaead_encrypt,
};
use kangentic_protocol::crypto::random::{RandomError, RandomSource, SystemRandom};
use kangentic_protocol::crypto::sas::derive_short_authentication_string;
use kangentic_protocol::crypto::secretstream::{
    FrameTag, SecretstreamPair, derive_secretstream_pair,
};
use kangentic_protocol::crypto::slot::{derive_pairing_slot_id, derive_session_slot_id};
use kangentic_protocol::pairing::confirm::{open_pairing_confirm, seal_pairing_confirm};
use kangentic_protocol::version::PROTOCOL_VERSION;
use serde::Deserialize;
use serde_json::{Value, json};
use support::{CountingRandom, bytes, cases, hex, recorded_key, unhex};

fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
    bytes.try_into().unwrap()
}

#[test]
fn key_pairs() {
    for case in cases("generate-key-pairs") {
        let random = CountingRandom::default();
        let handshake = X25519KeyPair::generate(&random).unwrap();
        // The original draws 48 bytes for this pair and uses the first 32.
        random.fill(&mut [0; 16]).unwrap();
        let signing = Ed25519KeyPair::generate(&random).unwrap();
        case.assert_returns(&json!([
            { "secret": hex(handshake.secret_key), "public": hex(handshake.public_key) },
            { "secret": hex(signing.secret_key), "public": hex(signing.public_key) },
        ]));
    }
    for case in cases("x25519-public-key") {
        case.assert_result(&x25519_public_key_from(&bytes(&case, 0)).map(hex));
    }
}

#[test]
fn a_key_pair_does_not_show_its_secret() {
    let pair = X25519KeyPair::from_secret_key([0xab; 32]);
    assert!(!format!("{pair:?}").contains("abab"));
    let pair = Ed25519KeyPair::from_secret_key([0xab; 32]);
    assert!(!format!("{pair:?}").contains("abab"));
}

#[test]
fn shared_secrets_and_signatures() {
    for case in cases("x25519-shared-secret") {
        case.assert_result(&x25519_shared_secret(&bytes(&case, 0), &bytes(&case, 1)).map(hex));
    }
    for case in cases("ed25519-sign") {
        case.assert_result(&ed25519_sign(&bytes(&case, 0), &bytes(&case, 1)).map(hex));
    }
    for case in cases("ed25519-verify") {
        case.assert_result(&ed25519_verify(
            &bytes(&case, 0),
            &bytes(&case, 1),
            &bytes(&case, 2),
        ));
    }
}

#[test]
fn labeled_keys() {
    for case in cases("derive-labeled-key") {
        let (secret, label) = (bytes(&case, 0), case.argument::<String>(1));
        // One key of the longest recorded length starts with every shorter one.
        let key = derive_labeled_key::<100>(&secret, &label);
        case.assert_returns(&hex(&key[..case.argument::<usize>(2)]));
    }
}

#[test]
fn sealed_messages() {
    for case in cases("aead") {
        let counter = case.argument::<String>(1).parse().unwrap();
        case.assert_result(
            &aead_encrypt(
                &array(&bytes(&case, 0)),
                counter,
                &bytes(&case, 2),
                &bytes(&case, 3),
            )
            .map(hex),
        );
    }
    for case in cases("aead-open") {
        let counter = case.argument::<String>(1).parse().unwrap();
        case.assert_result(
            &aead_decrypt(
                &array(&bytes(&case, 0)),
                counter,
                &bytes(&case, 2),
                &bytes(&case, 3),
            )
            .map(hex),
        );
    }
    for case in cases("xaead") {
        let (key, nonce) = (array(&bytes(&case, 0)), array(&bytes(&case, 1)));
        let sealed = xaead_encrypt(&key, &nonce, &bytes(&case, 2), &bytes(&case, 3)).unwrap();
        let opened = xaead_decrypt(&key, &nonce, &bytes(&case, 2), &sealed).unwrap();
        case.assert_returns(&json!({ "sealed": hex(sealed), "opened": hex(opened) }));
    }
    for case in cases("xaead-open") {
        let (key, nonce) = (array(&bytes(&case, 0)), array(&bytes(&case, 1)));
        case.assert_result(
            &xaead_decrypt(&key, &nonce, &bytes(&case, 2), &bytes(&case, 3)).map(hex),
        );
    }
}

#[test]
fn hex_text() {
    for case in cases("hex-to-bytes") {
        case.assert_result(&hex_to_bytes(&case.argument::<String>(0)));
    }
    for case in cases("bytes-to-hex") {
        case.assert_returns(&bytes_to_hex(&bytes(&case, 0)));
    }
}

/// Gives the same 32 bytes every time: the recorded handshakes name their ephemeral secret.
struct Fixed([u8; 32]);

impl RandomSource for Fixed {
    fn fill(&self, bytes: &mut [u8]) -> Result<(), RandomError> {
        bytes.copy_from_slice(&self.0);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HandshakeSetup {
    pattern: String,
    phone: String,
    desktop: String,
    phone_expects: Option<String>,
    desktop_expects: Option<String>,
    phone_expects_public: Option<String>,
    phone_token: Option<String>,
    desktop_token: Option<String>,
    phone_version: Option<String>,
    desktop_version: Option<String>,
    desktop_starts: Option<bool>,
}

fn sides(setup: &HandshakeSetup) -> HashMap<&'static str, Handshake> {
    let pair = |secret: &str| X25519KeyPair::from_secret_key(array(&unhex(secret)));
    let version = |version: &Option<String>| version.clone().unwrap_or(PROTOCOL_VERSION.to_owned());
    let phone_random = Arc::new(Fixed(recorded_key(101)));
    let desktop_random = Arc::new(Fixed(recorded_key(202)));
    let (phone, desktop) = (pair(&setup.phone), pair(&setup.desktop));
    let phone_expects = setup.phone_expects_public.as_ref().map_or_else(
        || pair(setup.phone_expects.as_ref().unwrap_or(&setup.desktop)).public_key,
        |public_key| array(&unhex(public_key)),
    );
    let desktop_expects = pair(setup.desktop_expects.as_ref().unwrap_or(&setup.phone)).public_key;
    let (phone_version, desktop_version) = (
        version(&setup.phone_version),
        version(&setup.desktop_version),
    );
    let (phone, desktop) = if setup.pattern == "KK" {
        let desktop_starts = setup.desktop_starts.unwrap_or(false);
        let session = |initiator, local_static, remote_static, protocol_version, random| {
            let options = SessionHandshakeOptions {
                initiator,
                local_static,
                remote_static,
                protocol_version,
            };
            create_session_handshake(&options, random).unwrap()
        };
        (
            session(
                !desktop_starts,
                &phone,
                &phone_expects,
                &phone_version,
                phone_random,
            ),
            session(
                desktop_starts,
                &desktop,
                &desktop_expects,
                &desktop_version,
                desktop_random,
            ),
        )
    } else {
        let token = |token: &Option<String>| array(&unhex(token.as_ref().unwrap()));
        let initiator = PairingInitiatorOptions {
            local_static: &phone,
            remote_static: &phone_expects,
            pairing_token: &token(&setup.phone_token),
            protocol_version: &phone_version,
        };
        let responder = PairingResponderOptions {
            local_static: &desktop,
            pairing_token: &token(&setup.desktop_token),
            protocol_version: &desktop_version,
        };
        (
            create_pairing_initiator_handshake(&initiator, phone_random).unwrap(),
            create_pairing_responder_handshake(&responder, desktop_random).unwrap(),
        )
    };
    HashMap::from([("phone", phone), ("desktop", desktop)])
}

fn step_result(side: &mut Handshake, text: Result<Vec<u8>, CryptoError>) -> Value {
    let text = match text {
        Ok(text) => text,
        Err(error) => return json!({ "error": error.to_string() }),
    };
    let finished = side.take_finished().map(|mut finished| {
        let mut first = || {
            hex(finished
                .initiator_to_responder
                .encrypt_with_ad(&[1], &[2, 3])
                .unwrap())
        };
        let mut second = |plaintext| {
            hex(finished
                .responder_to_initiator
                .encrypt_with_ad(&[], &[plaintext])
                .unwrap())
        };
        json!({
            "chainingKey": hex(finished.chaining_key),
            "firstSeals": [first(), first()],
            "secondSeals": [second(4), second(5)],
        })
    });
    assert!(
        side.take_finished().is_none(),
        "the keys were given out twice"
    );
    json!({
        "text": hex(text),
        "hash": hex(side.handshake_hash()),
        "remote": side.remote_static_key().map(hex),
        "finished": finished,
    })
}

#[test]
fn handshakes() {
    for case in cases("handshake") {
        let mut sides = sides(&case.argument(0));
        let mut message = Vec::new();
        let steps: Vec<Vec<String>> = case.argument(1);
        let results: Vec<Value> = steps
            .iter()
            .map(|step| {
                let value = step.get(2).map_or("", String::as_str);
                let Some(side) = sides.get_mut(step[0].as_str()) else {
                    match step[1].as_str() {
                        "flip" => {
                            let at = value.parse().unwrap_or_else(|_| {
                                message.len() - value[1..].parse::<usize>().unwrap()
                            });
                            message[at] ^= 1;
                        }
                        "cut" => message.truncate(value.parse().unwrap()),
                        "add" => message.extend(unhex(value)),
                        _ => message = unhex(value),
                    }
                    return json!(hex(&message));
                };
                let text = if step[1] == "write" {
                    side.write_message(&unhex(value))
                        .inspect(|written| message.clone_from(written))
                } else {
                    side.read_message(&message)
                };
                step_result(side, text)
            })
            .collect();
        case.assert_returns(&results);
    }
}

/// The original reads on after a failure, with a transcript that no longer matches anything. Nothing it
/// writes then can be read, so here the handshake is over at once.
#[test]
fn a_failed_handshake_is_used_up() {
    let setup = HandshakeSetup {
        pattern: "KK".into(),
        phone: hex(recorded_key(1)),
        desktop: hex(recorded_key(50)),
        phone_expects: None,
        desktop_expects: None,
        phone_expects_public: None,
        phone_token: None,
        desktop_token: None,
        phone_version: None,
        desktop_version: None,
        desktop_starts: None,
    };
    let mut sides = sides(&setup);
    let good = sides.get_mut("phone").unwrap().write_message(&[]).unwrap();
    let desktop = sides.get_mut("desktop").unwrap();
    let mut bad = good.clone();
    bad[40] ^= 1;
    assert_eq!(desktop.read_message(&bad), Err(CryptoError::InvalidTag));
    assert_eq!(
        desktop.read_message(&good),
        Err(CryptoError::NoMoreMessages)
    );
    assert_eq!(desktop.write_message(&[]), Err(CryptoError::NoMoreMessages));
    assert!(desktop.take_finished().is_none());
}

fn stream_step(pair: &mut SecretstreamPair, frames: &mut Vec<Vec<u8>>, step: &Value) -> Value {
    let hex_value = || unhex(step[1].as_str().unwrap());
    let error = |error: CryptoError| json!({ "error": error.to_string() });
    let frame = match step[0].as_str().unwrap() {
        "seal" => {
            let tag = u8::try_from(step[2].as_u64().unwrap()).unwrap();
            return pair
                .send
                .seal(&hex_value(), FrameTag::from(tag))
                .map_or_else(error, |frame| {
                    frames.push(frame.clone());
                    json!(hex(frame))
                });
        }
        "rekey" => {
            pair.send.rekey();
            return Value::Null;
        }
        "rekey-receiver" => {
            pair.receive.rekey();
            return Value::Null;
        }
        "open" => frames[usize::try_from(step[1].as_u64().unwrap()).unwrap()].clone(),
        _ => hex_value(),
    };
    pair.receive.open(&frame).map_or_else(
        error,
        |(tag, plaintext)| json!({ "tag": u8::from(tag), "plaintext": hex(plaintext) }),
    )
}

#[test]
fn streams() {
    for case in cases("secretstream") {
        let chaining_key = array(&bytes(&case, 0));
        let sender_initiates = case.argument(1);
        // The sender's half of one side and the receiver's half of the other.
        let mut pair = SecretstreamPair {
            send: derive_secretstream_pair(&chaining_key, sender_initiates).send,
            receive: derive_secretstream_pair(&chaining_key, !sender_initiates).receive,
        };
        let mut frames = Vec::new();
        let steps: Vec<Value> = case.argument(2);
        let results: Vec<Value> = steps
            .iter()
            .map(|step| stream_step(&mut pair, &mut frames, step))
            .collect();
        case.assert_returns(&results);
    }
    for case in cases("secretstream-long-run") {
        let mut send = derive_secretstream_pair(&recorded_key(77), true).send;
        let last = (0..case.argument::<usize>(0))
            .map(|_| send.seal(&[0], FrameTag::Message).unwrap())
            .last();
        case.assert_returns(&hex(last.unwrap()));
    }
}

#[test]
fn codes_and_slots() {
    for case in cases("short-authentication-string") {
        case.assert_returns(&derive_short_authentication_string(&bytes(&case, 0)));
    }
    for case in cases("session-slot-id") {
        case.assert_returns(&derive_session_slot_id(&bytes(&case, 0), &bytes(&case, 1)));
    }
    for case in cases("pairing-slot-id") {
        case.assert_returns(&derive_pairing_slot_id(&bytes(&case, 0)));
    }
}

#[test]
fn the_phones_yes() {
    for case in cases("pairing-confirm") {
        let cipher = || CipherState::new(array(&bytes(&case, 0)));
        let mut desktop = cipher();
        let frame = seal_pairing_confirm(&mut cipher()).unwrap();
        let mut flipped = frame.clone();
        flipped[3] ^= 1;
        let mut tried: Vec<Vec<u8>> = case
            .argument::<Vec<String>>(1)
            .iter()
            .map(
                |change| match (change.as_str(), change.strip_prefix("says ")) {
                    ("flip", _) => flipped.clone(),
                    (_, Some(text)) => cipher().encrypt_with_ad(&[], text.as_bytes()).unwrap(),
                    (bytes, None) => unhex(bytes),
                },
            )
            .collect();
        tried.extend([frame.clone(), frame.clone()]);
        let opened: Vec<bool> = tried
            .iter()
            .map(|tried| open_pairing_confirm(&mut desktop, tried))
            .collect();
        case.assert_returns(&json!({ "frame": hex(frame), "opened": opened }));
    }
}

#[test]
fn the_systems_random_bytes_differ() {
    let first = X25519KeyPair::generate(&SystemRandom).unwrap();
    assert_ne!(first, X25519KeyPair::generate(&SystemRandom).unwrap());
}
