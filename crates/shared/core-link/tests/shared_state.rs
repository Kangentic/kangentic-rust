//! Two windows on one core see the same state.

use crate::common;

use std::collections::HashMap;
use std::future::{pending, poll_fn};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Poll;
use std::time::Duration;

use common::{Add, Added, Core, DataFolder, soon};
use kangentic_core_link::{
    Failure, Follower, LinkError, Request, Role, Services, SharedState, Topic, Update, Window,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;

#[test]
fn two_states_of_one_name_are_refused() {
    let state = || Arc::new(SharedState::<Added>::new(Vec::new()));
    let mut services = Services::new();
    services.share(state()).unwrap();
    let second = services.share(state()).err();
    assert!(
        matches!(second, Some(LinkError::DuplicateName { name: "added" })),
        "{second:?}"
    );
}

fn adding(numbers: &Arc<SharedState<Added>>) -> Services {
    let mut services = Services::new();
    services.share(Arc::clone(numbers)).unwrap();
    let numbers = Arc::clone(numbers);
    services
        .answer(move |_, Add(number)| {
            let total = numbers.change(|state| {
                state.push(number);
                (vec![number], state.iter().sum())
            });
            async move { Ok(total) }
        })
        .unwrap();
    services
}

/// Apply updates until the copy holds `count` numbers. Returns how often the whole state came.
async fn copy(follower: &mut Follower<Added>, held: &mut Vec<u64>, count: usize) -> usize {
    let mut wholes = 0;
    while held.len() < count {
        match soon(follower.next()).await.unwrap() {
            Update::Whole { revision, state } => {
                assert_eq!(revision, state.len() as u64);
                *held = state;
                wholes += 1;
            }
            Update::Change { revision, change } => {
                held.push(change);
                assert_eq!(revision, held.len() as u64);
            }
        }
    }
    wholes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_windows_see_the_same_state_when_one_joins_in_the_middle() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let numbers = Arc::new(SharedState::<Added>::new(Vec::new()));
    let _core = Core::start(&guard, Role::Core, adding(&numbers));

    // Neither window makes its last changes before the second follows.
    let second_follows = Arc::new(Semaphore::new(0));
    let first = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let second = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let mut first_follower = first.follow::<Added>().await.unwrap();
    // Both windows change it, at the same time.
    let changing: Vec<_> = [(&first, 0), (&second, 1)]
        .map(|(window, odd)| {
            let (window, second_follows) = (Arc::clone(window), Arc::clone(&second_follows));
            tokio::spawn(async move {
                for number in 0..500 {
                    if number == 400 {
                        let _follows = soon(second_follows.acquire()).await.unwrap();
                    }
                    window.request(&Add(number * 2 + odd)).await.unwrap();
                }
            })
        })
        .into();
    let mut by_first = Vec::new();
    copy(&mut first_follower, &mut by_first, 200).await;
    let mut second_follower = second.follow::<Added>().await.unwrap();
    let mut by_second = Vec::new();
    copy(&mut second_follower, &mut by_second, 1).await;
    assert!(by_second.len() < 1000);
    second_follows.add_permits(1);
    copy(&mut second_follower, &mut by_second, 1000).await;
    copy(&mut first_follower, &mut by_first, 1000).await;
    for changes in changing {
        changes.await.unwrap();
    }
    assert_eq!(by_first, by_second);
    numbers.read(|state| assert_eq!(*state, by_first));
    let mut sorted = by_first;
    sorted.sort_unstable();
    assert!(sorted.into_iter().eq(0..1000), "each number once");
}

/// A state that is large enough to fill the pipe to a window that does not read.
struct Text;
impl Topic for Text {
    const NAME: &'static str = "text";
    type State = u64;
    type Change = (u64, String);
}

#[tokio::test]
async fn a_window_that_falls_behind_gets_the_whole_state_again() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let count = Arc::new(SharedState::<Text>::new(0));
    let mut services = Services::new();
    services.share(Arc::clone(&count)).unwrap();
    let _core = Core::start(&guard, Role::Core, services);
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut follower = window.follow::<Text>().await.unwrap();
    assert!(matches!(
        soon(follower.next()).await.unwrap(),
        Update::Whole {
            revision: 0,
            state: 0
        }
    ));

    // One thread runs both ends, so nothing is read until this waits. More changes than are kept.
    for _ in 0..5000 {
        count.change(|state| {
            *state += 1;
            (vec![(*state, "x".repeat(100))], ())
        });
    }
    let mut held = 0;
    let mut wholes = 0;
    while held < 5000 {
        match soon(follower.next()).await.unwrap() {
            Update::Whole { state, .. } => {
                held = state;
                wholes += 1;
            }
            Update::Change {
                change: (number, _),
                ..
            } => {
                assert_eq!(number, held + 1);
                held = number;
            }
        }
    }
    assert!(wholes > 0);
}

/// The connection is read all the while, so only the follower itself is behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_follower_that_is_not_read_gets_the_whole_state_again() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let count = Arc::new(SharedState::<Text>::new(0));
    let mut services = Services::new();
    services.share(Arc::clone(&count)).unwrap();
    let _core = Core::start(&guard, Role::Core, services);
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut follower = window.follow::<Text>().await.unwrap();
    assert!(matches!(
        soon(follower.next()).await.unwrap(),
        Update::Whole { state: 0, .. }
    ));
    let mut reads_along = window.follow::<Text>().await.unwrap();

    let add = || {
        count.change(|state| {
            *state += 1;
            (vec![(*state, String::new())], ())
        });
    };
    for number in 1..=3000 {
        add();
        // Keeps the core from being the one that is ahead.
        if number % 500 == 0 {
            let mut reached = 0;
            while reached < number {
                reached = match soon(reads_along.next()).await.unwrap() {
                    Update::Whole { state, .. } => state,
                    Update::Change { change, .. } => change.0,
                };
            }
        }
    }
    let mut held = 0;
    let mut wholes = 0;
    while held < 3000 {
        match soon(follower.next()).await.unwrap() {
            Update::Whole { state, .. } => {
                held = state;
                wholes += 1;
            }
            Update::Change { change, .. } => {
                assert_eq!(change.0, held + 1);
                held = change.0;
            }
        }
    }
    assert!(wholes > 0);
    // It follows on from there.
    add();
    assert!(matches!(
        soon(follower.next()).await.unwrap(),
        Update::Change {
            revision: 3001,
            change: (3001, _)
        }
    ));

    drop(window);
    let lost = soon(follower.next()).await.err();
    assert!(matches!(lost, Some(LinkError::ConnectionLost)), "{lost:?}");
}

struct Huge;
impl Topic for Huge {
    const NAME: &'static str = "huge";
    type State = String;
    type Change = String;
}

/// The limit is 64 MiB.
#[tokio::test]
async fn what_is_too_large_to_send_is_a_failure_and_not_a_silence() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let huge = || "x".repeat(64 * 1024 * 1024);
    let state = Arc::new(SharedState::<Huge>::new(String::new()));
    let mut services = Services::new();
    services.share(Arc::clone(&state)).unwrap();
    services
        .answer(move |_, Ask(_)| async move { Err(Failure::new("Error", huge())) })
        .unwrap();
    let _core = Core::start(&guard, Role::Core, services);
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let too_large = |error: Option<LinkError>| {
        assert!(
            matches!(&error, Some(LinkError::Failed(failure)) if failure.name == "LinkTooLargeError"),
            "{error:?}"
        );
    };

    too_large(soon(window.request(&Ask(String::new()))).await.err());
    let mut follower = window.follow::<Huge>().await.unwrap();
    assert!(soon(follower.next()).await.is_ok());
    state.change(|text| {
        *text = huge();
        (vec![text.clone()], ())
    });
    too_large(soon(follower.next()).await.err());
    assert!(matches!(
        soon(follower.next()).await,
        Err(LinkError::ConnectionLost)
    ));
    let mut joining = window.follow::<Huge>().await.unwrap();
    too_large(soon(joining.next()).await.err());

    // A request that is itself too large is refused here, and the connection stays.
    let params = serde_json::value::to_raw_value(&huge()).unwrap();
    let refused = window.ask_by_name("large", params).await.err();
    assert!(
        matches!(refused, Some(LinkError::TooLarge { .. })),
        "{refused:?}"
    );
}

#[derive(Serialize, Deserialize)]
struct Large;
impl Request for Large {
    const NAME: &'static str = "large";
    type Answer = String;
}

#[derive(Serialize, Deserialize)]
struct Keyed;
impl Request for Keyed {
    const NAME: &'static str = "keyed";
    /// JSON has only texts as keys.
    type Answer = HashMap<Vec<u8>, u8>;
}

#[tokio::test]
async fn an_answer_that_cannot_be_sent_is_a_failure() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let mut services = Services::new();
    services
        .answer(|_, Large| async { Ok("x".repeat(64 * 1024 * 1024)) })
        .unwrap();
    services
        .answer(|_, Keyed| async { Ok(HashMap::from([(vec![1], 1)])) })
        .unwrap();
    let _core = Core::start(&guard, Role::Core, services);
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let name_of = |error: LinkError| match error {
        LinkError::Failed(failure) => failure.name,
        error => panic!("{error:?}"),
    };
    let large = soon(window.request(&Large)).await.unwrap_err();
    assert_eq!(name_of(large), "LinkTooLargeError");
    let keyed = soon(window.request(&Keyed)).await.unwrap_err();
    assert_eq!(name_of(keyed), "LinkJsonError");
}

#[derive(Serialize, Deserialize)]
struct Ask(String);
impl Request for Ask {
    const NAME: &'static str = "ask";
    type Answer = ();
}

#[derive(Serialize, Deserialize)]
struct Unheard;
impl Request for Unheard {
    const NAME: &'static str = "unheard";
    type Answer = ();
}

#[tokio::test]
async fn each_way_a_request_can_fail_has_its_own_error() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let gone = Arc::new(AtomicUsize::new(0));
    let mut services = Services::new();
    services
        .answer(|_, Ask(what)| async move {
            match what.as_str() {
                "fail" => Err(Failure {
                    code: Some("ENOENT".to_owned()),
                    ..Failure::new("TypeError", "no such file")
                }),
                "panic" => panic!("on purpose"),
                "wait" => pending().await,
                _ => Ok(()),
            }
        })
        .unwrap();
    let twice = services.answer(|_, Ask(_)| async { Ok(()) });
    assert!(
        matches!(twice, Err(LinkError::DuplicateName { name: "ask" })),
        "{twice:?}"
    );
    services.on_window_gone({
        let gone = Arc::clone(&gone);
        move |_| {
            gone.fetch_add(1, Ordering::Relaxed);
        }
    });
    let core = Core::start(&guard, Role::Core, services);
    let window = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let ask = |what: &str| {
        let (window, what) = (Arc::clone(&window), Ask(what.to_owned()));
        async move { window.request(&what).await }
    };

    let failed = soon(ask("fail")).await.unwrap_err();
    let LinkError::Failed(failure) = &failed else {
        panic!("{failed:?}");
    };
    assert_eq!(
        (failure.name.as_str(), failure.code.as_deref()),
        ("TypeError", Some("ENOENT"))
    );
    assert_eq!(failed.to_string(), "no such file");
    let panicked = soon(ask("panic")).await.unwrap_err();
    assert!(
        matches!(&panicked, LinkError::Failed(failure) if failure.name == "LinkHandlerError"),
        "{panicked:?}"
    );
    let unheard = soon(window.request(&Unheard)).await.unwrap_err();
    assert!(
        matches!(unheard, LinkError::UnknownName { .. }),
        "{unheard:?}"
    );
    let mut unknown_topic = window.follow::<Text>().await.unwrap();
    assert!(matches!(
        soon(unknown_topic.next()).await,
        Err(LinkError::UnknownName { .. })
    ));
    // None of that cost the window its connection.
    soon(ask("nothing")).await.unwrap();

    let waiting = tokio::spawn(ask("wait"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!waiting.is_finished());
    core.stop().await;
    let lost = soon(waiting).await.unwrap().unwrap_err();
    assert!(matches!(lost, LinkError::ConnectionLost), "{lost:?}");
    soon(window.lost()).await;
    let after = soon(ask("nothing")).await.unwrap_err();
    assert!(matches!(after, LinkError::ConnectionLost), "{after:?}");
    assert_eq!(gone.load(Ordering::Relaxed), 1);
}

/// A mode change and the prompt after it are two requests, and have to happen in that order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn requests_start_in_the_order_they_were_sent() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let numbers = Arc::new(SharedState::<Added>::new(Vec::new()));
    let _core = Core::start(&guard, Role::Core, adding(&numbers));
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    // Sent without waiting for an answer. Polling each once sends it, and a fast core has then answered already.
    let requests: Vec<_> = (0..50).map(Add).collect();
    let mut waiting = Vec::new();
    for add in &requests {
        let mut request = Box::pin(window.request(add));
        match poll_fn(|context| Poll::Ready(request.as_mut().poll(context))).await {
            Poll::Ready(answer) => drop(answer.unwrap()),
            Poll::Pending => waiting.push(request),
        }
    }
    for request in waiting {
        soon(request).await.unwrap();
    }
    numbers.read(|state| assert!(state.iter().copied().eq(0..50), "{state:?}"));
}

/// The app passes a screen's messages on as text, without knowing their types.
#[tokio::test]
async fn a_message_can_be_passed_on_by_its_name() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let numbers = Arc::new(SharedState::<Added>::new(vec![1]));
    let _core = Core::start(&guard, Role::Core, adding(&numbers));
    let window = Window::connect(&guard, Role::Core).await.unwrap();

    let mut follower = window.follow_by_name("added").await.unwrap();
    let mut heard = Vec::new();
    heard.push(serde_json::to_string(&soon(follower.next()).await.unwrap()).unwrap());
    let two = serde_json::value::to_raw_value(&Add(2)).unwrap();
    let asked = soon(window.ask_by_name("add", two)).await.unwrap();
    let total = soon(asked).await.unwrap();
    heard.push(serde_json::to_string(&soon(follower.next()).await.unwrap()).unwrap());
    assert_eq!(total.get(), "3");
    assert_eq!(
        heard,
        [
            r#"{"whole":{"revision":0,"state":[1]}}"#,
            r#"{"change":{"revision":1,"change":2}}"#
        ]
    );

    let nothing = serde_json::value::to_raw_value(&()).unwrap();
    let asked = soon(window.ask_by_name("unheard", nothing)).await.unwrap();
    let unheard = soon(asked).await.unwrap_err();
    assert!(
        matches!(&unheard, LinkError::UnknownName { name } if name == "unheard"),
        "{unheard:?}"
    );
    let mut unknown = window.follow_by_name("unheard").await.unwrap();
    assert!(matches!(
        soon(unknown.next()).await,
        Err(LinkError::UnknownName { .. })
    ));
}

/// JSON has no key made of two numbers, so this state cannot be written once it holds one.
struct Unwritable;
impl Topic for Unwritable {
    const NAME: &'static str = "unwritable";
    type State = HashMap<(u8, u8), u8>;
    type Change = u8;
}

#[tokio::test]
async fn a_window_is_told_when_the_state_it_follows_cannot_be_written() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let state = Arc::new(SharedState::<Unwritable>::new(HashMap::from([((1, 2), 3)])));
    let mut services = Services::new();
    services.share(state).unwrap();
    let _core = Core::start(&guard, Role::Core, services);
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    let mut follower = window.follow::<Unwritable>().await.unwrap();
    let told = soon(follower.next()).await.err();
    assert!(
        matches!(&told, Some(LinkError::Failed(failure)) if failure.name == "LinkJsonError"),
        "{told:?}"
    );
}
