//! What a person speaks into the terminal of an agent: the words that are typed while they speak, a change of them, and
//! the final text that takes their place and is sent.
//!
//! The expected keys are those of `src/main/ipc/handlers/transcription.ts` of 0.74.0. The worker has no part in it, because
//! the page sends the text.

use kangentic_artifact_viewer::bridge::messages::dictation;

use super::tools::session_of;
use super::*;

/// What Claude gets first, so that its cursor is behind the text (`promptEndKeys`).
const TO_THE_END: &str = "\u{5}";
const LIVE: &str = "take the bore";
const SAID: &str = "Take the door off its hinges.";

#[tokio::test]
#[ignore = "needs the VM"]
async fn spoken_words_are_typed_replaced_and_sent() {
    let mut core = AgentRun::begin(TestBox::here().unwrap()).await;
    let project = core.send::<projects::GetCurrent>(json!({})).await.unwrap();
    let task = core.working_task().await;
    let conversations = core.folder.path().join("home/.claude/projects/w");
    until("the agent has a conversation", LIMIT, || {
        conversations.exists()
    })
    .await;
    let session = session_of(&core, &project.id, &task);

    core.send::<dictation::LiveWrite>(json!({ "sessionId": session, "payload": LIVE }))
        .await;
    let typed = format!("{TO_THE_END}{LIVE}");
    until("the live words are typed", LIMIT, || core.has_read(&typed)).await;
    // The page sends what changes: a delete for each letter that goes, and the new ones.
    let changed = "\u{7f}\u{7f}\u{7f}\u{7f}door";
    core.send::<dictation::LiveWrite>(json!({ "sessionId": session, "payload": changed }))
        .await;
    until("the changed word is typed", LIMIT, || {
        core.has_read(changed)
    })
    .await;
    let read = fs::read_to_string(&core.read).unwrap();
    let (_, after) = read.split_once(LIVE).unwrap();
    assert!(!after.contains('\r'), "the live words were sent: {after:?}");

    let said = json!({ "sessionId": session, "text": SAID, "eraseCount": LIVE.len() });
    assert!(core.send::<dictation::Submit>(said).await);
    let erased = format!("{TO_THE_END}{}", "\u{7f}".repeat(LIVE.len()));
    until("the final text is sent", LIMIT, || {
        let read = fs::read_to_string(&core.read).unwrap_or_default();
        let after = read.split_once(&erased).map(|(_, after)| after.to_owned());
        after.is_some_and(|after| {
            after
                .split_once(SAID)
                .is_some_and(|(_, sent)| sent.contains('\r'))
        })
    })
    .await;

    // Without sending. A line break in the text would send it, so it becomes a space.
    let more = json!({ "sessionId": session, "text": "and paint\nit" });
    assert!(core.send::<dictation::Commit>(more).await);
    until("the text is typed", LIMIT, || core.has_read("and paint it")).await;
    let read = fs::read_to_string(&core.read).unwrap();
    let (_, after) = read.split_once("and paint it").unwrap();
    assert!(!after.contains('\r'), "{after:?}");
    core.finish_run().await;
}
