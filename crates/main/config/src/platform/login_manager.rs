//! What systemd's login manager tells on Linux before the computer sleeps or shuts down, and after it woke. Electron's
//! `powerMonitor` hears the same there, and holds the computer up with the same two locks.

use futures_util::StreamExt as _;
use zbus::proxy::SignalStream;
use zbus::{Connection, OwnedFd, Proxy};

const NAME: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const INTERFACE: &str = "org.freedesktop.login1.Manager";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginNews {
    /// The computer waits until [`LoginManager::go_on`], and some seconds at most.
    Sleeps,
    Wakes,
    /// As with [`Self::Sleeps`].
    ShutsDown,
}

/// Hears the login manager until it is dropped.
pub struct LoginManager {
    manager: Proxy<'static>,
    sleeps: SignalStream<'static>,
    ends: SignalStream<'static>,
    /// The computer does not sleep before this is closed.
    before_sleep: Option<OwnedFd>,
    before_end: Option<OwnedFd>,
}

impl LoginManager {
    /// With no login manager on the bus it tells nothing, and holds nothing up.
    ///
    /// # Errors
    /// When there is no system bus.
    pub async fn hear() -> zbus::Result<Self> {
        let connection = Connection::system().await?;
        let manager = Proxy::new(&connection, NAME, PATH, INTERFACE).await?;
        let mut this = Self {
            sleeps: manager.receive_signal("PrepareForSleep").await?,
            ends: manager.receive_signal("PrepareForShutdown").await?,
            manager,
            before_sleep: None,
            before_end: None,
        };
        this.before_sleep = this.hold_up_sleep().await;
        this.before_end = this.hold_up("shutdown", "Ensure a clean shutdown").await;
        Ok(this)
    }

    /// None once the bus is gone.
    pub async fn next(&mut self) -> Option<LoginNews> {
        loop {
            let (is_sleep, signal) = tokio::select! {
                signal = self.sleeps.next() => (true, signal?),
                signal = self.ends.next() => (false, signal?),
            };
            // True before it, and false after it or when it was called off.
            let begins = match signal.body().deserialize::<bool>() {
                Ok(begins) => begins,
                Err(error) => {
                    tracing::warn!("[power] the login manager said something else: {error}");
                    continue;
                }
            };
            match (is_sleep, begins) {
                (true, true) => return Some(LoginNews::Sleeps),
                (true, false) => {
                    self.before_sleep = self.hold_up_sleep().await;
                    return Some(LoginNews::Wakes);
                }
                (false, true) => return Some(LoginNews::ShutsDown),
                (false, false) => {}
            }
        }
    }

    /// The computer need not wait any longer. After a wake it waits again the next time.
    pub fn go_on(&mut self, after: LoginNews) {
        match after {
            LoginNews::Sleeps => self.before_sleep = None,
            LoginNews::Wakes => {}
            LoginNews::ShutsDown => self.before_end = None,
        }
    }

    async fn hold_up_sleep(&self) -> Option<OwnedFd> {
        self.hold_up("sleep", "Application cleanup before suspend")
            .await
    }

    /// `Inhibit`, which holds until its descriptor is closed.
    async fn hold_up(&self, what: &str, why: &str) -> Option<OwnedFd> {
        let program = std::env::current_exe().ok();
        let program = program.as_ref().and_then(|program| program.file_name());
        let who = program.unwrap_or_default().to_string_lossy();
        let asked = self
            .manager
            .call("Inhibit", &(what, &*who, why, "delay"))
            .await;
        asked
            .inspect_err(|error| {
                tracing::warn!("[power] the computer does not wait before a {what}: {error}")
            })
            .ok()
    }
}
