//! The real system under the host program. Linux only, for its sockets with a name and no file.

use std::backtrace::Backtrace;
use std::fs::{DirBuilder, OpenOptions, Permissions, set_permissions};
use std::io::{self, Write};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener as LockHolder};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};
use tokio::process::Command;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::mpsc;
use tokio::time::sleep;

use super::host_program::{EndSignal, HostSocket, HostSystem, PanicRecord};
use super::socket_connection::connection_over;
use crate::connection::Connection;
use crate::error::RemoteError;
use crate::node_error::{connect_error, file_error, listen_error, start_error, two_file_error};
use crate::system_programs::session::lead_a_session;
use crate::{Later, lock};

/// Connections nobody has taken yet.
const WAITING_CONNECTIONS: usize = 16;
/// How long to wait when a connection cannot be taken, as with too many files open.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

#[derive(Debug, Default)]
pub struct SystemHost {
    /// Listens on the lock's name, which is what holds it.
    held: Mutex<Option<LockHolder>>,
}

impl HostSystem for SystemHost {
    fn make_own_folder(&self, path: &str) -> Result<(), RemoteError> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|error| file_error(&error, "mkdir", Some(path)))?;
        set_permissions(path, Permissions::from_mode(0o700))
            .map_err(|error| file_error(&error, "chmod", Some(path)))
    }

    fn append(&self, path: &str, text: &str) -> Result<(), RemoteError> {
        let mut file = OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .map_err(|error| file_error(&error, "open", Some(path)))?;
        file.write_all(text.as_bytes())
            .map_err(|error| file_error(&error, "write", None))
    }

    fn enter_folder(&self, path: &str) -> Result<(), RemoteError> {
        std::env::set_current_dir(path).map_err(|error| {
            let from = std::env::current_dir().unwrap_or_default();
            two_file_error(&error, "chdir", &from.to_string_lossy(), path)
        })
    }

    fn user_id(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn take_lock(&self, name: &str) -> Result<(), RemoteError> {
        let holder = SocketAddr::from_abstract_name(name)
            .and_then(|address| LockHolder::bind_addr(&address))
            .map_err(|error| listen_error(&error, name))?;
        *lock(&self.held) = Some(holder);
        Ok(())
    }

    fn listen(&self, name: &str) -> Result<mpsc::Receiver<Connection>, RemoteError> {
        let listener = UnixListener::bind(name).map_err(|error| listen_error(&error, name))?;
        let (connections, waiting) = mpsc::channel(WAITING_CONNECTIONS);
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((socket, _)) => {
                        if connections.send(connection_over(socket)).await.is_err() {
                            return;
                        }
                    }
                    Err(_) => sleep(ACCEPT_RETRY).await,
                }
            }
        });
        Ok(waiting)
    }

    fn connect(&self, name: &str) -> Later<Result<Box<dyn HostSocket>, RemoteError>> {
        let name = name.to_owned();
        Box::pin(async move {
            match UnixStream::connect(&name).await {
                Ok(socket) => Ok(Box::new(socket) as Box<dyn HostSocket>),
                Err(error) => Err(connect_error(&error, &name)),
            }
        })
    }

    /// Whoever drops a started program leaves it running, and Tokio takes note of its end.
    fn start_detached(&self, program: &str, args: &[String]) -> Result<(), RemoteError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        lead_a_session(command.as_std_mut());
        command
            .spawn()
            .map(drop)
            .map_err(|error| start_error(&error, program))
    }

    fn next_signal(&self) -> Result<Later<EndSignal>, RemoteError> {
        let listen =
            |kind| signal(kind).map_err(|error: io::Error| file_error(&error, "sigaction", None));
        let mut hangup = listen(SignalKind::hangup())?;
        let mut interrupt = listen(SignalKind::interrupt())?;
        let mut terminate = listen(SignalKind::terminate())?;
        Ok(Box::pin(async move {
            tokio::select! {
                _ = hangup.recv() => EndSignal::Hangup,
                _ = interrupt.recv() => EndSignal::Interrupt,
                _ = terminate.recv() => EndSignal::Terminate,
            }
        }))
    }

    fn when_it_panics(&self, record: PanicRecord, code: i32) {
        std::panic::set_hook(Box::new(move |panic| {
            record(&format!("{panic}\n{}", Backtrace::force_capture()));
            std::process::exit(code);
        }));
    }
}
