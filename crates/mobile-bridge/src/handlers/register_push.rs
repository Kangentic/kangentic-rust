//! `register-push`: where a phone's notifications go, and the key they are sealed with.

use std::fmt::Write;

use jiff::Timestamp;
use kangentic_analytics_push::mobile_bridge::push::registration_store::{
    PushRegistration, PushRegistrationStore, Registrations,
};
use kangentic_automations::app::Failure;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::wire::base64url::base64_url_decode;
use kangentic_mobile_protocol::wire::payloads::{
    CapabilityRequestPayload, PushPlatform, RegisterPushAction, RegisterPushResponse,
    parse_capability_request_payload,
};
use kangentic_shared_domain::js::to_iso_string;
use serde_json::Value;

use crate::app::PhoneApp;
use crate::capability_router::Answer;

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Writing to a text cannot fail.
        write!(text, "{byte:02x}").ok();
        text
    })
}

/// # Errors
/// When the payload is bad, which a key that is not 32 bytes long is.
pub fn register_push(
    app: &PhoneApp,
    registrations: &PushRegistrationStore,
    device_id: &str,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::RegisterPush, payload)?;
    let CapabilityRequestPayload::RegisterPush(request) = payload else {
        return Ok(Answer::Done(None));
    };
    if request.action == RegisterPushAction::Unregister {
        registrations.remove(device_id);
        return Answer::done(&RegisterPushResponse { registered: false });
    }
    let (Some(expo_push_token), Some(push_key)) = (request.expo_push_token, request.push_key_base64) else {
        return Ok(Answer::refused(
            "register requires \"expoPushToken\" and \"pushKeyBase64\"",
        ));
    };
    #[expect(clippy::cast_possible_truncation, reason = "a date in milliseconds")]
    let now = Timestamp::from_millisecond(app.timers.now_ms() as i64).unwrap_or_default();
    let registration = PushRegistration {
        expo_push_token,
        push_key_hex: hexadecimal(&base64_url_decode(&push_key)?),
        platform: request.platform.unwrap_or(PushPlatform::Android),
        registered_at: to_iso_string(now),
        categories: request.categories,
        accepts_clears: request.accepts_clears.filter(|accepts| *accepts),
    };
    registrations.upsert(device_id, registration);
    Answer::done(&RegisterPushResponse { registered: true })
}
