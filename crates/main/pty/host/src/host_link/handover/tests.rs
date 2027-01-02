//! What two versions of the app have to agree on. The handover itself is in `entry/tests/handover.rs`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use kangentic_core_link::{Services, claim};
use serde_json::Value;

use super::*;
use crate::host_link::{HostPid, NextNews, TellHost};

#[derive(Deserialize)]
struct Message {
    asks: Value,
    answers: Value,
}

#[derive(Deserialize)]
struct Messages {
    number: u32,
    messages: BTreeMap<String, Message>,
}

/// The example is read, and written again as it was.
fn is_as_before<R: Request>(messages: &mut BTreeMap<String, Message>) {
    let Message { asks, answers } = messages.remove(R::NAME).unwrap();
    let asked: R = serde_json::from_value(asks.clone()).unwrap();
    let answered: R::Answer = serde_json::from_value(answers.clone()).unwrap();
    let again = (
        serde_json::to_value(asked).unwrap(),
        serde_json::to_value(answered).unwrap(),
    );
    assert_eq!(again, (asks, answers), "{}: raise HANDOVER_NUMBER", R::NAME);
}

/// A version that reads a message in another way would lose agents, or leave them running with nobody to see them. When
/// this fails, raise [`HANDOVER_NUMBER`] and write the new number and the new form into `messages.json`.
#[test]
fn a_message_changes_only_with_the_number() {
    let text = include_str!("messages.json");
    let Messages {
        number,
        mut messages,
    } = serde_json::from_str(text).unwrap();
    assert_eq!(number, HANDOVER_NUMBER);
    is_as_before::<HostNumber>(&mut messages);
    is_as_before::<EndWaitingHost>(&mut messages);
    is_as_before::<LeaveHost>(&mut messages);
    is_as_before::<TakeOverHost>(&mut messages);
    is_as_before::<TellHost>(&mut messages);
    is_as_before::<NextNews>(&mut messages);
    is_as_before::<HostPid>(&mut messages);
    assert!(messages.is_empty(), "{:?}", messages.keys());
}

#[test]
fn the_host_knows_the_last_numbers_of_its_apps() {
    let mut last = LastNumbers::default();
    let asks = |id, request| ToHost::Request { id, request };
    let told = [
        asks(4, HostRequest::Ping {}),
        asks(5, HostRequest::BeginHandover {}),
        asks(3, HostRequest::Ping {}),
    ];
    for message in &told {
        last.note(message);
    }
    let expected = LastNumbers {
        request_id: 5,
        ..LastNumbers::default()
    };
    assert_eq!(last, expected);
}

/// Such a host never gets to see the other messages, because they may mean something else to it.
#[tokio::test]
async fn a_host_of_another_version_is_only_told_to_end() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    let mut services = Services::new();
    services
        .answer(|_, HostNumber| async {
            Ok(HostNumberIs {
                number: HANDOVER_NUMBER + 1,
                pid: 4_100,
                waits: true,
            })
        })
        .unwrap();
    let ends = Arc::<AtomicU32>::default();
    let ended = Arc::clone(&ends);
    services
        .answer(move |_, EndWaitingHost| {
            ended.fetch_add(1, Ordering::Relaxed);
            async { Ok(true) }
        })
        .unwrap();
    let host = claim(&guard, Role::Terminals).unwrap();
    tokio::spawn(host.serve(services, std::future::pending()));
    let taken = take_over_waiting_host(&guard, |_| Some(())).await;
    assert!(taken.is_none());
    assert_eq!(ends.load(Ordering::Relaxed), 1);
}

/// The board waits for this, so a host that hangs must not hold it up.
#[tokio::test(start_paused = true)]
async fn a_host_that_does_not_answer_is_not_waited_for() {
    let folder = tempfile::tempdir().unwrap();
    let guard = RunGuard::new(folder.path()).unwrap();
    assert!(take_over_waiting_host(&guard, |_| Some(())).await.is_none());

    let mut services = Services::new();
    services
        .answer(|_, HostNumber| std::future::pending())
        .unwrap();
    let host = claim(&guard, Role::Terminals).unwrap();
    tokio::spawn(host.serve(services, std::future::pending()));
    let asked = tokio::time::Instant::now();
    assert!(take_over_waiting_host(&guard, |_| Some(())).await.is_none());
    assert_eq!(asked.elapsed().as_secs(), ANSWERS_WITHIN.as_secs());
}
