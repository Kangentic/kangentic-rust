//! What the core does with a window that refuses what it is asked or says nothing, and with one that comes back.

use jiff::Timestamp;
use kangentic_artifact_viewer::bridge::messages::crash_notice;
use kangentic_startup::relaunch::RelaunchContext;
use tokio::sync::mpsc::unbounded_channel;

use super::program_asked::Core;
use super::*;
use crate::startup::app_program::app_here;
use crate::window_messages::{
    Happened, SecondStart, Standing, SystemEvent, SystemTold, WindowAnswer, WindowAsks, WindowCall,
    WindowHappened, WindowStands,
};

async fn until(is_so: impl AsyncFn() -> bool) {
    let looks = async {
        while !is_so().await {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    soon(looks).await;
}

/// The main window is there.
fn stands() -> WindowStands {
    let (page, now) = (None, Standing::default());
    WindowStands { page, now }
}

/// Returns once the start of this core is over.
async fn starts(guard: &RunGuard) -> (DeskThread, Core, Window) {
    let claim = claim(guard, Role::Core).unwrap();
    let desk = DeskThread::start(guard, Handle::current()).unwrap();
    let served = desk.clone();
    let core = tokio::spawn(async move { serve(claim, &served, String::new()).await });
    let window = Window::connect(guard, Role::Core).await.unwrap();
    window.request(&stands()).await.unwrap();
    window.request(&BoardCanBeUsed {}).await.unwrap();
    window.request(&crash_notice::Take {}).await.unwrap();
    (desk, core, window)
}

// runs-here: the core is a task of this test, nothing shuts down, and nothing starts again
#[tokio::test(flavor = "multi_thread")]
async fn a_core_ends_too_when_its_window_refuses_or_says_nothing() {
    for (refuses, call) in [
        (true, WindowCall::SessionEnds),
        (false, WindowCall::SessionEnds),
        (true, WindowCall::StartAgain),
    ] {
        let (_folder, guard) = data_of_a_test();
        let (desk, core, window) = starts(&guard).await;
        let teller = Window::connect(&guard, Role::Core).await.unwrap();
        let mut asks = window.follow::<WindowAsks>().await.unwrap();
        // The event comes on another connection. Before this answer the core knows of no window that listens.
        asks.next().await.unwrap();
        let (tell, mut asked) = unbounded_channel();
        tokio::spawn(async move {
            while let Ok(update) = asks.next().await {
                if let Update::Change { change, .. } = update {
                    // The test or the core can be over by then.
                    let _ = tell.send(change.call);
                    if refuses {
                        let (id, answer) = (change.id, Err("it broke".to_owned()));
                        let _ = window.request(&WindowAnswer { id, answer }).await;
                    }
                }
            }
        });
        let restarts = call == WindowCall::StartAgain;
        if !restarts {
            let on_windows = cfg!(windows).then_some(SystemEvent::SessionEnds);
            let event = on_windows.unwrap_or(SystemEvent::ShutsDown);
            // The core can be gone before its answer is here.
            let _ = teller.request(&SystemTold { event }).await;
            let file = guard.data_dir().join("analytics-run.json");
            let run = || std::fs::read_to_string(&file).unwrap_or_default();
            until(async || run().contains(r#""os""#)).await;
        }
        // Windows leaves a core serving until it is asked to quit. Elsewhere it ends by itself.
        if restarts || cfg!(windows) {
            let ends = move |_: &Desk| {
                let app = app_here().unwrap();
                let context = RelaunchContext {
                    is_test: false,
                    dev_restart_file: None,
                    dev_restart_in_background: false,
                    now: Timestamp::now(),
                };
                if restarts {
                    app.relaunch(context).unwrap();
                } else {
                    app.quit();
                }
                Ok(())
            };
            desk.ask(ends).await.unwrap();
        }
        let ends = async {
            while asked.recv().await.unwrap() != call {}
            core.await.unwrap().unwrap();
        };
        let ended = tokio::time::timeout(Duration::from_secs(10), ends).await;
        ended.expect("the core ends by itself");
    }
}

// runs-here: the core is a task of this test, and the only process is git, in a temp folder
#[tokio::test]
async fn a_window_that_was_closed_is_the_main_one_again_once_it_stands() {
    let (_folder, guard) = data_of_a_test();
    let (_desk, core, window) = starts(&guard).await;
    let is_open = async || window.request(&SecondStart {}).await.unwrap();
    until(&is_open).await;
    let (page, what) = (None, Happened::Closed);
    let closed = WindowHappened { page, what };
    window.request(&closed).await.unwrap();
    until(async || !is_open().await).await;
    window.request(&stands()).await.unwrap();
    until(&is_open).await;
    let _ = window.request(&StopCore {}).await;
    core.await.unwrap().unwrap();
}
