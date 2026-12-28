//! Sleep, a wake and a shutdown on Linux, over a real message bus. The login manager is played here, because the test
//! container has none. What it is asked is what Electron asks it.
#![cfg(target_os = "linux")]
#![expect(clippy::unwrap_used, reason = "a test")]

use std::io::{PipeReader, Read as _, pipe};
use std::process::Command;
use std::time::Duration;

use kangentic_config::platform::{LoginManager, LoginNews};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::spawn_blocking;
use tokio::time::timeout;
use zbus::connection::Builder;
use zbus::{Connection, OwnedFd};

/// Says that this program was started again, in a message bus of its own.
const HAS_A_BUS: &str = "LOGIN_MANAGER_TEST_HAS_A_BUS";
const PATH: &str = "/org/freedesktop/login1";

/// A lock that was asked for. Its end is read once the lock is given back.
type Asked = (String, PipeReader);

struct Login(UnboundedSender<Asked>);

#[zbus::interface(name = "org.freedesktop.login1.Manager")]
impl Login {
    fn inhibit(&self, what: &str, _who: &str, why: &str, mode: &str) -> OwnedFd {
        let (end, lock) = pipe().unwrap();
        self.0
            .send((format!("{what}, {why:?}, {mode}"), end))
            .unwrap();
        std::os::fd::OwnedFd::from(lock).into()
    }
}

async fn say(login: &Connection, signal: &str, begins: bool) {
    let interface = "org.freedesktop.login1.Manager";
    let body = (begins,);
    let said = login.emit_signal(None::<&str>, PATH, interface, signal, &body);
    said.await.unwrap();
}

async fn asked(locks: &mut UnboundedReceiver<Asked>, expected: &str) -> PipeReader {
    let (what, end) = timeout(Duration::from_secs(5), locks.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(what, expected);
    end
}

async fn is_given_back(mut lock: PipeReader) {
    let read = spawn_blocking(move || lock.read(&mut [0]).unwrap());
    assert_eq!(
        timeout(Duration::from_secs(5), read)
            .await
            .unwrap()
            .unwrap(),
        0
    );
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn hears_sleep_and_shutdown_and_holds_them_up() {
    if std::env::var_os(HAS_A_BUS).is_none() {
        let mut again = Command::new("dbus-run-session");
        again.args(["--", "sh", "-c"]);
        again.arg("DBUS_SYSTEM_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS exec \"$0\" \"$@\"");
        again.arg(std::env::current_exe().unwrap());
        again.args([
            "--ignored",
            "--exact",
            "hears_sleep_and_shutdown_and_holds_them_up",
        ]);
        assert!(again.env(HAS_A_BUS, "1").status().unwrap().success());
        return;
    }
    // Nobody is there yet, which is no error. No answer comes to what it asks, so it does not wait for one.
    let early = timeout(Duration::from_secs(5), LoginManager::hear());
    drop(early.await.unwrap().unwrap());

    let (says, mut locks) = unbounded_channel();
    let login = Builder::session().name("org.freedesktop.login1");
    let login = login.serve_at(PATH, Login(says)).build().await.unwrap();
    let mut manager = LoginManager::hear().await.unwrap();
    let before_sleep = "sleep, \"Application cleanup before suspend\", delay";
    let sleep = asked(&mut locks, before_sleep).await;
    let end = asked(&mut locks, "shutdown, \"Ensure a clean shutdown\", delay").await;

    say(&login, "PrepareForSleep", true).await;
    assert_eq!(manager.next().await, Some(LoginNews::Sleeps));
    assert!(locks.try_recv().is_err());
    manager.go_on(LoginNews::Sleeps);
    is_given_back(sleep).await;

    say(&login, "PrepareForSleep", false).await;
    assert_eq!(manager.next().await, Some(LoginNews::Wakes));
    let second = asked(&mut locks, before_sleep).await;

    // The second sleep waits as the first one did.
    say(&login, "PrepareForSleep", true).await;
    assert_eq!(manager.next().await, Some(LoginNews::Sleeps));
    manager.go_on(LoginNews::Sleeps);
    is_given_back(second).await;
    say(&login, "PrepareForSleep", false).await;
    assert_eq!(manager.next().await, Some(LoginNews::Wakes));
    let again = asked(&mut locks, before_sleep).await;

    // One that was called off is no news.
    say(&login, "PrepareForShutdown", false).await;
    say(&login, "PrepareForShutdown", true).await;
    assert_eq!(manager.next().await, Some(LoginNews::ShutsDown));
    manager.go_on(LoginNews::ShutsDown);
    is_given_back(end).await;

    drop(manager);
    is_given_back(again).await;
}
