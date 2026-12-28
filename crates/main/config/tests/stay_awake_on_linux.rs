//! Stay awake on Linux, over a real message bus. The two services of a desktop are played here, because the test container
//! has none, and what they hear is what Chromium asks them in 0.74.0.
#![cfg(target_os = "linux")]

use std::process::Command;
use std::sync::Arc;

use kangentic_config::platform::{STAY_AWAKE_REASON, system_stay_awake_blocker};
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zbus::Connection;
use zbus::connection::Builder;

/// Says that this program was started again, in a message bus of its own.
const HAS_A_BUS: &str = "STAY_AWAKE_TEST_HAS_A_BUS";

struct Gnome(UnboundedSender<String>);

#[zbus::interface(name = "org.gnome.SessionManager")]
impl Gnome {
    fn inhibit(&self, _program: &str, window: u32, reason: &str, flags: u32) -> u32 {
        self.0
            .send(format!("Inhibit {window} {reason:?} {flags}"))
            .unwrap();
        7
    }

    fn uninhibit(&self, cookie: u32) {
        self.0.send(format!("Uninhibit {cookie}")).unwrap();
    }
}

struct Freedesktop(UnboundedSender<String>);

#[zbus::interface(name = "org.freedesktop.PowerManagement.Inhibit")]
impl Freedesktop {
    fn inhibit(&self, _program: &str, reason: &str) -> u32 {
        self.0.send(format!("Inhibit {reason:?}")).unwrap();
        8
    }

    #[zbus(name = "UnInhibit")]
    fn un_inhibit(&self, cookie: u32) {
        self.0.send(format!("UnInhibit {cookie}")).unwrap();
    }
}

async fn gnome(heard: UnboundedSender<String>) -> Connection {
    let service = Builder::session().name("org.gnome.SessionManager");
    let service = service.serve_at("/org/gnome/SessionManager", Gnome(heard));
    service.build().await.unwrap()
}

async fn freedesktop(heard: UnboundedSender<String>) -> Connection {
    let service = Builder::session().name("org.freedesktop.PowerManagement");
    let service = service.serve_at(
        "/org/freedesktop/PowerManagement/Inhibit",
        Freedesktop(heard),
    );
    service.build().await.unwrap()
}

/// Holds, waits until the desktop has heard it, and lets go.
async fn hold_once(heard: &mut UnboundedReceiver<String>) -> [String; 2] {
    let blocker = system_stay_awake_blocker(Handle::current(), Arc::new(|_, _| {}));
    blocker.hold();
    blocker.hold();
    let asked = heard.recv().await.unwrap();
    blocker.release();
    [asked, heard.recv().await.unwrap()]
}

#[tokio::test]
#[ignore = "needs the VM"]
async fn asks_the_desktop_not_to_sleep() {
    if std::env::var_os(HAS_A_BUS).is_none() {
        let mut again = Command::new("dbus-run-session");
        again.arg("--").arg(std::env::current_exe().unwrap());
        again.args([
            "--ignored",
            "--exact",
            "stay_awake_on_linux::asks_the_desktop_not_to_sleep",
        ]);
        assert!(again.env(HAS_A_BUS, "1").status().unwrap().success());
        return;
    }
    let (says, mut heard) = unbounded_channel();

    // GNOME first, also where both are there.
    let other = freedesktop(says.clone()).await;
    let first = gnome(says).await;
    let asked = format!("Inhibit 0 {STAY_AWAKE_REASON:?} 4");
    assert_eq!(
        hold_once(&mut heard).await,
        [asked, "Uninhibit 7".to_owned()]
    );

    first.close().await.unwrap();
    let asked = format!("Inhibit {STAY_AWAKE_REASON:?}");
    assert_eq!(
        hold_once(&mut heard).await,
        [asked, "UnInhibit 8".to_owned()]
    );
    drop(other);
    assert!(heard.try_recv().is_err(), "each asked once");
}
