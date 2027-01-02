//! A host whose app is replaced by a newer one while an agent works.

use serde_json::value::to_raw_value;

use super::*;
use crate::host_link::OutboxItem;
use crate::host_link::handover::{WaitingHost, take_over_waiting_host};

const NOTE: &str = "what only an app can read";

/// The terminal of these tests, ended by its keys or with its console.
fn ends(console_close_is_graceful: bool) -> Vec<AgentEnd> {
    let end = json!([{
        "ptyId": 1, "exitSequence": ["a", { "delayMs": 10 }, "exit"],
        "consoleCloseIsGraceful": console_close_is_graceful,
    }]);
    serde_json::from_value(end).unwrap()
}

fn write(data: &str) -> Value {
    json!({ "type": "write", "ptyId": 1, "data": data })
}

impl Rig {
    async fn leave(
        &self,
        console_close_is_graceful: bool,
        wait: Duration,
    ) -> Result<(), LinkError> {
        let left = LeaveHost {
            note: to_raw_value(NOTE).unwrap(),
            ends: ends(console_close_is_graceful),
            wait_ms: wait.as_millis().try_into().unwrap(),
        };
        soon(self.host.leave(left)).await
    }

    async fn begin_handover(&mut self) {
        let answer = self.ask("beginHandover", json!({})).await;
        assert_eq!(answer.unwrap(), None);
    }

    /// The first app leaves the agent of its one terminal.
    async fn with_an_agent_left(console_close_is_graceful: bool, wait: Duration) -> Self {
        let mut rig = started().await;
        rig.spawn("echo").await;
        rig.begin_handover().await;
        rig.leave(console_close_is_graceful, wait).await.unwrap();
        rig
    }

    async fn taken_over(&self) -> Option<WaitingHost> {
        let taken = take_over_waiting_host(&self.guard, |note| {
            assert_eq!(serde_json::from_str::<String>(note.get()).unwrap(), NOTE);
            Some(())
        });
        soon(taken).await.map(|(host, ())| host)
    }

    /// The rig speaks as the next app from here on, and the connection of the first one goes.
    fn is_next_app(&mut self, waiting: WaitingHost) {
        let launcher = launcher(&self.guard).going_on_with(Some(waiting));
        (self.host, self.news, self.stderr) = reach(&launcher);
        self.heard.clear();
        self.init();
    }

    async fn until(&mut self, is_it: impl Fn(&FromHost) -> bool) {
        while !is_it(&self.next().await) {}
    }

    /// Waits for the end of the host, and gives what it said that no app has read.
    async fn unread_at_its_end(&mut self) -> Vec<FromHost> {
        assert_eq!(
            soon(&mut self.running).await.unwrap().unwrap(),
            HostEnd::Quit
        );
        let items = self.outbox.next(self.outbox.go_on()).await;
        let messages =
            items
                .iter()
                .filter_map(|item| match serde_json::from_str(item.get()).unwrap() {
                    OutboxItem::Message(message) => Some(message),
                    OutboxItem::Stderr(_) => None,
                });
        messages.collect()
    }
}

/// Types into the terminal of a window, and reads the answer.
async fn type_in_a_window(rig: &Rig, text: &str) {
    let window = rig.window().await;
    let place = snapshot(&window).await.place.unwrap();
    let joining = window.join_terminal(place.terminal, JoinFrom::Offset(place.offset));
    let (mut view, input) = soon(joining).await.unwrap();
    input.send(text.as_bytes()).await.unwrap();
    if text != "exit" {
        assert_eq!(read_until(&mut view, "]").await, format!("[{text}]"));
    }
    // What was typed still goes out.
    drop((view, input));
}

#[tokio::test]
async fn the_next_app_goes_on_with_the_terminal_of_the_first() {
    let mut rig = Rig::with_an_agent_left(true, PATIENCE).await;
    type_in_a_window(&rig, "one").await;

    let waiting = rig.taken_over().await.unwrap();
    let last = LastNumbers {
        request_id: rig.requests,
        pty_id: 1,
        process_id: 0,
    };
    assert_eq!(waiting.last_numbers(), last);
    // An app that starts twice, or a second app, finds nobody who waits.
    assert!(rig.taken_over().await.is_none());

    rig.is_next_app(waiting);
    rig.until(|message| *message == FromHost::Ready).await;
    rig.command(write("two"));
    assert_eq!(
        rig.ask("ping", json!({})).await.unwrap(),
        Some("pong".into())
    );
    let shown = snapshot(&rig.window().await).await.data;
    assert!(shown.ends_with("[one][two]"), "{shown:?}");
    rig.command(write("exit"));
    rig.until(|message| is_exit(message, 3)).await;

    // It is this app's host now, and ends with it.
    rig.host.kill();
    assert_eq!(rig.ended().await.0, HostEnd::Quit);
}

#[tokio::test]
async fn an_agent_that_ends_while_no_app_is_there_is_heard_to_end_by_the_next() {
    let mut rig = Rig::with_an_agent_left(true, PATIENCE).await;
    type_in_a_window(&rig, "exit").await;
    soon(async {
        while !rig.outbox.has_unread(r#""type":"exit""#) {
            sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    let waiting = rig.taken_over().await.unwrap();
    rig.is_next_app(waiting);
    rig.until(|message| is_exit(message, 3)).await;
}

/// The keys end it with 3, and its console with 1.
#[tokio::test]
async fn an_agent_that_no_app_takes_over_ends_in_its_own_way() {
    for (console_close_is_graceful, code) in [(true, 1), (false, 3)] {
        let wait = Duration::from_millis(50);
        let mut rig = Rig::with_an_agent_left(console_close_is_graceful, wait).await;
        let said = rig.unread_at_its_end().await;
        assert!(
            said.iter().any(|message| is_exit(message, code)),
            "{said:?}"
        );
    }
}

#[tokio::test]
async fn the_agents_of_a_crash_in_the_middle_of_taking_over_end_in_their_own_way() {
    for can_read_the_note in [false, true] {
        let mut rig = Rig::with_an_agent_left(false, PATIENCE).await;
        let taken = take_over_waiting_host(&rig.guard, |_| can_read_the_note.then_some(()));
        let taken = soon(taken).await;
        assert_eq!(taken.is_some(), can_read_the_note);
        drop(taken);
        let said = rig.unread_at_its_end().await;
        assert!(said.iter().any(|message| is_exit(message, 3)), "{said:?}");
    }
}

#[tokio::test]
async fn an_app_of_another_version_has_the_agents_ended_in_their_own_way() {
    let mut rig = started().await;
    let window = rig.window().await;
    // Nobody but a host that waits ends for it.
    assert!(!soon(window.request(&EndWaitingHost)).await.unwrap());
    rig.spawn("echo").await;
    rig.begin_handover().await;
    rig.leave(false, PATIENCE).await.unwrap();
    assert!(soon(window.request(&EndWaitingHost)).await.unwrap());
    assert!(rig.taken_over().await.is_none());
    let said = rig.unread_at_its_end().await;
    assert!(said.iter().any(|message| is_exit(message, 3)), "{said:?}");
}

/// What only the app before it started has nobody who would end it.
#[tokio::test]
async fn only_the_agents_that_were_left_go_on() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    let mut other = spawn_params("echo");
    other["ptyId"] = 2.into();
    other["sessionId"] = "session-2".into();
    rig.ask("spawn", other).await.unwrap();
    rig.begin_handover().await;
    rig.leave(true, PATIENCE).await.unwrap();
    let waiting = rig.taken_over().await.unwrap();
    rig.is_next_app(waiting);
    rig.until(|message| {
        let of_other = |event: &HostEvent| event.session_id() == Some("session-2");
        is_exit(message, 1) && matches!(message, FromHost::Event(event) if of_other(event))
    })
    .await;
    rig.command(write("one"));
    rig.ask("ping", json!({})).await.unwrap();
    let shown = snapshot(&rig.window().await).await.data;
    assert!(shown.ends_with("[one]"), "{shown:?}");
}

/// Its time to answer was over, so the app ends its agents itself, as at any other end.
#[tokio::test]
async fn an_app_that_says_more_has_its_host_again() {
    let mut rig = Rig::with_an_agent_left(true, PATIENCE).await;
    rig.command(write("exit"));
    rig.until(|message| is_exit(message, 3)).await;
    assert!(rig.taken_over().await.is_none());
    rig.host.kill();
    assert_eq!(rig.ended().await.0, HostEnd::Quit);
}

/// Without its last word the app would hear a part of what belongs to the next one.
#[tokio::test]
async fn nobody_leaves_the_host_without_the_last_word() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    let refused = rig.leave(true, PATIENCE).await;
    assert!(matches!(refused, Err(LinkError::Failed(_))), "{refused:?}");

    rig.begin_handover().await;
    // It changed its mind.
    rig.command(json!({ "type": "kill", "ptyId": 1 }));
    rig.command(json!({ "type": "shutdown", "exitWaitMs": 9_000 }));
    rig.until(|message| is_exit(message, 1)).await;
    assert_eq!(rig.ended().await.0, HostEnd::Quit);
}

/// Those that cannot stay end before the app is gone, and the others are still left.
#[tokio::test]
async fn an_app_ends_some_agents_and_leaves_the_others() {
    let mut rig = started().await;
    rig.spawn("echo").await;
    let mut other = spawn_params("echo");
    other["ptyId"] = 2.into();
    other["sessionId"] = "session-2".into();
    rig.ask("spawn", other).await.unwrap();
    rig.begin_handover().await;
    rig.command(json!({ "type": "kill", "ptyId": 2 }));
    rig.leave(true, PATIENCE).await.unwrap();
    assert!(rig.taken_over().await.is_some());
}
