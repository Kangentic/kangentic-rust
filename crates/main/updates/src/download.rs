//! Keeps the package of one release on the disk, so that a restart of the app does not download it again.
//!
//! The folder is the one the Electron app uses, with the same files in it: the package under its name once it is whole and has
//! the hash of the feed, and `update-info.json` beside it.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_shared_domain::missing_file::is_not_found;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest as _, Sha512};
use tokio::io::AsyncWriteExt as _;

use crate::choice::Wanted;
use crate::fault::Fault;
use crate::feed::is_plain_name;
use crate::net::Net;

const ABOUT: &str = "update-info.json";

/// How long a new file may be held by another program, such as a virus scanner that looks at it.
const BUSY_TRIES: u32 = 60;
const BUSY_PAUSE: Duration = Duration::from_millis(500);

/// How many more names an unfinished download tries.
const OTHER_NAMES: u32 = 3;

/// How much of a kept package is read at once.
const PIECE: usize = 256 * 1024;

/// A package on the disk whose hash is the one of the feed. Only [`Cache::get`] and
/// [`Waiting::checked`] make one, and only one of these is installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedFile(PathBuf);

impl CheckedFile {
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// For a test of what comes after the download.
    #[cfg(test)]
    pub(crate) fn of_test(path: &Path) -> Self {
        Self(path.to_owned())
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct About {
    file_name: String,
    sha512: String,
    /// Written by other programs too. All but `true` is a no.
    #[serde(default)]
    is_admin_rights_required: Value,
}

/// An installer of an earlier run that nobody has checked yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    pub file: PathBuf,
    /// What the feed said when it was downloaded.
    pub sha512: String,
}

impl Waiting {
    /// Reads all of it, and stops when nobody wants to know any more.
    pub fn checked(&self, stop: &AtomicBool) -> Option<CheckedFile> {
        // A file that cannot be read is downloaded again.
        let hash = hash_of(&self.file, stop).ok()?;
        (hash == self.sha512).then(|| CheckedFile(self.file.clone()))
    }
}

/// The folder for downloads.
#[derive(Debug, Clone)]
pub struct Cache {
    folder: PathBuf,
}

impl Cache {
    /// `name` is the folder of this app below the user's folder for caches.
    #[must_use]
    pub fn new(caches: &Path, name: &str) -> Self {
        Self {
            folder: caches.join(name).join("pending"),
        }
    }

    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The package, from the disk when it is there and whole, and else from the network.
    ///
    /// # Errors
    /// When it does not arrive, has another hash or does not fit on the disk. Nothing of it stays then.
    pub async fn get(&self, net: &dyn Net, wanted: &Wanted) -> Result<CheckedFile, Fault> {
        if let Some(kept) = self.kept(wanted).await {
            return Ok(kept);
        }
        self.empty().await?;
        let got = self.fetch(net, wanted).await;
        if got.is_err() {
            // The first failure is the one to tell. What is left is emptied before the next download.
            let _ = self.empty().await;
        }
        got
    }

    /// The installer for Windows that an earlier run left, this app or the Electron app. One that needs an administrator is none,
    /// because only the end of the app and Restart to update can ask for one.
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        let about = std::fs::read(self.folder.join(ABOUT)).ok()?;
        let about: About = serde_json::from_slice(&about).ok()?;
        let is_installer = is_plain_name(&about.file_name)
            && about.file_name.to_ascii_lowercase().ends_with(".exe")
            && about.is_admin_rights_required != Value::Bool(true);
        let file = self.folder.join(&about.file_name);
        (is_installer && file.is_file()).then_some(Waiting {
            file,
            sha512: about.sha512,
        })
    }

    async fn kept(&self, wanted: &Wanted) -> Option<CheckedFile> {
        let about = tokio::fs::read(self.folder.join(ABOUT)).await.ok()?;
        let about: About = serde_json::from_slice(&about).ok()?;
        if about.file_name != wanted.name || about.sha512 != wanted.sha512 {
            return None;
        }
        let waiting = Waiting {
            file: self.folder.join(&wanted.name),
            sha512: about.sha512,
        };
        let reading = move || waiting.checked(&AtomicBool::new(false));
        tokio::task::spawn_blocking(reading).await.ok()?
    }

    async fn empty(&self) -> Result<(), Fault> {
        let failed =
            |error: &io::Error| Fault::of_system("Cannot make the folder of updates", error);
        match tokio::fs::remove_dir_all(&self.folder).await {
            Err(error) if !is_not_found(&error) => {
                // A virus scanner or a running installer may hold an old file. The new one gets another name.
                tracing::warn!("[UPDATER] Something stays in the folder of updates: {error}");
            }
            _ => {}
        }
        tokio::fs::create_dir_all(&self.folder)
            .await
            .map_err(|error| failed(&error))
    }

    /// The file to write to, under another name when somebody holds one of an earlier try.
    async fn unfinished(&self, name: &str) -> io::Result<(PathBuf, tokio::fs::File)> {
        let mut path = self.folder.join(format!("temp-{name}"));
        for number in 0..OTHER_NAMES {
            match tokio::fs::File::create(&path).await {
                Ok(file) => return Ok((path, file)),
                Err(error) => {
                    tracing::warn!("[UPDATER] Cannot write a temporary file: {error}");
                    path = self.folder.join(format!("{number}-temp-{name}"));
                }
            }
        }
        let file = tokio::fs::File::create(&path).await?;
        Ok((path, file))
    }

    async fn fetch(&self, net: &dyn Net, wanted: &Wanted) -> Result<CheckedFile, Fault> {
        let failed = |error: &io::Error| Fault::of_system("Cannot keep the update", error);
        let mut answer = net.get(&wanted.url, None).await?;
        if !(200..300).contains(&answer.status) {
            let (url, status) = (&wanted.url, answer.status);
            let message = format!("Cannot download \"{url}\", status {status}: ");
            return Err(Fault::new(message));
        }
        let created = self.unfinished(&wanted.name).await;
        let (unfinished, mut to) = created.map_err(|error| failed(&error))?;
        let mut hash = Sha512::new();
        while let Some(piece) = answer.body.piece().await? {
            hash.update(&piece);
            to.write_all(&piece).await.map_err(|error| failed(&error))?;
        }
        // It tells how the last write ended, and `sync_all` would not.
        to.flush().await.map_err(|error| failed(&error))?;
        // The file has to be on the disk before its name says that it is whole.
        to.sync_all().await.map_err(|error| failed(&error))?;
        drop(to);
        let hash = STANDARD.encode(hash.finalize());
        if hash != wanted.sha512 {
            let expected = &wanted.sha512;
            let message = format!("sha512 checksum mismatch, expected {expected}, got {hash}");
            return Err(Fault::coded("ERR_CHECKSUM_MISMATCH", message));
        }
        let file = self.folder.join(&wanted.name);
        while_busy(|| tokio::fs::rename(unfinished.clone(), file.clone()))
            .await
            .map_err(|error| failed(&error))?;
        let about = About {
            file_name: wanted.name.clone(),
            sha512: wanted.sha512.clone(),
            is_admin_rights_required: false.into(),
        };
        let about = serde_json::to_vec(&about).unwrap_or_default();
        let noted = tokio::fs::write(self.folder.join(ABOUT), about).await;
        noted.map_err(|error| failed(&error))?;
        Ok(CheckedFile(file))
    }
}

/// Tries again while another program holds the file.
async fn while_busy<Trying>(mut work: impl FnMut() -> Trying) -> io::Result<()>
where
    Trying: Future<Output = io::Result<()>>,
{
    let mut tries = 0;
    loop {
        match work().await {
            Err(error) if is_busy(&error) && tries < BUSY_TRIES => tries += 1,
            ended => return ended,
        }
        tokio::time::sleep(BUSY_PAUSE).await;
    }
}

pub(crate) fn is_busy(error: &io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    let of_windows = cfg!(windows) && error.raw_os_error() == Some(SHARING_VIOLATION);
    of_windows || error.kind() == io::ErrorKind::ResourceBusy
}

fn hash_of(file: &Path, stop: &AtomicBool) -> io::Result<String> {
    let mut hash = Sha512::new();
    let mut file = std::fs::File::open(file)?;
    let mut piece = vec![0; PIECE];
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match file.read(&mut piece)? {
            0 => return Ok(STANDARD.encode(hash.finalize())),
            length => hash.update(piece.get(..length).unwrap_or_default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::ready;

    use async_trait::async_trait;
    use url::Url;

    use super::*;
    use crate::net::{Answer, Body, Lost, REFUSED};

    /// Answers with one piece, and puts a folder in the way of what is written next.
    struct InTheWay {
        blocks: Option<PathBuf>,
        piece: Option<Vec<u8>>,
        /// Whether the connection is gone after that piece.
        breaks: bool,
    }

    #[async_trait]
    impl Body for InTheWay {
        async fn piece(&mut self) -> Result<Option<Vec<u8>>, Lost> {
            if let Some(place) = &self.blocks {
                std::fs::create_dir_all(place).unwrap();
            }
            match self.piece.take() {
                None if self.breaks => Err(REFUSED),
                piece => Ok(piece),
            }
        }
    }

    #[derive(Default)]
    struct Server {
        /// Folders that are there before the file is made.
        before: Vec<PathBuf>,
        /// One that comes while the file arrives.
        during: Option<PathBuf>,
        breaks: bool,
    }

    #[async_trait]
    impl Net for Server {
        async fn get(&self, _: &Url, _: Option<&str>) -> Result<Answer, Lost> {
            for place in &self.before {
                std::fs::create_dir_all(place).unwrap();
            }
            let body = InTheWay {
                blocks: self.during.clone(),
                piece: Some(b"new".to_vec()),
                breaks: self.breaks,
            };
            Ok(Answer {
                status: 200,
                body: Box::new(body),
            })
        }
    }

    fn wanted() -> Wanted {
        Wanted {
            name: "new.exe".to_owned(),
            url: Url::parse("http://127.0.0.1:1/new.exe").unwrap(),
            sha512: STANDARD.encode(Sha512::digest(b"new")),
        }
    }

    #[tokio::test]
    async fn a_download_that_cannot_be_kept_is_told() {
        let caches = tempfile::tempdir().unwrap();
        let cache = Cache::new(caches.path(), "app-updater");
        let server = Server {
            during: Some(cache.folder().join(ABOUT)),
            ..Server::default()
        };
        let refused = cache.get(&server, &wanted()).await.unwrap_err();
        let known = "Cannot keep the update: ";
        assert!(refused.message.starts_with(known), "{refused}");

        // Something that is no folder lies in its place.
        std::fs::remove_dir_all(cache.folder()).unwrap();
        std::fs::write(cache.folder(), "").unwrap();
        let refused = cache.get(&server, &wanted()).await.unwrap_err();
        let known = "Cannot make the folder of updates: ";
        assert!(refused.message.starts_with(known), "{refused}");
    }

    #[tokio::test]
    async fn a_connection_that_breaks_off_leaves_nothing() {
        let caches = tempfile::tempdir().unwrap();
        let cache = Cache::new(caches.path(), "app-updater");
        let server = Server {
            breaks: true,
            ..Server::default()
        };
        let refused = cache.get(&server, &wanted()).await.unwrap_err();
        assert_eq!(refused.message, "net::ERR_CONNECTION_REFUSED");
        assert_eq!(std::fs::read_dir(cache.folder()).unwrap().count(), 0);
    }

    /// Such as the file of an earlier try that a virus scanner still reads.
    #[tokio::test]
    async fn a_temporary_file_that_somebody_holds_is_left_alone() {
        let caches = tempfile::tempdir().unwrap();
        let cache = Cache::new(caches.path(), "app-updater");
        let names = ["temp-new.exe", "0-temp-new.exe", "1-temp-new.exe"];
        let mut held = names.map(|name| cache.folder().join(name)).to_vec();
        let server = Server {
            before: held.clone(),
            ..Server::default()
        };
        let got = cache.get(&server, &wanted()).await.unwrap();
        assert_eq!(std::fs::read(got.path()).unwrap(), b"new");
        assert!(held.iter().all(|place| place.is_dir()));
        // It is used again, and a note that nobody can read is as good as none.
        let kept = cache.kept(&wanted()).await;
        assert_eq!(kept, Some(got));
        std::fs::write(cache.folder().join(ABOUT), "{").unwrap();
        assert_eq!(cache.kept(&wanted()).await, None);
        // So is one about another package of the same name.
        let other = r#"{"fileName":"new.exe","sha512":"another"}"#;
        std::fs::write(cache.folder().join(ABOUT), other).unwrap();
        assert_eq!(cache.kept(&wanted()).await, None);

        // It does not look for another name for ever.
        held.push(cache.folder().join("2-temp-new.exe"));
        let server = Server {
            before: held,
            ..Server::default()
        };
        let refused = cache.get(&server, &wanted()).await.unwrap_err();
        let known = "Cannot keep the update: ";
        assert!(refused.message.starts_with(known), "{refused}");
    }

    /// The old files stay then, and the new one arrives beside them.
    #[cfg(windows)]
    #[tokio::test]
    async fn an_old_package_that_somebody_holds_stops_no_download() {
        let caches = tempfile::tempdir().unwrap();
        let cache = Cache::new(caches.path(), "app-updater");
        std::fs::create_dir_all(cache.folder()).unwrap();
        let old = cache.folder().join("old.exe");
        std::fs::write(&old, "old").unwrap();
        let held = {
            use std::os::windows::fs::OpenOptionsExt as _;
            let mut options = std::fs::OpenOptions::new();
            options.read(true).share_mode(0).open(&old).unwrap()
        };
        let server = Server::default();
        let got = cache.get(&server, &wanted()).await.unwrap();
        assert_eq!(std::fs::read(got.path()).unwrap(), b"new");
        drop(held);
        assert!(old.exists());
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_a_file_that_somebody_holds_but_not_for_ever() {
        let mut tries = 0;
        let freed = while_busy(|| {
            tries += 1;
            let is_free = tries >= 4;
            ready(if is_free {
                Ok(())
            } else {
                Err(io::ErrorKind::ResourceBusy.into())
            })
        });
        assert!(freed.await.is_ok());
        assert_eq!(tries, 4);

        let mut tries = 0;
        let held = while_busy(|| {
            tries += 1;
            ready(Err(io::ErrorKind::ResourceBusy.into()))
        });
        assert!(held.await.is_err());
        assert_eq!(tries, BUSY_TRIES + 1);

        let mut tries = 0;
        let refused = while_busy(|| {
            tries += 1;
            ready(Err(io::ErrorKind::NotFound.into()))
        });
        assert!(refused.await.is_err());
        assert_eq!(tries, 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_windows_holds_is_busy() {
        assert!(is_busy(&io::Error::from_raw_os_error(32)));
        assert!(!is_busy(&io::Error::from_raw_os_error(5)));
    }
}
