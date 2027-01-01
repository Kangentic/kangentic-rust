//! A start that gets a shell which was opened before it. 0.74.0 has none, so the recorded story of a start without one is
//! what it is compared with.

use futures_util::FutureExt;
use kangentic_pty_lifecycle::Platform;
use serde_json::{Value, json};
use tokio::task::LocalSet;

use super::{Player, Story, outputs_of};
use crate::testing::outside::Step;
use crate::testing::rest;

/// Plays on the first recorded story, whose first step is a start.
fn on_first_story(play: impl AsyncFnOnce(&Player, &Story)) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    let case = &super::super::load("manager-first")[0];
    let story: Story = case.argument(0);
    let trace = serde_json::from_value(outputs_of("manager-first")[0]["engine"].clone()).unwrap();
    LocalSet::new().block_on(&runtime, async {
        let player = Player::new(&story, case.argument(1), Platform::Linux, trace).await;
        let log = player.fake.log.clone();
        let _lines = log.listen();
        play(&player, &story).await;
    });
}

/// The log since the last look, without its times.
fn entries(player: &Player) -> Vec<Value> {
    let without_time = |entry: Value| Value::from(entry.as_array().unwrap()[1..].to_vec());
    player
        .fake
        .log
        .take()
        .into_iter()
        .map(without_time)
        .collect()
}

fn asked_for_shells(entries: &[Value]) -> usize {
    let is_start = |entry: &&Value| entry[0] == "ask" && entry[1] == "spawn";
    entries.iter().filter(is_start).count()
}

#[test]
fn a_session_that_gets_a_ready_shell_is_told_all_that_the_host_said_of_it() {
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let start = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(start).await.unwrap();
        rest().await;
        assert!(manager.is_shell_ready("session-1"));
        player
            .host
            .tell(json!({ "type": "firstOutput", "sessionId": "session-1", "inAltScreen": false }));
        let before = entries(player);
        assert_eq!(asked_for_shells(&before), 1);
        assert!(
            manager.list_sessions().is_empty(),
            "nobody sees a shell without a session"
        );
        assert!(before.iter().all(|entry| entry[0] != "event"), "{before:?}");

        // The start, and the wait in which the recorded story types the line.
        player.take(&story.steps[0]).await;
        player.take(&story.steps[2]).await;
        let after = entries(player);
        assert_eq!(asked_for_shells(&after), 0, "the shell was there");
        let has = |wanted: Value| after.contains(&wanted);
        assert!(has(
            json!(["post", { "type": "write", "ptyId": 1, "data": "clear; claude --resume abc\r" }])
        ));
        let session = manager.sessions().get("session-1").unwrap();
        assert!(
            session.first_output_detected.get(),
            "the host told it before there was a session"
        );
        let settled = after.iter().find(|entry| entry[0] == "settled").unwrap();
        assert_eq!(settled[2]["status"], "running");
        assert_eq!(settled[2]["pid"], 4001);
    });
}

/// The host opened the shell before it could know of the command. Without the ids it takes one that the prompt names for
/// the agent's own, as soon as the line is typed.
#[test]
fn the_host_hears_of_the_ids_in_the_command_before_the_line_is_typed() {
    const QUOTED: &str = "019d60ac-b67c-7a22-bcbb-af55c8295c38";
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let naming = |command: &str| {
            let mut start = player.start_input(story.steps[0].get(1));
            start.input.command = command.to_owned();
            start
        };
        manager.open_ready_shell(naming("claude")).await.unwrap();
        rest().await;
        entries(player);

        manager
            .spawn(naming(&format!("claude 'see {QUOTED}'")))
            .await
            .unwrap();
        player.take(&story.steps[2]).await;
        let after = entries(player);
        assert_eq!(asked_for_shells(&after), 0, "the shell was there");
        let writes: Vec<&Value> = after
            .iter()
            .filter(|entry| entry[0] == "post")
            .map(|entry| &entry[1])
            .filter(|command| command["type"] == "write" || command["type"] == "enqueueWrite")
            .collect();
        let told = json!({
            "type": "enqueueWrite", "ptyId": 1, "data": "", "origin": "system", "quotedSessionIds": [QUOTED],
        });
        assert_eq!(writes.len(), 2, "{writes:?}");
        assert_eq!(*writes[0], told);
        assert_eq!(writes[1]["type"], "write");
    });
}

#[test]
fn the_end_of_the_app_takes_a_ready_shell_with_it() {
    the_app_ends_with_a_shell(false);
}

#[test]
fn the_end_of_the_app_takes_a_shell_with_it_that_a_start_is_on_its_way_to() {
    the_app_ends_with_a_shell(true);
}

/// An answer about the folder of a shell can come after its project was closed or moved.
#[test]
fn a_hint_from_before_the_project_was_closed_opens_nothing() {
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let start = player.start_input(story.steps[0].get(1));
        let project = start.input.project_id.clone();
        let mut opening = std::pin::pin!(manager.open_ready_shell(start));
        assert!(
            opening.as_mut().now_or_never().is_none(),
            "it looks for the folder"
        );
        manager.end_ready_shells_of(&project).await;
        opening.await.unwrap();
        rest().await;
        assert_eq!(asked_for_shells(&entries(player)), 0);
        let again = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(again).await.unwrap();
        rest().await;
        assert_eq!(asked_for_shells(&entries(player)), 1);
    });
}

fn the_app_ends_with_a_shell(is_claimed: bool) {
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let start = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(start).await.unwrap();
        rest().await;
        entries(player);
        if is_claimed {
            assert!(manager.claim_ready_shell("session-1"));
        }
        let report = manager.kill_all(true);
        assert!(
            report.pids.contains(&4001),
            "whoever waits for the ends has to know it"
        );
        assert!(!manager.is_shell_ready("session-1"));
        assert!(entries(player).contains(&json!(["post", { "type": "kill", "ptyId": 1 }])));

        // The app says so before it ends its terminals.
        let quit: Step = serde_json::from_value(json!(["quit"])).unwrap();
        player.take(&quit).await;
        let again = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(again).await.unwrap();
        assert_eq!(
            asked_for_shells(&entries(player)),
            0,
            "none is opened while the app quits"
        );
    });
}

#[test]
fn a_shell_that_no_start_took_ends_when_it_is_told_to() {
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let start = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(start).await.unwrap();
        rest().await;
        entries(player);

        manager.end_ready_shell("session-1");
        rest().await;

        assert!(!manager.is_shell_ready("session-1"));
        assert!(entries(player).contains(&json!(["post", { "type": "kill", "ptyId": 1 }])));
    });
}

#[test]
fn a_start_on_its_way_still_hears_of_its_shell_when_another_one_is_opened() {
    on_first_story(async |player, story| {
        let manager = &player.manager;
        let start = player.start_input(story.steps[0].get(1));
        manager.open_ready_shell(start).await.unwrap();
        rest().await;
        player
            .host
            .tell(json!({ "type": "firstOutput", "sessionId": "session-1", "inAltScreen": false }));
        assert!(manager.claim_ready_shell("session-1"));

        let mut other = player.start_input(story.steps[0].get(1));
        other.input.id = Some("session-2".to_owned());
        manager.open_ready_shell(other).await.unwrap();
        rest().await;
        player.take(&story.steps[0]).await;
        player.take(&story.steps[2]).await;

        let session = manager.sessions().get("session-1").unwrap();
        assert!(session.first_output_detected.get());
    });
}

#[test]
fn a_shell_on_a_host_is_not_opened_ahead() {
    on_first_story(async |player, story| {
        let mut start = player.start_input(story.steps[0].get(1));
        start.input.shell = Some("wsl -d Ubuntu".to_owned());
        player.manager.open_ready_shell(start).await.unwrap();
        assert_eq!(asked_for_shells(&entries(player)), 0);
    });
}
