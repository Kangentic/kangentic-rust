//! The app's end against something else than its own host: another process, or one that says or refuses the wrong thing.

use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_common::Platform;
use kangentic_core_link::{Failure, Services, claim};
use serde_json::value::RawValue;
use tempfile::TempDir;

use super::*;
use crate::test_log::Log;

/// The number the app believes its host has.
const STARTED: u32 = 4_100;

/// Listens where the host would, and answers as `services` say.
fn serve(folder: &TempDir, services: Services) {
    let guard = RunGuard::new(folder.path()).unwrap();
    let claim = claim(&guard, Role::Terminals).unwrap();
    tokio::spawn(claim.serve(services, std::future::pending()));
}

/// The launcher of a host that runs for this folder, and what the app hears of it.
fn launch(
    folder: &TempDir,
    is_alive: bool,
) -> (Arc<dyn HostProcess>, mpsc::UnboundedReceiver<HostNews>) {
    let launcher = LinkLauncher::new(LauncherParts {
        guard: RunGuard::new(folder.path()).unwrap(),
        runtime: Handle::current(),
        start: Box::new(|| Ok(STARTED)),
        is_alive: Arc::new(move |_| is_alive),
        exit_code: Arc::new(|_| Some(7)),
    });
    let (sender, news) = mpsc::unbounded_channel();
    let hear = Box::new(move |news| drop(sender.send(news)));
    let stderr = StderrTail::new("", Platform::Linux);
    (launcher.start(&stderr, hear).unwrap(), news)
}

async fn gone(news: &mut mpsc::UnboundedReceiver<HostNews>) {
    let ended = tokio::time::timeout(Duration::from_secs(30), news.recv()).await;
    assert!(matches!(ended, Ok(Some(HostNews::Exited(Some(7))))));
}

#[tokio::test]
async fn a_host_that_is_not_the_one_that_was_started_is_left_alone() {
    let log = Log::default();
    let _heard = log.hear();
    let folder = tempfile::tempdir().unwrap();
    let mut services = Services::new();
    services
        .answer(|_, HostPid| async { Ok(STARTED + 1) })
        .unwrap();
    let was_told = Arc::new(AtomicBool::new(false));
    let told = Arc::clone(&was_told);
    services
        .answer(move |_, TellHost(_)| {
            told.store(true, Ordering::Relaxed);
            async { Ok(()) }
        })
        .unwrap();
    serve(&folder, services);
    let (host, mut news) = launch(&folder, false);
    host.post(ToHost::Command(crate::protocol::HostCommand::Shutdown {
        exit_wait_ms: None,
    }))
    .unwrap();
    gone(&mut news).await;
    assert_eq!(
        log.about("could not be reached"),
        ["WARN [pty-host] the host could not be reached: another host answers"]
    );
    assert!(!was_told.load(Ordering::Relaxed));
}

#[tokio::test(start_paused = true)]
async fn a_host_that_does_not_answer_is_given_up_in_time() {
    let log = Log::default();
    let _heard = log.hear();
    let folder = tempfile::tempdir().unwrap();
    let mut services = Services::new();
    services
        .answer(|_, HostPid| std::future::pending::<Result<u32, Failure>>())
        .unwrap();
    serve(&folder, services);
    let (_host, mut news) = launch(&folder, false);
    // The held time runs past the wait while nothing answers.
    let ended = news.recv().await;
    assert!(matches!(ended, Some(HostNews::Exited(Some(7)))));
    assert_eq!(
        log.about("could not be reached"),
        ["WARN [pty-host] the host could not be reached: it did not answer in time"]
    );
}

#[tokio::test]
async fn what_the_host_says_that_cannot_be_read_is_said_in_the_log_and_the_rest_is_heard() {
    let log = Log::default();
    let _heard = log.hear();
    let folder = tempfile::tempdir().unwrap();
    let mut services = Services::new();
    services.answer(|_, HostPid| async { Ok(STARTED) }).unwrap();
    services
        .answer(|_, NextNews { after }| async move {
            if after > 0 {
                return Err(Failure::new("Error", "no more news"));
            }
            let item = |item: &OutboxItem| serde_json::value::to_raw_value(item).unwrap();
            Ok(vec![
                RawValue::from_string("7".to_owned()).unwrap(),
                item(&OutboxItem::Message(FromHost::Ready)),
            ])
        })
        .unwrap();
    serve(&folder, services);
    let (_host, mut news) = launch(&folder, true);
    let first = news.recv().await;
    assert!(matches!(first, Some(HostNews::Message(FromHost::Ready))));
    gone(&mut news).await;
    assert_eq!(log.about("cannot be read").len(), 1);
    let ended = log.about("the link to the host ended");
    assert!(ended[0].contains("no more news"), "{ended:?}");
}

#[tokio::test]
async fn a_host_that_refuses_to_hear_the_app_counts_as_gone() {
    let log = Log::default();
    let _heard = log.hear();
    let folder = tempfile::tempdir().unwrap();
    let mut services = Services::new();
    services.answer(|_, HostPid| async { Ok(STARTED) }).unwrap();
    services
        .answer(|_, NextNews { .. }| std::future::pending::<Result<Vec<Box<RawValue>>, Failure>>())
        .unwrap();
    services
        .answer(|_, TellHost(_)| async { Err(Failure::new("Error", "not the app")) })
        .unwrap();
    serve(&folder, services);
    let (host, mut news) = launch(&folder, true);
    host.post(ToHost::Command(crate::protocol::HostCommand::Shutdown {
        exit_wait_ms: None,
    }))
    .unwrap();
    gone(&mut news).await;
    let ended = log.about("the link to the host ended");
    assert!(ended[0].contains("not the app"), "{ended:?}");
}
