//! A running core is found, and a second one refuses to start.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::{Core, DataFolder, PATIENCE, asked_to, soon, this_program_again};
use kangentic_core_link::{
    LinkError, Request, Role, Services, Window, claim, find_or_start, start_detached,
};
use kangentic_run_guard::RunGuard;
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

#[derive(Serialize, Deserialize)]
struct WhoAreYou;
impl Request for WhoAreYou {
    const NAME: &'static str = "who";
    type Answer = u32;
}

/// End, the way the request says. A core of these tests also ends by itself.
#[derive(Serialize, Deserialize)]
struct End {
    crash: bool,
}
impl Request for End {
    const NAME: &'static str = "end";
    type Answer = ();
}

fn start_core(folder: &Path) -> impl FnOnce() -> std::io::Result<()> + Send + 'static {
    let folder = PathBuf::from(folder);
    move || start_detached(&mut this_program_again("one_core::again", "core", &folder)).map(|_| ())
}

#[tokio::test]
async fn a_second_one_refuses_and_the_first_goes_on() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let mut services = Services::new();
    services.answer(|_, WhoAreYou| async { Ok(7) }).unwrap();
    let core = Core::start(&guard, Role::Core, services);

    let second = claim(&guard, Role::Core).err();
    assert!(
        matches!(second, Some(LinkError::AlreadyRunning { role: Role::Core })),
        "{second:?}"
    );
    let window = find_or_start(&guard, Role::Core, PATIENCE, || panic!("one is running"))
        .await
        .unwrap();
    assert_eq!(window.request(&WhoAreYou).await.unwrap(), 7);

    // The terminals' process and another data folder are separate.
    let missing = Window::connect(&guard, Role::Terminals).await.err();
    assert!(
        matches!(
            missing,
            Some(LinkError::NotRunning {
                role: Role::Terminals
            })
        ),
        "{missing:?}"
    );
    drop(claim(&guard, Role::Terminals).unwrap());
    drop(claim(&DataFolder::new().guard(), Role::Core).unwrap());

    // Once it has stopped, another can start, though a window of the first is still open.
    core.stop().await;
    let _next = claim(&guard, Role::Core).unwrap();
}

/// Two versions of the app can be on a computer, and a window has to be of the same one as its core.
// runs-here: the core is a task of this test, and no program starts
#[cfg(target_os = "linux")]
#[tokio::test]
async fn the_program_of_a_core_is_known_also_before_it_serves() {
    use kangentic_core_link::program_of;

    let folder = DataFolder::new();
    let guard = folder.guard();
    assert_eq!(program_of(&guard, Role::Core).await, None);
    let claimed = claim(&guard, Role::Core).unwrap();
    let own = std::env::current_exe().unwrap().canonicalize().unwrap();
    assert_eq!(program_of(&guard, Role::Core).await, Some(own));
    assert_eq!(program_of(&guard, Role::Terminals).await, None);
    drop(claimed);
    assert_eq!(program_of(&guard, Role::Core).await, None);
}

/// One that has claimed its role and does not serve yet is waited for, and not started again.
#[tokio::test]
async fn one_that_never_answers_ends_the_wait_in_time() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let _claimed = claim(&guard, Role::Core).unwrap();
    let started = Instant::now();
    let wait = Duration::from_millis(300);
    let silent = find_or_start(&guard, Role::Core, wait, || panic!("one is there"))
        .await
        .err();
    assert!(
        matches!(silent, Some(LinkError::ConnectionLost)),
        "{silent:?}"
    );
    // It gives up on its own after 10 seconds.
    assert!(started.elapsed() < Duration::from_secs(8));
}

/// It began to run and ended before it had its role, so nobody answers and nobody starts it again.
// runs-here: no program starts
#[tokio::test]
async fn one_that_never_comes_ends_the_wait_in_time() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let wait = Duration::from_millis(300);
    let missing = soon(find_or_start(&guard, Role::Core, wait, || Ok(())))
        .await
        .err();
    assert!(
        matches!(missing, Some(LinkError::NotRunning { role: Role::Core })),
        "{missing:?}"
    );
}

/// Windows looks for viruses in a new program before it lets it run, and that can take longer than the wait.
// runs-here: the core is a task of this test, and no program starts
#[tokio::test]
async fn the_wait_begins_once_the_start_is_done() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let wait = Duration::from_secs(1);
    let (started, core) = std::sync::mpsc::channel();
    let (runtime, of_core) = (tokio::runtime::Handle::current(), guard.clone());
    let start = move || {
        std::thread::sleep(wait + Duration::from_millis(200));
        let mut services = Services::new();
        services.answer(|_, WhoAreYou| async { Ok(7) }).unwrap();
        let _runtime = runtime.enter();
        started
            .send(Core::start(&of_core, Role::Core, services))
            .map_err(std::io::Error::other)
    };
    let window = find_or_start(&guard, Role::Core, wait, start)
        .await
        .unwrap();
    assert_eq!(window.request(&WhoAreYou).await.unwrap(), 7);
    core.recv().unwrap().stop().await;
}

// runs-here: starts only this test program again, as a core that a request ends
#[tokio::test]
async fn is_started_when_missing_found_when_running_and_started_again_after_a_crash() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    let first = find_or_start(&guard, Role::Core, PATIENCE, start_core(folder.path()))
        .await
        .unwrap();
    let pid = first.request(&WhoAreYou).await.unwrap();
    assert_ne!(pid, std::process::id());
    let second = claim(&guard, Role::Core).err();
    assert!(
        matches!(second, Some(LinkError::AlreadyRunning { .. })),
        "{second:?}"
    );

    let ended = first.request(&End { crash: true }).await;
    assert!(matches!(ended, Err(LinkError::ConnectionLost)), "{ended:?}");
    soon(first.lost()).await;
    let next = find_or_start(&guard, Role::Core, PATIENCE, start_core(folder.path()))
        .await
        .unwrap();
    assert_ne!(next.run(), first.run());
    assert_ne!(next.request(&WhoAreYou).await.unwrap(), pid);
    let _ = next.request(&End { crash: false }).await;
    soon(next.lost()).await;
}

// runs-here: starts only this test program again, as cores that a request or a refusal ends
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn windows_that_start_together_end_up_on_one_core() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    std::fs::create_dir(folder.path().join("ended")).unwrap();
    let starts = Arc::new(AtomicUsize::new(0));
    let opening: Vec<_> = (0..4)
        .map(|_| {
            let (guard, starts) = (guard.clone(), Arc::clone(&starts));
            let start_core = start_core(folder.path());
            tokio::spawn(async move {
                let start = move || {
                    starts.fetch_add(1, Ordering::Relaxed);
                    start_core()
                };
                find_or_start(&guard, Role::Core, PATIENCE, start)
                    .await
                    .unwrap()
            })
        })
        .collect();
    let mut windows = Vec::new();
    for window in opening {
        windows.push(soon(window).await.unwrap());
    }
    assert!(
        windows
            .iter()
            .all(|window| window.run() == windows[0].run())
    );
    // One that was slow to start can find the first already ended, and is a core then. End that too.
    let started = starts.load(Ordering::Relaxed);
    assert!(started >= 1);
    soon(async {
        while std::fs::read_dir(folder.path().join("ended"))
            .unwrap()
            .count()
            < started
        {
            if let Ok(window) = Window::connect(&guard, Role::Core).await {
                let _ = window.request(&End { crash: false }).await;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}

// runs-here: starts only this test program again, as a window that crashes and the core it started
#[tokio::test]
async fn a_core_goes_on_when_the_window_that_started_it_crashes() {
    let folder = DataFolder::new();
    let guard = folder.guard();
    // Read to its end, which comes when the window is gone. A core that held on to the window's output
    // would keep whoever started the window waiting.
    let mut window = this_program_again("one_core::again", "window", folder.path());
    let window = soon(tokio::task::spawn_blocking(move || window.output())).await;
    assert!(!window.unwrap().unwrap().status.success());

    let started = std::fs::read_to_string(folder.path().join("core-pid")).unwrap();
    let window = Window::connect(&guard, Role::Core).await.unwrap();
    assert_eq!(
        window.request(&WhoAreYou).await.unwrap().to_string(),
        started
    );
    let _ = window.request(&End { crash: false }).await;
    soon(window.lost()).await;
}

/// Not a test of its own: what the second processes do. In an ordinary run it returns at once.
// runs-here: starts only this test program again, as a core that a request or its own deadline ends
#[tokio::test]
async fn again() {
    let Some((task, folder)) = asked_to() else {
        return;
    };
    let guard = RunGuard::new(&folder).unwrap();
    match task.as_str() {
        "core" => {
            let ended = folder.join("ended").join(std::process::id().to_string());
            let claim = match claim(&guard, Role::Core) {
                Ok(claim) => claim,
                Err(LinkError::AlreadyRunning { .. }) => {
                    // Only one test counts them.
                    let _ = std::fs::write(ended, "");
                    return;
                }
                Err(error) => panic!("{error}"),
            };
            let stop = Arc::new(Notify::new());
            let mut services = Services::new();
            services
                .answer(|_, WhoAreYou| async { Ok(std::process::id()) })
                .unwrap();
            services
                .answer({
                    let stop = Arc::clone(&stop);
                    move |_, End { crash }| {
                        if crash {
                            std::process::abort();
                        }
                        stop.notify_one();
                        async { Ok(()) }
                    }
                })
                .unwrap();
            claim.serve(services, stop.notified()).await;
            let _ = std::fs::write(ended, "");
        }
        "window" => {
            let wait = Duration::from_secs(20);
            let window = find_or_start(&guard, Role::Core, wait, start_core(&folder))
                .await
                .unwrap();
            let pid = window.request(&WhoAreYou).await.unwrap();
            std::fs::write(folder.join("core-pid"), pid.to_string()).unwrap();
            std::process::abort();
        }
        other => panic!("{other}"),
    }
}
