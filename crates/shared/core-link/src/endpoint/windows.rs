//! A named pipe that only this user can open.
//!
//! Windows' own default would let every account on the computer read it, so each pipe is made with an
//! access list that names one user.
//!
//! Each run listens on a name of its own, written to a file in the data folder. With one fixed name, a
//! hung window that still holds the pipe of a crashed process would keep the next one from listening.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use uuid::Uuid;
use windows::Win32::Foundation::{CloseHandle, ERROR_PIPE_BUSY, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SDDL_REVISION_1, SE_KERNEL_OBJECT,
};
use windows::Win32::Security::{
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::core::{HSTRING, PWSTR};

use crate::error::LinkError;
use crate::message::Role;

pub(crate) type ServerStream = NamedPipeServer;
pub(crate) type ClientStream = NamedPipeClient;

const PIPE_BYTES: u32 = 64 * 1024;
/// How long a window waits while every free end of the pipe is being taken by others.
const BUSY_TRIES: u32 = 500;
const BUSY_WAIT: Duration = Duration::from_millis(10);
/// How long to wait before making the next end of the pipe when the system refused one.
const REFUSED_WAIT: Duration = Duration::from_millis(50);

pub(crate) struct Listener {
    name: String,
    /// The owner and the access list, in Windows' text form.
    access: String,
    /// The end the next window connects to. Always one, or a window finds nothing listening.
    waiting: NamedPipeServer,
}

impl Listener {
    /// The caller holds the role's lock, so the name it writes down is the only one that counts.
    pub fn bind(data_dir: &Path, role: Role) -> Result<Self, LinkError> {
        let user = current_user()?;
        // P: nothing is inherited. GA: everything, for this user and nobody else.
        let access = format!("O:{user}D:P(A;;GA;;;{user})");
        let run = Uuid::new_v4();
        let name = pipe_name(role, run);
        let waiting = create(&name, &access, true)?;
        // Renamed into place, so that a window never reads half a name.
        let name_file = name_file(data_dir, role);
        let new_file = name_file.with_extension("pipe.new");
        fs::write(&new_file, run.to_string())?;
        fs::rename(&new_file, &name_file)?;
        Ok(Self {
            name,
            access,
            waiting,
        })
    }

    /// The next window. A window that came and went, or a refusal by the system, is not an error here:
    /// a process that holds agents goes on listening.
    pub async fn accept(&mut self) -> ServerStream {
        loop {
            let connected = self.waiting.connect().await;
            let next = loop {
                match create(&self.name, &self.access, false) {
                    Ok(next) => break next,
                    Err(_) => tokio::time::sleep(REFUSED_WAIT).await,
                }
            };
            let taken = std::mem::replace(&mut self.waiting, next);
            if connected.is_ok() {
                return taken;
            }
        }
    }
}

pub(crate) async fn connect(data_dir: &Path, role: Role) -> Result<ClientStream, LinkError> {
    let run = match fs::read_to_string(name_file(data_dir, role)) {
        Ok(run) => run,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(LinkError::NotRunning { role });
        }
        Err(source) => return Err(source.into()),
    };
    // Only an id is taken from the file, so whatever is in it cannot name a pipe on another computer.
    let run = Uuid::try_parse(run.trim()).map_err(|_| LinkError::NotRunning { role })?;
    let name = pipe_name(role, run);
    let mut tries = 0;
    let stream = loop {
        match ClientOptions::new().open(&name) {
            Ok(stream) => break stream,
            // The file was left by a process that is gone.
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Err(LinkError::NotRunning { role });
            }
            // The access list of a pipe that is not ours.
            Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
                return Err(LinkError::NotOurs { role });
            }
            Err(source) if is_busy(&source) => {
                // There is one, and it lets nobody in, as when it has claimed and does not serve yet.
                if tries == BUSY_TRIES {
                    return Err(LinkError::ConnectionLost);
                }
                tries += 1;
                tokio::time::sleep(BUSY_WAIT).await;
            }
            Err(source) => return Err(source.into()),
        }
    };
    // Before anything is said: any account can make a pipe.
    if owner_of(&stream)? != current_user()? {
        return Err(LinkError::NotOurs { role });
    }
    Ok(stream)
}

fn is_busy(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok())
        == Some(ERROR_PIPE_BUSY.0)
}

fn pipe_name(role: Role, run: Uuid) -> String {
    format!(r"\\.\pipe\kangentic-rust-{role}-{run}")
}

fn name_file(data_dir: &Path, role: Role) -> PathBuf {
    data_dir.join(format!("{role}.pipe"))
}

fn create(name: &str, access: &str, first: bool) -> io::Result<NamedPipeServer> {
    let descriptor = Descriptor::parse(access)?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0.0,
        bInheritHandle: false.into(),
    };
    let mut options = ServerOptions::new();
    options
        .first_pipe_instance(first)
        .reject_remote_clients(true)
        .in_buffer_size(PIPE_BYTES)
        .out_buffer_size(PIPE_BYTES);
    // SAFETY: `attributes` is a whole SECURITY_ATTRIBUTES, and it and the descriptor it points at live
    // until after the call.
    unsafe {
        options.create_with_security_attributes_raw(name, (&raw mut attributes).cast::<c_void>())
    }
}

/// A security descriptor the system allocated.
struct Descriptor(PSECURITY_DESCRIPTOR);

impl Descriptor {
    fn parse(access: &str) -> io::Result<Self> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text ends in a zero, and `descriptor` is where the system puts its allocation.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(access),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )?;
        }
        Ok(Self(descriptor))
    }
}

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: the system allocated it with LocalAlloc, and nothing else frees it.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// The user this process runs as, as the text of its security identifier.
fn current_user() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: the process handle is a constant that needs no closing, and `token` receives a handle.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token)? };
    let user = token_user(token);
    // SAFETY: `token` was opened above and is used by nothing else.
    unsafe { CloseHandle(token)? };
    user
}

fn token_user(token: HANDLE) -> io::Result<String> {
    // A TOKEN_USER and the longest identifier (68 bytes) after it, aligned for the pointer it holds.
    let mut buffer = [0_u64; 32];
    let mut length = 0;
    // SAFETY: the buffer is as long as the call is told. The TOKEN_USER the system writes at its start
    // points into the same buffer, which outlives the read.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            size_of_val(&buffer) as u32,
            &raw mut length,
        )?;
        sid_text((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

fn owner_of(stream: &NamedPipeClient) -> io::Result<String> {
    let mut owner = PSID::default();
    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the stream keeps its handle open during the call. `owner` points into `descriptor`, which
    // `held` frees after the text was made.
    unsafe {
        GetSecurityInfo(
            HANDLE(stream.as_raw_handle()),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&raw mut owner),
            None,
            None,
            None,
            Some(&raw mut descriptor),
        )
        .ok()?;
        let held = Descriptor(descriptor);
        let text = sid_text(owner);
        drop(held);
        text
    }
}

/// # Safety
/// `sid` points at a security identifier.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = PWSTR::null();
    // SAFETY: the caller vouches for `sid`. The system allocates `text`, ends it with a zero, and it is
    // freed once, after it was copied.
    unsafe {
        ConvertSidToStringSidW(sid, &raw mut text)?;
        let copied = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast::<c_void>())));
        copied.map_err(io::Error::other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows::Win32::Security::DACL_SECURITY_INFORMATION;

    /// The access list of a descriptor in the words of Windows, which has short ones for some accounts.
    fn access_text(descriptor: &Descriptor) -> String {
        let mut text = PWSTR::null();
        // SAFETY: as in `sid_text`.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                descriptor.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut text,
                None,
            )
            .unwrap();
            let copied = text.to_string().unwrap();
            LocalFree(Some(HLOCAL(text.0.cast::<c_void>())));
            copied
        }
    }

    /// The access list Windows holds for an open pipe.
    fn access_list(stream: &NamedPipeClient) -> String {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: as in `owner_of`.
        unsafe {
            let handle = HANDLE(stream.as_raw_handle());
            GetSecurityInfo(
                handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&raw mut descriptor),
            )
            .ok()
            .unwrap();
        }
        access_text(&Descriptor(descriptor))
    }

    #[tokio::test]
    async fn every_end_of_the_pipe_lets_in_this_user_and_nobody_else() {
        let folder = tempfile::tempdir().unwrap();
        let mut listener = Listener::bind(folder.path(), Role::Core).unwrap();
        // The first end is made one way and every later one another.
        for _ in 0..3 {
            let (server, client) =
                tokio::join!(listener.accept(), connect(folder.path(), Role::Core));
            let client = client.unwrap();
            let list = access_list(&client);
            // FA is every right a pipe has, which GA turns into.
            let only_us = format!("D:P(A;;FA;;;{})", current_user().unwrap());
            assert_eq!(list, access_text(&Descriptor::parse(&only_us).unwrap()));
            drop(server);
        }
    }

    #[tokio::test]
    async fn a_hung_window_does_not_keep_the_next_process_from_listening() {
        let folder = tempfile::tempdir().unwrap();
        let mut listener = Listener::bind(folder.path(), Role::Core).unwrap();
        let (server, hung) = tokio::join!(listener.accept(), connect(folder.path(), Role::Core));
        let _hung = hung.unwrap();
        drop((server, listener));
        // The next process is started only when a window finds that there is none.
        let missing = connect(folder.path(), Role::Core).await.err();
        assert!(
            matches!(missing, Some(LinkError::NotRunning { role: Role::Core })),
            "{missing:?}"
        );
        let mut listener = Listener::bind(folder.path(), Role::Core).unwrap();
        let (_server, client) = tokio::join!(listener.accept(), connect(folder.path(), Role::Core));
        client.unwrap();
    }

    #[tokio::test]
    async fn a_name_nobody_listens_on_reads_as_not_running() {
        let folder = tempfile::tempdir().unwrap();
        drop(Listener::bind(folder.path(), Role::Core).unwrap());
        for left_behind in [None, Some(r"\\elsewhere\pipe\name"), Some("")] {
            if let Some(text) = left_behind {
                fs::write(name_file(folder.path(), Role::Core), text).unwrap();
            }
            let missing = connect(folder.path(), Role::Core).await.err();
            assert!(
                matches!(missing, Some(LinkError::NotRunning { role: Role::Core })),
                "{missing:?}"
            );
        }
    }
}
