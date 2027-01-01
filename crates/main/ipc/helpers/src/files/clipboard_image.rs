//! `clipboard-image.ts`: pictures that are copied, and pasted into a terminal.

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_shared_content::board::image_fidelity::{IMAGE_LONG_EDGE_CAP, resize_target};

use crate::app::Failure;

/// `CLIPBOARD_TEMP_MAX_AGE_MS`
pub const CLIPBOARD_TEMP_MAX_AGE_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
/// `CLIPBOARD_TEMP_MAX_FILES`
pub const CLIPBOARD_TEMP_MAX_FILES: usize = 40;

const CLIPBOARD_TEMP_PREFIX: &str = "pasted-image-";
/// The formats that decode on every system. The clipboard may hold others beside them.
const DECODABLE_IMAGE_TYPES: [&str; 2] = ["image/png", "image/jpeg"];

/// `NativeImage`
pub trait Picture {
    fn is_empty(&self) -> bool;

    /// `getSize`: the width and the height.
    fn size(&self) -> (f64, f64);

    /// `resize({ width, height, quality: 'best' })`
    fn resized(&self, width: f64, height: f64) -> Rc<dyn Picture>;

    /// `toPNG`
    fn to_png(&self) -> Vec<u8>;
}

/// One item of the clipboard, in every format it is there in.
pub trait ClipboardEntry {
    /// `types`
    fn types(&self) -> Vec<String>;

    /// `getType`: `None` for what is not a file of its own.
    fn bytes<'a>(
        &'a self,
        content_type: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Vec<u8>>, Failure>>;
}

/// The clipboard of the system.
pub trait Clipboard {
    fn read(&self) -> LocalBoxFuture<'_, Result<Vec<Rc<dyn ClipboardEntry>>, Failure>>;

    /// Puts a picture there.
    fn write_png(&self, png: Vec<u8>) -> LocalBoxFuture<'_, Result<(), Failure>>;

    /// `nativeImage.createFromBuffer`. A format it does not know gives an empty picture.
    fn decode(&self, bytes: &[u8]) -> Rc<dyn Picture>;
}

/// PNG first, then JPEG, then the rest as they come.
fn image_types_in_read_order(types: &[String]) -> Vec<&str> {
    let images = types.iter().map(String::as_str);
    let images: Vec<&str> = images.filter(|name| name.starts_with("image/")).collect();
    let decodable = DECODABLE_IMAGE_TYPES
        .into_iter()
        .filter(|decodable| images.contains(decodable));
    let others = images.iter().copied();
    decodable
        .chain(others.filter(|name| !DECODABLE_IMAGE_TYPES.contains(name)))
        .collect()
}

async fn first_picture(clipboard: &dyn Clipboard) -> Result<Option<Rc<dyn Picture>>, Failure> {
    for entry in clipboard.read().await? {
        let types = entry.types();
        for content_type in image_types_in_read_order(&types) {
            let Some(bytes) = entry.bytes(content_type).await? else {
                continue;
            };
            let picture = clipboard.decode(&bytes);
            if !picture.is_empty() {
                return Ok(Some(picture));
            }
        }
    }
    Ok(None)
}

/// `readClipboardImage`: the first picture that decodes.
pub async fn read_clipboard_image(clipboard: &dyn Clipboard) -> Option<Rc<dyn Picture>> {
    first_picture(clipboard).await.unwrap_or_else(|error| {
        tracing::error!("[clipboard] Failed to read the clipboard image: {error}");
        None
    })
}

/// `writeClipboardImage`
pub async fn write_clipboard_image(clipboard: &dyn Clipboard, picture: &dyn Picture) {
    if picture.is_empty() {
        return;
    }
    if let Err(error) = clipboard.write_png(picture.to_png()).await {
        tracing::error!("[clipboard] Copy Image failed: {error}");
    }
}

/// `capClipboardImage`: a picture no longer than the longest an agent reads in full.
#[must_use]
pub fn cap_clipboard_image(picture: Rc<dyn Picture>) -> Rc<dyn Picture> {
    let (width, height) = picture.size();
    let Some(target) = resize_target(width, height, IMAGE_LONG_EDGE_CAP) else {
        return picture;
    };
    let resized = picture.resized(target.width.get(), target.height.get());
    if resized.is_empty() { picture } else { resized }
}

/// The pictures that were pasted, as files an agent can open.
pub struct PastedImages {
    files: Arc<dyn Files>,
    platform: Platform,
    /// `pastedImageTempDir`
    folder: String,
    count: Cell<u64>,
}

impl PastedImages {
    /// `temp_folder` is `os.tmpdir()`.
    #[must_use]
    pub fn new(files: Arc<dyn Files>, platform: Platform, temp_folder: &str) -> Self {
        Self {
            files,
            platform,
            folder: platform.join(&[temp_folder, "kangentic-clipboard"]),
            count: Cell::new(0),
        }
    }

    /// `pastedImageTempDir`
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// `isPastedImagePath`
    #[must_use]
    pub fn is_pasted_image(&self, path: &str) -> bool {
        let name = self.platform.basename(path);
        let middle = name
            .strip_prefix(CLIPBOARD_TEMP_PREFIX)
            .and_then(|rest| rest.strip_suffix(".png"));
        let is_ours = middle.is_some_and(|middle| {
            !middle.is_empty()
                && middle.chars().all(|character| {
                    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
                })
        });
        let folder = self.platform.resolve(&[&self.folder]);
        is_ours && self.platform.resolve(&[path]) == self.platform.join(&[&folder, name])
    }

    /// `readPastedImage`
    #[must_use]
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.is_pasted_image(path)
            .then(|| self.files.read(path).ok())
            .flatten()
    }

    /// `writePastedImage`: the path of the new file. `now_ms` is `Date.now()`.
    pub fn write(&self, picture: Rc<dyn Picture>, now_ms: f64) -> Option<String> {
        let written = self.files.create_directories(&self.folder).and_then(|()| {
            self.prune(CLIPBOARD_TEMP_MAX_AGE_MS, CLIPBOARD_TEMP_MAX_FILES, now_ms);
            let count = self.count.replace(self.count.get() + 1);
            let name = format!("{CLIPBOARD_TEMP_PREFIX}{now_ms}-{count}.png");
            let path = self.platform.join(&[&self.folder, &name]);
            self.files
                .write(&path, &cap_clipboard_image(picture).to_png())?;
            Ok(path)
        });
        written
            .inspect_err(|error| {
                tracing::error!("[clipboard] Failed to save pasted image: {error}")
            })
            .ok()
    }

    /// `pruneClipboardTempDir`: removes the pictures that are too old, and the oldest of too many. A file that is
    /// in use stays, and the others go.
    pub fn prune(&self, max_age_ms: f64, max_files: usize, now_ms: f64) {
        let Ok(names) = self.files.names_in(&self.folder) else {
            return;
        };
        let ours = names
            .iter()
            .filter(|name| name.starts_with(CLIPBOARD_TEMP_PREFIX));
        let mut pictures: Vec<(String, i128)> = ours
            .filter_map(|name| {
                let path = self.platform.join(&[&self.folder, name]);
                let stat = self.files.stat(&path).ok()?;
                (stat.kind == EntryKind::File).then_some((path, stat.modified_ns))
            })
            .collect();
        pictures.sort_by(|(_, left), (_, right)| right.cmp(left));
        for (index, (path, modified_ns)) in pictures.iter().enumerate() {
            if now_ms - milliseconds(*modified_ns) > max_age_ms || index >= max_files {
                // It is tried again at the next paste.
                let _ = self.files.remove_file(path);
            }
        }
    }
}

/// `mtimeMs`
#[expect(
    clippy::cast_precision_loss,
    reason = "a double holds this moment to less than a microsecond"
)]
fn milliseconds(nanoseconds: i128) -> f64 {
    nanoseconds as f64 / 1e6
}

impl fmt::Debug for PastedImages {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PastedImages")
            .field("folder", &self.folder)
            .finish_non_exhaustive()
    }
}
