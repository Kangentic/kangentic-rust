//! `src/main/notifications/custom-sound.ts`: a sound file of the user's own, copied into the app's data folder.
//!
//! Everything here blocks on the disk, but for the wait for the user in [`CustomSounds::pick`].

use std::io;
use std::path::PathBuf;

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_app_config::disk::{DiskError, Syscall};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_domain::notifications::{CUSTOM_SOUND_EXTENSIONS, CUSTOM_SOUND_MAX_BYTES};
use kangentic_shared_types::{CustomSoundPick, NotificationEventKey, OrUnknown};

/// Why a sound was not read or taken.
#[derive(Debug, thiserror::Error)]
pub enum CustomSoundError {
    /// The key names a file, so only an event's own is taken.
    #[error("Unknown notification event")]
    UnknownEvent,
    #[error(transparent)]
    Read(#[from] io::Error),
}

/// What the dialog that asks for a file shows. One file can be chosen, and no folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundDialog {
    pub filter_name: String,
    pub extensions: [&'static str; 4],
}

/// The error's text as Node writes it, which the user sees. `call` is Node's name for what was asked of the disk, with
/// its paths.
fn node_message(source: io::Error, call: &str) -> String {
    let error = DiskError {
        syscall: Syscall::Write,
        path: PathBuf::new(),
        target: None,
        source,
    };
    let text = error.to_string();
    let reason = text.strip_suffix("write").unwrap_or(&text);
    format!("{reason}{call}")
}

fn known(event: &OrUnknown<NotificationEventKey>) -> Result<NotificationEventKey, CustomSoundError> {
    event.known().ok_or(CustomSoundError::UnknownEvent)
}

/// The folder of the user's sounds.
#[derive(Clone, Copy)]
pub struct CustomSounds<'a> {
    pub files: &'a dyn Files,
    pub platform: Platform,
    /// The app's data folder.
    pub config_directory: &'a str,
}

impl CustomSounds<'_> {
    fn folder(&self) -> String {
        self.platform
            .join(&[self.config_directory, "notification-sounds"])
    }

    fn path(&self, event: NotificationEventKey, extension: &str) -> String {
        let name = format!("{}.{extension}", event.as_str());
        self.platform.join(&[&self.folder(), &name])
    }

    /// `rm(path, { force: true })`
    fn remove(&self, path: &str) -> Result<(), String> {
        match self.files.remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(node_message(error, &format!("unlink '{path}'")))
            }
            _ => Ok(()),
        }
    }

    /// `importCustomSound(eventKey, sourcePath)`: the event's own copy of the file, in place of an earlier one.
    ///
    /// # Errors
    /// For a key that is no event.
    pub fn import(
        &self,
        event: &OrUnknown<NotificationEventKey>,
        source_path: &str,
    ) -> Result<CustomSoundPick, CustomSoundError> {
        let event = known(event)?;
        let extension = self.platform.extname(source_path).to_lowercase();
        let extension = extension.strip_prefix('.').unwrap_or_default();
        let refused = |reason| CustomSoundPick::Refused { reason };
        let file_name = self.platform.basename(source_path).to_owned();
        let not_a_sound = |file_name: &str| {
            let reason = t!(
                "{fileName} is not a wav, mp3, ogg or m4a file",
                fileName = file_name
            );
            Ok(refused(reason))
        };
        if !CUSTOM_SOUND_EXTENSIONS.contains(&extension) {
            return not_a_sound(&file_name);
        }
        let target_path = self.path(event, extension);
        // A copy that breaks off leaves the earlier sound whole.
        let staged_path = format!("{target_path}.importing");
        let fail = |message| {
            let _ = self.files.remove_file(&staged_path);
            Ok(refused(message))
        };
        let stat = match self.files.stat(source_path) {
            Ok(stat) => stat,
            Err(error) => return fail(node_message(error, &format!("stat '{source_path}'"))),
        };
        if stat.kind != EntryKind::File {
            return not_a_sound(&file_name);
        }
        if stat.size > CUSTOM_SOUND_MAX_BYTES {
            #[expect(clippy::cast_precision_loss, reason = "it is shown with one decimal")]
            let megabytes = js::to_fixed(stat.size as f64 / (1024.0 * 1024.0), 1);
            let reason = t!(
                "{fileName} is {megabytes} MB, over the 2 MB limit",
                fileName = &file_name,
                megabytes = megabytes
            );
            return Ok(refused(reason));
        }
        match self.replace(event, extension, source_path, (&staged_path, &target_path)) {
            Ok(()) => Ok(CustomSoundPick::Picked { file_name }),
            Err(message) => fail(message),
        }
    }

    fn replace(
        &self,
        event: NotificationEventKey,
        extension: &str,
        source: &str,
        (staged, target): (&str, &str),
    ) -> Result<(), String> {
        let folder = self.folder();
        self.files
            .create_directories(&folder)
            .map_err(|error| node_message(error, &format!("mkdir '{folder}'")))?;
        self.files
            .copy(source, staged)
            .map_err(|error| node_message(error, &format!("copyfile '{source}' -> '{staged}'")))?;
        self.files
            .rename(staged, target)
            .map_err(|error| node_message(error, &format!("rename '{staged}' -> '{target}'")))?;
        let others = CUSTOM_SOUND_EXTENSIONS
            .into_iter()
            .filter(|other| *other != extension);
        let removed: Vec<_> = others
            .map(|other| self.remove(&self.path(event, other)))
            .collect();
        removed.into_iter().collect()
    }

    /// `pickCustomSound(window, eventKey)`. `ask` shows the dialog over the window, and answers the file the user chose.
    ///
    /// # Errors
    /// For a key that is no event, before the dialog opens.
    pub async fn pick(
        &self,
        event: &OrUnknown<NotificationEventKey>,
        ask: impl AsyncFnOnce(SoundDialog) -> Option<String>,
    ) -> Result<CustomSoundPick, CustomSoundError> {
        known(event)?;
        let dialog = SoundDialog {
            filter_name: t!("Sound files"),
            extensions: CUSTOM_SOUND_EXTENSIONS,
        };
        match ask(dialog).await.filter(|path| !path.is_empty()) {
            Some(source_path) => self.import(event, &source_path),
            None => Ok(CustomSoundPick::Cancelled),
        }
    }

    /// `readCustomSound(eventKey)`. `None` when the event has no sound of its own.
    ///
    /// # Errors
    /// For a key that is no event, and when a file that is there cannot be read.
    pub fn read(&self, event: &OrUnknown<NotificationEventKey>) -> Result<Option<Vec<u8>>, CustomSoundError> {
        let event = known(event)?;
        for extension in CUSTOM_SOUND_EXTENSIONS {
            match self.files.read(&self.path(event, extension)) {
                Ok(bytes) => return Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }
}
