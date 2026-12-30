//! Dictation without its worker: what the core answers when nothing can listen.
//!
//! A test's program is not the app, so no worker starts here.

use kangentic_artifact_viewer::bridge::messages::dictation;
use kangentic_shared_types::DictationMicPermission;

use super::*;

fn settings() -> Value {
    json!({
        "enabled": true,
        "language": "en",
        "engineMode": "remote",
        "remote": { "url": "http://127.0.0.1:9/v1", "model": "whisper-1" },
        "mode": "balanced"
    })
}

// runs-here: no worker starts, and no server is asked
#[tokio::test]
async fn a_press_says_why_it_cannot_listen() {
    let desktop = start();
    let refused = desktop
        .send::<dictation::Start>(json!({ "options": settings() }))
        .await
        .unwrap_err();
    assert!(refused.message.contains("Dictation"), "{refused:?}");
    // The page of a press that failed is not in the way of the next one.
    let again = desktop
        .send::<dictation::Start>(json!({ "options": settings() }))
        .await
        .unwrap_err();
    assert_eq!(again.message, refused.message);
}

// runs-here: it reads what this computer has, and starts nothing
#[tokio::test]
async fn the_settings_hear_what_the_computer_has() {
    let desktop = start();
    let info = desktop
        .send::<dictation::GetInfo>(json!({ "config": settings() }))
        .await
        .unwrap();
    let info = json!(info);
    assert!(
        info["hardware"]["cpuCores"].as_f64().unwrap() >= 1.0,
        "{info}"
    );
}

#[tokio::test]
async fn text_for_a_session_that_is_not_there_goes_nowhere() {
    let desktop = start();
    let text = desktop
        .send::<dictation::Stop>(
            json!({ "dictationSessionId": "dictation-9", "expectedFrames": 2 }),
        )
        .await;
    assert_eq!(text.unwrap(), "");
    let sent = desktop
        .send::<dictation::Submit>(json!({ "sessionId": "gone", "text": "hello", "eraseCount": 3 }))
        .await;
    assert!(!sent.unwrap());
    let microphone = desktop.send::<dictation::RequestMic>(json!({})).await;
    assert_eq!(microphone.unwrap(), DictationMicPermission::Granted);
}
