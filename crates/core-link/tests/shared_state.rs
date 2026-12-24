//! Two windows on one core see the same state.
#![expect(clippy::unwrap_used, reason = "test code")]

mod common;

use std::future::pending;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::{Add, Added, Core, DataFolder, soon};
use kangentic_core_link::{
    Failure, Follower, LinkError, Request, Role, Services, SharedState, Topic, Update, Window,
};
use serde::{Deserialize, Serialize};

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

    let first = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let second = Arc::new(Window::connect(&guard, Role::Core).await.unwrap());
    let mut first_follower = first.follow::<Added>().await.unwrap();
    // Both windows change it, at the same time.
    let changing: Vec<_> = [(&first, 0), (&second, 1)]
        .map(|(window, odd)| {
            let window = Arc::clone(window);
            tokio::spawn(async move {
                for number in 0..500 {
                    window.request(&Add(number * 2 + odd)).await.unwrap();
                }
            })
        })
        .into();
    let mut by_first = Vec::new();
    copy(&mut first_follower, &mut by_first, 200).await;
    let mut second_follower = second.follow::<Added>().await.unwrap();
    let mut by_second = Vec::new();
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
                change: (number, _), ..
            } => {
                assert_eq!(number, held + 1);
                held = number;
            }
        }
    }
    assert!(wholes > 0);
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
    assert!(matches!(unheard, LinkError::UnknownName { .. }), "{unheard:?}");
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
    // Sent without waiting for an answer. Polling each once sends it.
    let requests: Vec<_> = (0..50).map(Add).collect();
    let mut waiting: Vec<_> = requests.iter().map(|add| Box::pin(window.request(add))).collect();
    std::future::poll_fn(|context| {
        for request in &mut waiting {
            assert!(request.as_mut().poll(context).is_pending());
        }
        std::task::Poll::Ready(())
    })
    .await;
    for request in waiting {
        soon(request).await.unwrap();
    }
    numbers.read(|state| assert!(state.iter().copied().eq(0..50), "{state:?}"));
}
