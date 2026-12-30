//! The program on the host: `daemon` holds the terminals, and `relay` is what `ssh` starts for each connection.
//!
//! The relay carries bytes between `ssh` and the daemon's socket, and starts the daemon when none answers. The
//! daemon outlives every connection. One daemon runs per folder.

use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep};

use super::helper_server::{CoreEvents, HelperServer, HelperServerOptions, PtyCore};
use super::host_files::HostFiles;
use super::program_versions::program_directory_of;
use super::socket_connection::READ_BYTES;
use crate::Later;
use crate::connection::{Clock, Connection, iso_time};
use crate::error::RemoteError;
use crate::host_path::{base_name, join, resolve};

/// The daemon's socket. The name is short and relative, because a socket's whole path may take 108 bytes.
const SOCKET_NAME: &str = "s";
const DAEMON_LOG: &str = "daemon.log";
const LAST_EXIT: &str = "last-exit.json";
/// How long the daemon's PTY core gathers output before it sends it: the core's `coalesceMs`.
pub const COALESCE_MS: u64 = 250;
const RELAY_CONNECT_WINDOW: Duration = Duration::from_secs(8);
const RELAY_RETRY: Duration = Duration::from_millis(100);
/// The mode of a file that says none.
const DEFAULT_MODE: u32 = 0o666;
const UNCAUGHT: &str = "uncaughtException";
const UNCAUGHT_CODE: i32 = 70;
const LISTEN_FAILED_CODE: i32 = 71;

/// A signal that asks the daemon to end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndSignal {
    Hangup,
    Interrupt,
    Terminate,
}

impl EndSignal {
    const fn name_and_number(self) -> (&'static str, i32) {
        match self {
            Self::Hangup => ("SIGHUP", 1),
            Self::Interrupt => ("SIGINT", 2),
            Self::Terminate => ("SIGTERM", 15),
        }
    }
}

/// The relay's end of the daemon's socket.
pub trait HostSocket: AsyncRead + AsyncWrite + Send + Unpin {}
impl<Socket: AsyncRead + AsyncWrite + Send + Unpin> HostSocket for Socket {}

/// Told what went wrong when the program panics.
pub type PanicRecord = Box<dyn Fn(&str) + Send + Sync>;

/// What the host program does with the system beyond files. Every error has Node's code and words.
#[expect(
    clippy::missing_errors_doc,
    reason = "each one fails when the system refuses the call it is named after"
)]
pub trait HostSystem: Send + Sync {
    /// Make a folder that only its owner may open, and give one that is there the same mode.
    fn make_own_folder(&self, path: &str) -> Result<(), RemoteError>;
    fn append(&self, path: &str, text: &str) -> Result<(), RemoteError>;
    /// Make it the program's current folder.
    fn enter_folder(&self, path: &str) -> Result<(), RemoteError>;
    fn user_id(&self) -> u32;
    /// Take a name no other program of this computer can hold at the same time. It is held until this one ends.
    fn take_lock(&self, name: &str) -> Result<(), RemoteError>;
    /// Listen on a socket in the current folder.
    fn listen(&self, name: &str) -> Result<mpsc::Receiver<Connection>, RemoteError>;
    fn connect(&self, name: &str) -> Later<Result<Box<dyn HostSocket>, RemoteError>>;
    /// Start a program that outlives this one, with no input or output.
    fn start_detached(&self, program: &str, args: &[String]) -> Result<(), RemoteError>;
    /// From this call on a signal no longer ends the program by itself.
    fn next_signal(&self) -> Result<Later<EndSignal>, RemoteError>;
    /// When the program panics, call this and then end it with `code`.
    fn when_it_panics(&self, record: PanicRecord, code: i32);
}

/// How the program ends. The caller ends the process with the code at once, whatever still runs in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostExit {
    pub code: i32,
    /// A line for the error output.
    pub complaint: Option<String>,
}

impl HostExit {
    const fn silent(code: i32) -> Self {
        Self {
            code,
            complaint: None,
        }
    }
}

pub struct HostProgram {
    /// What starts this program, before its own arguments. The last one is its file in the version folder,
    /// `<home>/.kangentic/host/<version>/app/<file>`.
    pub program: Vec<String>,
    /// Its own arguments: `daemon` or `relay`, and `--dir <folder>`.
    pub args: Vec<String>,
    pub home_directory: String,
    pub current_folder: String,
    pub system: Arc<dyn HostSystem>,
}

impl HostProgram {
    /// Do what the arguments say, until it is over. It needs a Tokio runtime.
    ///
    /// `daemon` gives the helper's options and its PTY core, and is called only for a daemon. The log, the way
    /// to retire and the version folder are set here.
    pub async fn run<MakeCore>(
        &self,
        input: impl AsyncRead + Unpin,
        output: impl AsyncWrite + Unpin,
        daemon: impl FnOnce() -> (HelperServerOptions, MakeCore),
    ) -> HostExit
    where
        MakeCore: FnOnce(CoreEvents) -> Arc<dyn PtyCore>,
    {
        let ended = match self.args.first().map(String::as_str) {
            Some("daemon") => {
                let (options, make_core) = daemon();
                self.run_daemon(options, make_core).await
            }
            Some("relay") => self.run_relay(input, output).await.map(|()| 0),
            _ => {
                let program: Vec<&str> = self.program.iter().map(|part| base_name(part)).collect();
                return HostExit {
                    code: 2,
                    complaint: Some(format!(
                        "usage: {} daemon|relay [--dir <folder>]",
                        program.join(" ")
                    )),
                };
            }
        };
        ended.map_or_else(
            |error| HostExit {
                code: 1,
                complaint: Some(error.message),
            },
            HostExit::silent,
        )
    }

    /// The folder of the socket and the log, made if it is not there.
    fn own_directory(&self) -> Result<String, RemoteError> {
        let named = self
            .args
            .iter()
            .position(|argument| argument == "--dir")
            .and_then(|index| self.args.get(index + 1));
        let directory = match named {
            Some(folder) => resolve(&self.current_folder, folder),
            None => resolve(&self.home_directory, ".kangentic/host/run"),
        };
        self.system.make_own_folder(&directory)?;
        Ok(directory)
    }

    async fn run_daemon<MakeCore>(
        &self,
        mut options: HelperServerOptions,
        make_core: MakeCore,
    ) -> Result<i32, RemoteError>
    where
        MakeCore: FnOnce(CoreEvents) -> Arc<dyn PtyCore>,
    {
        let directory = self.own_directory()?;
        let (endings, mut ended) = mpsc::unbounded_channel();
        let daemon = Arc::new(Daemon {
            process_id: options.process_id,
            started_at: iso_time(&options.clock),
            clock: Arc::clone(&options.clock),
            files: Arc::clone(&options.files),
            system: Arc::clone(&self.system),
            endings,
            directory,
        });
        let mut signal = self.system.next_signal()?;
        let panicking = Arc::clone(&daemon);
        let record = move |detail: &str| panicking.record_exit(UNCAUGHT, Some(detail));
        self.system.when_it_panics(Box::new(record), UNCAUGHT_CODE);

        options.program_directory = self
            .program
            .last()
            .and_then(|file| program_directory_of(&self.current_folder, file));
        let logging = Arc::clone(&daemon);
        options.log = Arc::new(move |line| logging.log(line));
        let retiring = Arc::clone(&daemon);
        options.retire = Arc::new(move || retiring.end(Ending::new("retired", None, 0)));
        let server = HelperServer::new(options, make_core);

        // The start lock. Its name is open to every local user, so the connection stays on the path in the
        // folder. A 0.74.0 daemon takes the same name.
        if let Err(error) = self
            .system
            .take_lock(&lock_name(self.system.user_id(), &daemon.directory))
        {
            let why = error.code.as_deref().unwrap_or(&error.message);
            let Err(error) = daemon.append(&format!("start lock not taken: {why}")) else {
                return Ok(0);
            };
            let ending = Ending::uncaught(&error);
            daemon.record_exit(ending.reason, ending.detail.as_deref());
            return Ok(ending.code);
        }
        let ending = match daemon.open_socket() {
            Err(ending) => ending,
            Ok(mut connections) => loop {
                tokio::select! {
                    signal = &mut signal => {
                        let (name, number) = signal.name_and_number();
                        break Ending::new(name, None, 128 + number);
                    }
                    Some(ending) = ended.recv() => break ending,
                    Some(connection) = connections.recv() => server.accept(connection),
                }
            },
        };
        daemon.record_exit(ending.reason, ending.detail.as_deref());
        Ok(ending.code)
    }

    async fn run_relay(
        &self,
        input: impl AsyncRead + Unpin,
        output: impl AsyncWrite + Unpin,
    ) -> Result<(), RemoteError> {
        let directory = self.own_directory()?;
        let deadline = Instant::now() + RELAY_CONNECT_WINDOW;
        let mut started = false;
        let socket = loop {
            let error = match self.connect(&directory).await {
                Ok(socket) => break socket,
                Err(error) => error,
            };
            if !error.has_code("ENOENT") && !error.has_code("ECONNREFUSED") {
                return Err(error);
            }
            if !started {
                self.start_daemon(&directory)?;
                started = true;
            }
            if Instant::now() > deadline {
                return Err(RemoteError::new(format!(
                    "the Kangentic helper did not start within {} s (see {})",
                    RELAY_CONNECT_WINDOW.as_secs(),
                    join(&directory, DAEMON_LOG)
                )));
            }
            sleep(RELAY_RETRY).await;
        };
        let (from_daemon, mut to_daemon) = tokio::io::split(socket);
        let sending = async {
            // Whatever stopped it, the daemon hears that no more comes. It answers by closing.
            let _ = pass_on(input, &mut to_daemon).await;
            let _ = to_daemon.shutdown().await;
            std::future::pending::<()>().await;
        };
        tokio::select! {
            () = sending => {}
            // The daemon closed, or nobody reads the output any more. Both end the relay.
            _ = pass_on(from_daemon, output) => {}
        }
        Ok(())
    }

    async fn connect(&self, directory: &str) -> Result<Box<dyn HostSocket>, RemoteError> {
        self.system.enter_folder(directory)?;
        self.system.connect(SOCKET_NAME).await
    }

    fn start_daemon(&self, directory: &str) -> Result<(), RemoteError> {
        let mut command = self.program.iter().cloned();
        let program = command.next().unwrap_or_default();
        let args: Vec<String> = command
            .chain(["daemon", "--dir", directory].map(str::to_owned))
            .collect();
        self.system.start_detached(&program, &args)
    }
}

/// Copy until the end, or until either side breaks. Each piece goes out at once: it can be one key.
async fn pass_on(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
) -> std::io::Result<()> {
    let mut buffer = vec![0; READ_BYTES];
    loop {
        let read = from.read(&mut buffer).await?;
        if read == 0 {
            return Ok(());
        }
        to.write_all(&buffer[..read]).await?;
        to.flush().await?;
    }
}

/// The start lock's name, one per user and folder. It is an abstract socket's, without its leading zero byte.
fn lock_name(user_id: u32, directory: &str) -> String {
    let hash: String = Sha256::digest(directory)
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("kangentic-host-lock-{user_id}-{hash}")
}

/// Why the daemon ends, and the code it ends with.
struct Ending {
    reason: &'static str,
    detail: Option<String>,
    code: i32,
}

impl Ending {
    const fn new(reason: &'static str, detail: Option<String>, code: i32) -> Self {
        Self {
            reason,
            detail,
            code,
        }
    }

    /// An error the original leaves uncaught.
    fn uncaught(error: &RemoteError) -> Self {
        Self::new(
            UNCAUGHT,
            Some(format!("Error: {}", error.message)),
            UNCAUGHT_CODE,
        )
    }
}

/// `last-exit.json`
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LastExit<'a> {
    reason: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
    pid: u32,
    at: String,
    started_at: &'a str,
}

/// The daemon's folder, its log and the record of its end.
///
/// The writes are a line each and made in place, because the last ones have to be on the disk before the
/// program ends.
struct Daemon {
    directory: String,
    process_id: u32,
    started_at: String,
    clock: Clock,
    files: Arc<dyn HostFiles>,
    system: Arc<dyn HostSystem>,
    endings: mpsc::UnboundedSender<Ending>,
}

impl Daemon {
    fn append(&self, line: &str) -> Result<(), RemoteError> {
        let line = format!("{} [{}] {line}\n", iso_time(&self.clock), self.process_id);
        self.system
            .append(&join(&self.directory, DAEMON_LOG), &line)
    }

    /// Kept from the original: a log that cannot be written, as on a full disk, ends the daemon and its agents.
    fn log(&self, line: &str) {
        if let Err(error) = self.append(line) {
            self.end(Ending::uncaught(&error));
        }
    }

    fn end(&self, ending: Ending) {
        // With no receiver it is ending already.
        let _ = self.endings.send(ending);
    }

    /// Write down why the daemon ends. It ends all the same when that fails.
    fn record_exit(&self, reason: &str, detail: Option<&str>) {
        let record = LastExit {
            reason,
            detail,
            pid: self.process_id,
            at: iso_time(&self.clock),
            started_at: &self.started_at,
        };
        let path = join(&self.directory, LAST_EXIT);
        if let Ok(text) = serde_json::to_vec(&record)
            && self.files.write(&path, &text, DEFAULT_MODE).is_ok()
        {
            // The exit has its own file, and only the line in the log is missing.
            let _ = self.append(&format!("exit: {reason} {}", detail.unwrap_or_default()));
        }
    }

    fn open_socket(&self) -> Result<mpsc::Receiver<Connection>, Ending> {
        let path = join(&self.directory, SOCKET_NAME);
        let uncaught = |error: RemoteError| Ending::uncaught(&error);
        self.system
            .enter_folder(&self.directory)
            .map_err(uncaught)?;
        match self.files.remove_file(&path) {
            Err(error) if !error.has_code("ENOENT") => return Err(uncaught(error)),
            _ => {}
        }
        let connections = self.system.listen(SOCKET_NAME).map_err(|error| {
            let code = error.code.as_deref().unwrap_or_default();
            let detail = format!("{code} {}", error.message);
            Ending::new("listen failed", Some(detail), LISTEN_FAILED_CODE)
        })?;
        self.files.set_mode(&path, 0o600).map_err(uncaught)?;
        self.log(&format!("listening in {}", self.directory));
        Ok(connections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names come from the original's expression, run in Node.
    #[test]
    fn a_folder_has_the_lock_name_the_original_gives_it() {
        assert_eq!(
            lock_name(1000, "/home/dev/.kangentic/host/run"),
            "kangentic-host-lock-1000-4333e23a652e25d4"
        );
        assert_eq!(
            lock_name(0, "/srv/run"),
            "kangentic-host-lock-0-26affd1e3809ed72"
        );
    }
}

#[cfg(test)]
mod signal_names {
    use super::*;

    /// The numbers POSIX gives them, as Node tells them.
    #[test]
    fn each_signal_that_ends_the_daemon_has_its_name_and_number() {
        assert_eq!(EndSignal::Hangup.name_and_number(), ("SIGHUP", 1));
        assert_eq!(EndSignal::Interrupt.name_and_number(), ("SIGINT", 2));
        assert_eq!(EndSignal::Terminate.name_and_number(), ("SIGTERM", 15));
    }
}
