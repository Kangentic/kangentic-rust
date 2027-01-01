//! A socket in a folder only this user can enter.

use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::net::{UnixListener, UnixStream};

use crate::error::LinkError;
use crate::message::Role;

pub(crate) type ServerStream = UnixStream;
pub(crate) type ClientStream = UnixStream;

/// How long to wait after the system refused a connection, as it does when no file handle is free.
const REFUSED_WAIT: Duration = Duration::from_millis(50);

pub(crate) struct Listener {
    listener: UnixListener,
    /// The user the socket's folder belongs to, which is this one.
    user: u32,
}

impl Listener {
    /// The caller holds the role's lock, so a socket already there was left by a process that is gone.
    pub fn bind(data_dir: &Path, role: Role) -> Result<Self, LinkError> {
        let folder = socket_folder(data_dir);
        fs::create_dir_all(&folder)?;
        // Only its owner can do this, so the folder is ours once it worked.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
        let user = fs::metadata(&folder)?.uid();
        let path = socket_path(data_dir, role);
        match fs::remove_file(&path) {
            Err(source) if source.kind() != io::ErrorKind::NotFound => return Err(source.into()),
            _ => {}
        }
        Ok(Self {
            listener: UnixListener::bind(&path)?,
            user,
        })
    }

    /// The next window of this user. Anything else is turned away, and listening goes on.
    pub async fn accept(&mut self) -> ServerStream {
        loop {
            match self.listener.accept().await {
                Ok((stream, _)) if belongs_to(&stream, self.user) => return stream,
                Ok(_) => {}
                Err(_) => tokio::time::sleep(REFUSED_WAIT).await,
            }
        }
    }
}

pub(crate) async fn connect(data_dir: &Path, role: Role) -> Result<ClientStream, LinkError> {
    let stream = match UnixStream::connect(socket_path(data_dir, role)).await {
        Ok(stream) => stream,
        // No socket, or one whose process is gone.
        Err(source)
            if matches!(
                source.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            return Err(LinkError::NotRunning { role });
        }
        Err(source) if source.kind() == io::ErrorKind::PermissionDenied => {
            return Err(LinkError::NotOurs { role });
        }
        Err(source) => return Err(source.into()),
    };
    if !belongs_to(&stream, fs::metadata(data_dir)?.uid()) {
        return Err(LinkError::NotOurs { role });
    }
    Ok(stream)
}

/// The process that listens. It answers also when that one is busy.
#[cfg(target_os = "linux")]
pub(crate) async fn process(data_dir: &Path, role: Role) -> Option<u32> {
    // Nobody listens, or it is somebody else.
    let stream = connect(data_dir, role).await.ok()?;
    u32::try_from(stream.peer_cred().ok()?.pid()?).ok()
}

fn belongs_to(stream: &UnixStream, user: u32) -> bool {
    stream.peer_cred().is_ok_and(|peer| peer.uid() == user)
}

fn socket_folder(data_dir: &Path) -> PathBuf {
    data_dir.join("run")
}

/// Short, because the system allows about 104 bytes for the whole path.
fn socket_path(data_dir: &Path, role: Role) -> PathBuf {
    socket_folder(data_dir).join(format!("{role}.sock"))
}
