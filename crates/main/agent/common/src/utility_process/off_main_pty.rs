//! `off-main-pty.ts`: a program in a terminal nobody sees, in the process that hosts the terminals, or here
//! when that host is gone.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use tokio::sync::mpsc;

use crate::shared::child_env::{Environment, without_own_process_variables};
use crate::utility_process::off_main_cli::OffMain;

/// `OffMainPtyOptions`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OffMainPtyOptions {
    /// The terminal's name, such as `xterm-256color`.
    pub name: String,
    /// Its width.
    pub cols: u16,
    /// Its height.
    pub rows: u16,
    /// The folder the program starts in.
    pub cwd: String,
    /// The program's whole environment.
    pub env: Environment,
}

/// A program's arguments. Windows also takes them as one line that is already quoted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtyArguments {
    /// One by one.
    List(Vec<String>),
    /// As one line.
    Line(String),
}

/// What a terminal tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtyEvent {
    /// `onData`
    Data(String),
    /// `onExit`
    Exit {
        /// The program's exit code.
        exit_code: i64,
        /// The number of the signal it ended by.
        signal: Option<i64>,
    },
}

/// `OffMainPty` without its events.
pub trait PtyHandle: Send + Sync {
    /// The program's process number.
    fn pid(&self) -> u32;
    /// Types into the terminal. Nothing happens when the program is over.
    fn write(&self, data: &str);
    /// Gives it another size.
    fn resize(&self, cols: u16, rows: u16);
    /// Closes it.
    fn kill(&self);
}

/// `OffMainPty`
pub struct OffMainPty {
    /// To type into it and to close it.
    pub handle: Arc<dyn PtyHandle>,
    /// What it tells.
    pub events: mpsc::UnboundedReceiver<PtyEvent>,
}

/// Why no terminal opened.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PtyError {
    /// `HostUnavailableError`: there is no host to open it, so it can open here.
    #[error("{0}")]
    HostUnavailable(String),
    /// The program did not start.
    #[error("{0}")]
    Failed(String),
}

/// `OffMainPtySpawner`: opens a terminal, in the host or here.
pub type OffMainPtySpawner = Arc<
    dyn Fn(
            &str,
            &PtyArguments,
            &OffMainPtyOptions,
        ) -> BoxFuture<'static, Result<OffMainPty, PtyError>>
        + Send
        + Sync,
>;

impl OffMain {
    /// `setOffMainPtySpawner(spawner)`
    pub fn set_pty_spawner(&self, spawner: Option<OffMainPtySpawner>) {
        *crate::write(&self.pty_spawner) = spawner;
    }

    /// `spawnOffMainPty(file, args, options)`. `open_here` is `node-pty` with the guard on its input, which
    /// the crate that has the terminals gives. Once the host took the request nothing starts here.
    pub async fn spawn_off_main_pty(
        &self,
        file: &str,
        args: &PtyArguments,
        requested: &OffMainPtyOptions,
        open_here: &OffMainPtySpawner,
    ) -> Result<OffMainPty, PtyError> {
        let options = OffMainPtyOptions {
            env: without_own_process_variables(&requested.env),
            ..requested.clone()
        };
        let in_host = crate::read(&self.pty_spawner).clone();
        if let Some(open_in_host) = in_host {
            match open_in_host(file, args, &options).await {
                Err(PtyError::HostUnavailable(_)) => {}
                answer => return answer,
            }
        }
        open_here(file, args, &options).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Platform;
    use crate::lock;
    use crate::process::fake::FakeProcesses;
    use std::sync::Mutex;

    fn refusing(
        log: &Arc<Mutex<Vec<String>>>,
        name: &'static str,
        error: PtyError,
    ) -> OffMainPtySpawner {
        let log = Arc::clone(log);
        Arc::new(move |file, _, options| {
            lock(&log).push(format!("{name} {file} {}", options.env.len()));
            let error = error.clone();
            Box::pin(async move { Err(error) })
        })
    }

    #[tokio::test]
    async fn opens_here_only_when_there_is_no_host() {
        let off_main = OffMain::new(Arc::new(FakeProcesses::default()), Platform::Linux, None);
        let log = Arc::new(Mutex::new(Vec::new()));
        let failed = PtyError::Failed("no such program".to_owned());
        let gone = PtyError::HostUnavailable("gone".to_owned());
        let here = refusing(&log, "here", failed.clone());
        let options = OffMainPtyOptions {
            name: "xterm-256color".to_owned(),
            cols: 80,
            rows: 24,
            cwd: "/work".to_owned(),
            env: [("CHROME_CRASHPAD_PIPE_NAME".to_owned(), "x".to_owned())].into(),
        };
        let args = PtyArguments::List(Vec::new());
        for in_host in [None, Some(gone), Some(failed.clone())] {
            off_main.set_pty_spawner(in_host.map(|error| refusing(&log, "host", error)));
            let answer = off_main
                .spawn_off_main_pty("agent", &args, &options, &here)
                .await;
            assert_eq!(answer.err(), Some(failed.clone()));
            lock(&log).push("-".to_owned());
        }
        assert_eq!(
            *lock(&log),
            [
                "here agent 0",
                "-",
                "host agent 0",
                "here agent 0",
                "-",
                "host agent 0",
                "-"
            ]
        );
    }
}
