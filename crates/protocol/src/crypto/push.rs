//! Sealed push notifications.
//!
//! A notification passes through services that must not read it, so the desktop seals it with a key the
//! phone made. The phone's public key is bound in, so a blob for one phone does not open on another. The
//! time inside is checked on opening, which stops an old one from being sent again.
//!
//! There are two kinds: a notification, and a clear, which names notifications that are settled. They
//! travel under different keys of the push message, so a phone can tell them apart before it opens one.

use serde::Serialize;
use serde_json::Value;

use crate::crypto::CryptoError;
use crate::crypto::primitives::{
    AEAD_KEY_LENGTH, AEAD_TAG_LENGTH, XCHACHA_NONCE_LENGTH, xaead_decrypt, xaead_encrypt,
};
use crate::crypto::random::{RandomError, RandomSource, random_array};
use crate::events::payloads::PermissionWaitKind;
use crate::wire::base64url::{Base64UrlError, base64_url_decode, base64_url_encode};
use crate::wire::json_value::{parse_json_bytes, to_json_bytes};
use crate::wire::record::{Fields, PayloadError, Record, named, record, text};

wire_enum! {
    /// Append only. A phone that does not know one shows its general text.
    PushCategory {
        InputRequired = "input-required",
        TurnComplete = "turn-complete",
        SessionFailed = "session-failed",
        PlanComplete = "plan-complete",
        SpawnStalled = "spawn-stalled",
        WorkflowComplete = "workflow-complete",
    }
}

wire_enum! {
    /// What a notification is about when it is not a task's agent.
    PushSessionKind {
        CommandTerminal = "command-terminal",
    }
}

/// An opened message older than this is refused.
pub const PUSH_ENVELOPE_MAX_AGE_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
/// How far ahead of this clock the other side's may be.
pub const PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS: f64 = 5.0 * 60.0 * 1000.0;
/// The key of the push message a notification travels under.
pub const PUSH_ENVELOPE_DATA_KEY: &str = "blob";
/// The key a clear travels under.
pub const PUSH_CLEAR_DATA_KEY: &str = "clear";

#[derive(Debug, thiserror::Error)]
pub enum PushError {
    #[error(transparent)]
    Base64(#[from] Base64UrlError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Payload(#[from] PayloadError),
    #[error("{0} blob is too short")]
    TooShort(&'static str),
    #[error("{0} is stale")]
    Stale(&'static str),
    #[error("{0} sentAt is in the future")]
    InTheFuture(&'static str),
}

/// One notification that is settled, named by what its own message said.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushClearEntry {
    pub category: PushCategory,
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    /// The `sent_at` of the newest notification this settles. The phone keeps a later one, so a clear that
    /// arrives late cannot remove a fresh notification.
    pub notified_at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_kind: Option<PushSessionKind>,
}

/// A notification as the desktop seals it and the phone opens it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushEnvelopePlaintext {
    pub category: PushCategory,
    pub project_id: String,
    pub task_id: String,
    pub session_id: String,
    /// The task's title, or a Command Terminal's name.
    pub task_title: String,
    pub detail: String,
    /// When it was sealed, in milliseconds since 1970.
    pub sent_at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_kind: Option<PushSessionKind>,
    /// What an `input-required` wait is for, when the agent said.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wait_kind: Option<PermissionWaitKind>,
    /// Set together with `body`, for a notification the user wrote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Notifications to remove before this one is shown.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clears: Vec<PushClearEntry>,
}

/// A message that shows nothing and only removes.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PushClearPlaintext {
    pub clears: Vec<PushClearEntry>,
    pub sent_at: f64,
}

fn clear_entry(value: &Value) -> Option<PushClearEntry> {
    let entry = value.as_object()?;
    Some(PushClearEntry {
        category: entry.lenient("category", named(PushCategory::from_wire))?,
        project_id: entry.lenient("projectId", text)?,
        task_id: entry.lenient("taskId", text)?,
        session_id: entry.lenient("sessionId", text)?,
        notified_at: entry.lenient("notifiedAt", Value::as_f64)?,
        session_kind: entry.lenient("sessionKind", named(PushSessionKind::from_wire)),
    })
}

/// The entries that can be read. A bad one is dropped alone, and anything but a list has none.
#[must_use]
pub fn parse_push_clear_entries(value: &Value) -> Vec<PushClearEntry> {
    let entries = value.as_array().map(Vec::as_slice).unwrap_or_default();
    entries.iter().filter_map(clear_entry).collect()
}

fn envelope_string(envelope: &Record, field: &str) -> Result<String, PayloadError> {
    envelope.string(field, "push envelope plaintext")
}

/// Reads an opened notification. An optional part that is bad is dropped, so the notification still shows.
///
/// # Errors
/// When a part it needs is missing or bad.
pub fn parse_push_envelope_plaintext(value: &Value) -> Result<PushEnvelopePlaintext, PayloadError> {
    let envelope = record(value, "push envelope plaintext")?;
    let category = envelope.required(
        "category",
        named(PushCategory::from_wire),
        "push envelope plaintext has an unknown \"category\"",
    )?;
    let sent_at = envelope.required(
        "sentAt",
        Value::as_f64,
        "push envelope plaintext has an invalid \"sentAt\"",
    )?;
    Ok(PushEnvelopePlaintext {
        category,
        project_id: envelope_string(envelope, "projectId")?,
        task_id: envelope_string(envelope, "taskId")?,
        session_id: envelope_string(envelope, "sessionId")?,
        task_title: envelope_string(envelope, "taskTitle")?,
        detail: envelope_string(envelope, "detail")?,
        sent_at,
        session_kind: envelope.lenient("sessionKind", named(PushSessionKind::from_wire)),
        wait_kind: envelope.lenient("waitKind", named(PermissionWaitKind::from_wire)),
        title: envelope.lenient("title", text),
        body: envelope.lenient("body", text),
        clears: envelope
            .get("clears")
            .map(parse_push_clear_entries)
            .unwrap_or_default(),
    })
}

/// Reads an opened clear. A bad entry is dropped alone.
///
/// # Errors
/// When the message itself is bad.
pub fn parse_push_clear_plaintext(value: &Value) -> Result<PushClearPlaintext, PayloadError> {
    let clear = record(value, "push clear plaintext")?;
    let entries = clear.required(
        "clears",
        |clears| clears.is_array().then(|| parse_push_clear_entries(clears)),
        "push clear plaintext has no \"clears\" array",
    )?;
    let sent_at = clear.required(
        "sentAt",
        Value::as_f64,
        "push clear plaintext has an invalid \"sentAt\"",
    )?;
    Ok(PushClearPlaintext {
        clears: entries,
        sent_at,
    })
}

fn seal(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    plaintext: &impl Serialize,
    random: &dyn RandomSource,
) -> Result<String, PushError> {
    let nonce = random_array::<XCHACHA_NONCE_LENGTH>(random)?;
    let sealed = xaead_encrypt(
        push_key,
        &nonce,
        recipient_static_public_key,
        &to_json_bytes(plaintext)?,
    )?;
    Ok(base64_url_encode(&[&nonce[..], &sealed].concat()))
}

fn open(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    blob: &str,
    label: &'static str,
) -> Result<Value, PushError> {
    let bytes = base64_url_decode(blob)?;
    let (nonce, sealed) = bytes
        .split_first_chunk::<XCHACHA_NONCE_LENGTH>()
        .filter(|(_, sealed)| sealed.len() >= AEAD_TAG_LENGTH)
        .ok_or(PushError::TooShort(label))?;
    let opened = xaead_decrypt(push_key, nonce, recipient_static_public_key, sealed)?;
    Ok(parse_json_bytes(&opened)?)
}

fn check_age(sent_at: f64, now_ms: f64, label: &'static str) -> Result<(), PushError> {
    if sent_at < now_ms - PUSH_ENVELOPE_MAX_AGE_MS {
        return Err(PushError::Stale(label));
    }
    if sent_at > now_ms + PUSH_ENVELOPE_MAX_FUTURE_SKEW_MS {
        return Err(PushError::InTheFuture(label));
    }
    Ok(())
}

/// Seals a notification for one phone, as text for [`PUSH_ENVELOPE_DATA_KEY`].
///
/// # Errors
/// When there are no random bytes.
pub fn seal_push_envelope(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    plaintext: &PushEnvelopePlaintext,
    random: &dyn RandomSource,
) -> Result<String, PushError> {
    seal(push_key, recipient_static_public_key, plaintext, random)
}

/// Opens a notification. `now_ms` is this device's time in milliseconds since 1970.
///
/// # Errors
/// When the blob was changed, was sealed for another phone or with another key, cannot be read, or is too
/// old or too new. The phone then shows its general text.
pub fn open_push_envelope(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    blob: &str,
    now_ms: f64,
) -> Result<PushEnvelopePlaintext, PushError> {
    let label = "push envelope";
    let opened = open(push_key, recipient_static_public_key, blob, label)?;
    let plaintext = parse_push_envelope_plaintext(&opened)?;
    check_age(plaintext.sent_at, now_ms, label)?;
    Ok(plaintext)
}

/// Seals a clear for one phone, as text for [`PUSH_CLEAR_DATA_KEY`].
///
/// # Errors
/// When there are no random bytes.
pub fn seal_push_clear(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    plaintext: &PushClearPlaintext,
    random: &dyn RandomSource,
) -> Result<String, PushError> {
    seal(push_key, recipient_static_public_key, plaintext, random)
}

/// Opens a clear.
///
/// # Errors
/// As [`open_push_envelope`]. The phone then does nothing.
pub fn open_push_clear(
    push_key: &[u8; AEAD_KEY_LENGTH],
    recipient_static_public_key: &[u8],
    blob: &str,
    now_ms: f64,
) -> Result<PushClearPlaintext, PushError> {
    let label = "push clear";
    let opened = open(push_key, recipient_static_public_key, blob, label)?;
    let plaintext = parse_push_clear_plaintext(&opened)?;
    check_age(plaintext.sent_at, now_ms, label)?;
    Ok(plaintext)
}

/// How long the sealed text of `plaintext` is, so a sender can fit it under a limit before it seals.
///
/// # Errors
/// When `plaintext` does not serialize, which neither message does.
pub fn sealed_push_blob_length(plaintext: &impl Serialize) -> Result<usize, PushError> {
    let bytes = XCHACHA_NONCE_LENGTH + to_json_bytes(plaintext)?.len() + AEAD_TAG_LENGTH;
    Ok((bytes * 4).div_ceil(3))
}
