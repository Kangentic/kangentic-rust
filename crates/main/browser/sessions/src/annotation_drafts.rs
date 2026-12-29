//! The notes a user draws on a page, saved as they change, so a restart in a long review loses nothing.
//!
//! `<project>/.kangentic/browser-annotations/<owner>/` holds `draft.json` and one `capture-<id>.png` for each
//! view an annotation keeps. Everything on one owner's folder runs in the order it was asked for: a discard
//! never lands inside a save, and a save sent before it never brings the folder back.

use std::collections::{HashMap, HashSet};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use kangentic_shared_domain::js;
use kangentic_shared_domain::missing_file::is_not_found;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::sync::lock;

const DRAFT_FILE: &str = "draft.json";
const CAPTURE_PREFIX: &str = "capture-";
const CAPTURE_SUFFIX: &str = ".png";
const TEMPORARY_SUFFIX: &str = ".tmp";
const PNG_SIGNATURE: [u8; 8] = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

/// A capture newer than this stays. The window names one in its draft only after the save of it answered, so
/// a draft on its way does not name it yet.
pub const CAPTURE_PRUNE_GRACE: Duration = Duration::from_secs(60);

/// A pane may send one last save as it closes. One that comes this soon after its session ended is dropped.
pub const RETIRED_OWNER: Duration = Duration::from_secs(5);

/// The largest capture, in base64 characters.
pub const MAX_CAPTURE_BASE64_LENGTH: usize = 64 * 1024 * 1024;

const BUSY_TRIES: u32 = 5;
const BUSY_DELAY: Duration = Duration::from_millis(40);

#[derive(Debug, thiserror::Error)]
pub enum AnnotationError {
    #[error("Annotation draft received a malformed task id")]
    MalformedOwner,
    #[error("Annotation capture id is malformed")]
    MalformedCaptureId,
    #[error("Annotation draft is malformed")]
    MalformedDraft,
    #[error("Annotation capture is empty")]
    EmptyCapture,
    #[error("Annotation capture is too large")]
    CaptureTooLarge,
    #[error("Annotation capture is not a PNG")]
    NotAPng,
    #[error("Annotation draft was discarded")]
    Discarded,
    #[error("The app is closing")]
    Closing,
    #[error(transparent)]
    Disk(#[from] io::Error),
}

/// The disk, as the drafts use it.
pub trait DraftDisk: Send + Sync {
    fn read(&self, file: &Path) -> io::Result<Vec<u8>>;
    /// Makes the folder too.
    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn remove_file(&self, file: &Path) -> io::Result<()>;
    /// Removes it with everything in it.
    fn remove_folder(&self, folder: &Path) -> io::Result<()>;
    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>>;
    fn modified(&self, file: &Path) -> io::Result<SystemTime>;
}

/// The computer's own disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalDisk;

impl DraftDisk for LocalDisk {
    fn read(&self, file: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(file)
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(file, bytes)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }

    fn remove_file(&self, file: &Path) -> io::Result<()> {
        std::fs::remove_file(file)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        std::fs::remove_dir_all(folder)
    }

    fn names_in(&self, folder: &Path) -> io::Result<Vec<String>> {
        std::fs::read_dir(folder)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    fn modified(&self, file: &Path) -> io::Result<SystemTime> {
        std::fs::metadata(file)?.modified()
    }
}

/// The folder name for an owner. A Command Terminal's key has colons, which Windows takes in no name. One that
/// could leave the folder is refused.
///
/// # Errors
/// When the key is not one.
pub fn annotation_owner_segment(owner: &str) -> Result<String, AnnotationError> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"_.:-".contains(&byte);
    if owner.is_empty() || owner.len() > 200 || !owner.bytes().all(is_plain) || owner.contains("..")
    {
        return Err(AnnotationError::MalformedOwner);
    }
    Ok(owner.replace(':', "-"))
}

#[must_use]
pub fn is_annotation_capture_id(id: &str) -> bool {
    id.len() == 16
        && id
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// # Errors
/// When the owner's key is not one.
pub fn annotation_draft_folder(project: &Path, owner: &str) -> Result<PathBuf, AnnotationError> {
    let segment = annotation_owner_segment(owner)?;
    Ok(project
        .join(".kangentic")
        .join("browser-annotations")
        .join(segment))
}

/// # Errors
/// When the owner's key or the capture's id is not one.
pub fn annotation_capture_path(
    project: &Path,
    owner: &str,
    id: &str,
) -> Result<PathBuf, AnnotationError> {
    if !is_annotation_capture_id(id) {
        return Err(AnnotationError::MalformedCaptureId);
    }
    Ok(annotation_draft_folder(project, owner)?
        .join(format!("{CAPTURE_PREFIX}{id}{CAPTURE_SUFFIX}")))
}

fn are_numbers(value: &Value, members: &[&str]) -> bool {
    members.iter().all(|member| value[*member].is_number())
}

fn is_stroke(value: &Value) -> bool {
    value.as_array().is_some_and(|points| {
        points
            .iter()
            .all(|point| point.is_object() && are_numbers(point, &["x", "y"]))
    })
}

/// Every member the pane and the message to the agent read.
fn is_picked_element(value: &Value) -> bool {
    value["selector"].is_string()
        && value["tagName"].is_string()
        && value["classes"].is_array()
        && value["ancestors"].is_array()
        && value["computedStyles"].is_object()
        && value["outerHTML"].is_string()
        && value["rect"].is_object()
        && are_numbers(&value["rect"], &["x", "y", "width", "height"])
}

/// One thing on the page an annotation points at.
#[must_use]
pub fn is_annotation_item(value: &Value) -> bool {
    value["id"].is_string()
        && match value["kind"].as_str() {
            Some("element") => is_picked_element(&value["element"]),
            Some("drawing") => value["strokes"]
                .as_array()
                .is_some_and(|strokes| strokes.iter().all(is_stroke)),
            _ => false,
        }
}

fn is_annotation(value: &Value) -> bool {
    let has_capture_or_none = match value.get("captureId") {
        Some(Value::Null) => true,
        Some(Value::String(id)) => is_annotation_capture_id(id),
        _ => false,
    };
    ["id", "note", "url"]
        .iter()
        .all(|member| value[*member].is_string())
        && value["items"]
            .as_array()
            .is_some_and(|items| items.iter().all(is_annotation_item))
        && has_capture_or_none
}

/// A draft from a file or a window, with only the annotations the pane can draw. Members nobody knows stay on
/// them. `None` when nothing of it is a draft.
#[must_use]
pub fn normalize_annotation_draft(value: &Value) -> Option<Value> {
    if value["version"].as_f64() != Some(1.0) {
        return None;
    }
    let annotations: Vec<&Value> = value["annotations"]
        .as_array()?
        .iter()
        .filter(|annotation| is_annotation(annotation))
        .collect();
    if annotations.is_empty() {
        return None;
    }
    let active = value["activeId"].as_str().filter(|active| {
        annotations
            .iter()
            .any(|annotation| annotation["id"] == *active)
    });
    Some(json!({"version": 1, "annotations": annotations, "activeId": active}))
}

/// Writes U+FFFD for each half of a UTF-16 pair that stands alone in an escape. The original cuts a page's HTML
/// after 800 units, which can split an emoji, and `JSON.parse` takes the half that is left.
fn without_lone_halves(json: &str) -> String {
    let unit = |at: usize| {
        let digits = json.get(at..)?.strip_prefix("\\u")?.get(..4)?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut fixed = String::with_capacity(json.len());
    let mut rest = json;
    while let Some(slash) = rest.find('\\') {
        let at = json.len() - rest.len() + slash;
        fixed.push_str(&rest[..slash]);
        let taken = match (unit(at), unit(at + 6)) {
            (Some(0xD800..=0xDBFF), Some(0xDC00..=0xDFFF)) => 12,
            (Some(0xD800..=0xDFFF), _) => {
                fixed.push('\u{FFFD}');
                rest = &json[at + 6..];
                continue;
            }
            // The backslash and what it escapes, so that the second of two begins no escape.
            _ => 1 + json[at + 1..].chars().next().map_or(0, char::len_utf8),
        };
        fixed.push_str(&json[at..at + taken]);
        rest = &json[at + taken..];
    }
    fixed.push_str(rest);
    fixed
}

/// `None` for text that is no draft.
#[must_use]
pub fn parse_annotation_draft(text: &str) -> Option<Value> {
    let value =
        serde_json::from_str(text).or_else(|_| serde_json::from_str(&without_lone_halves(text)));
    normalize_annotation_draft(&value.ok()?)
}

/// Node's `Buffer.from(text, 'base64')`: it takes both alphabets, skips what is in neither, and stops at `=`.
fn decode_base64(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0_u32, 0_u32);
    for byte in text.bytes().take_while(|byte| *byte != b'=') {
        let sextet = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        held = (held << 6 | u32::from(sextet)) & 0xFFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits & 0xFF) as u8);
        }
    }
    bytes
}

/// Another program has the file open, or a scanner reads it.
fn is_held(error: &io::Error) -> bool {
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    matches!(
        error.kind(),
        ErrorKind::PermissionDenied | ErrorKind::ResourceBusy
    ) || (cfg!(windows)
        && matches!(
            error.raw_os_error(),
            Some(SHARING_VIOLATION | LOCK_VIOLATION)
        ))
}

fn again_while_held<Output>(
    tries: u32,
    delay: Duration,
    is_passing: fn(&io::Error) -> bool,
    mut operation: impl FnMut() -> io::Result<Output>,
) -> io::Result<Output> {
    let mut attempt = 1;
    loop {
        match operation() {
            Err(error) if is_passing(&error) && attempt < tries => {
                thread::sleep(delay * attempt);
                attempt += 1;
            }
            outcome => return outcome,
        }
    }
}

/// 16 characters nobody guesses.
fn random_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[16..].to_owned()
}

fn write_in_one_step(disk: &dyn DraftDisk, file: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = file.as_os_str().to_owned();
    temporary.push(format!(".{}{TEMPORARY_SUFFIX}", &random_id()[8..]));
    let temporary = PathBuf::from(temporary);
    let written = disk.write(&temporary, bytes).and_then(|()| {
        again_while_held(BUSY_TRIES, BUSY_DELAY, is_held, || {
            disk.rename(&temporary, file)
        })
    });
    if written.is_err() {
        // The first failure is the one to report. A leftover goes with a later save.
        let _ = disk.remove_file(&temporary);
    }
    written
}

/// Deletes the captures no annotation names any more, and what a failed write left.
fn prune(disk: &dyn DraftDisk, folder: &Path, kept: &HashSet<&str>, now: SystemTime) {
    let Ok(names) = disk.names_in(folder) else {
        return;
    };
    for name in names {
        let capture = name
            .strip_prefix(CAPTURE_PREFIX)
            .and_then(|name| name.strip_suffix(CAPTURE_SUFFIX));
        let is_unwanted = match capture {
            Some(id) => !kept.contains(id),
            None => name.ends_with(TEMPORARY_SUFFIX),
        };
        if !is_unwanted {
            continue;
        }
        let file = folder.join(&name);
        let is_old = disk.modified(&file).is_ok_and(|modified| {
            now.duration_since(modified)
                .is_ok_and(|age| age >= CAPTURE_PRUNE_GRACE)
        });
        if is_old {
            // A file that stays costs its space until the next save.
            let _ = again_while_held(4, Duration::from_millis(50), is_held, || {
                disk.remove_file(&file)
            });
        }
    }
}

type Work<Output> = Box<dyn FnOnce(&dyn DraftDisk) -> Output + Send>;

/// Ends when the operation it stands for is done.
type Turn = oneshot::Receiver<()>;

pub struct AnnotationDrafts {
    disk: Arc<dyn DraftDisk>,
    runtime: Handle,
    /// The last operation asked for on each folder.
    last: Arc<Mutex<HashMap<PathBuf, (u64, Turn)>>>,
    count: Mutex<u64>,
    retired: Arc<Mutex<HashMap<PathBuf, Instant>>>,
}

impl AnnotationDrafts {
    #[must_use]
    pub fn new(disk: Arc<dyn DraftDisk>, runtime: Handle) -> Self {
        Self {
            disk,
            runtime,
            last: Arc::default(),
            count: Mutex::default(),
            retired: Arc::default(),
        }
    }

    /// Takes its place in the folder's order now, not when the answer is first waited for. The work runs even
    /// when nobody waits.
    fn in_order<Output: Send + 'static>(
        &self,
        folder: &Path,
        work: Work<Output>,
    ) -> impl Future<Output = Result<Output, AnnotationError>> + Send + 'static + use<Output> {
        let (done, turn) = oneshot::channel::<()>();
        let number = {
            let mut count = lock(&self.count);
            *count += 1;
            *count
        };
        let before = lock(&self.last).insert(folder.to_owned(), (number, turn));
        let (disk, last, folder) = (
            Arc::clone(&self.disk),
            Arc::clone(&self.last),
            folder.to_owned(),
        );
        let running = self.runtime.spawn(async move {
            if let Some((_, before)) = before {
                // It ends with an error, because nothing is ever sent.
                let _ = before.await;
            }
            let output = tokio::task::spawn_blocking(move || work(&*disk)).await;
            let mut last = lock(&last);
            if last
                .get(&folder)
                .is_some_and(|(newest, _)| *newest == number)
            {
                last.remove(&folder);
            }
            drop(done);
            output
        });
        async move {
            running
                .await
                .and_then(|output| output)
                .map_err(|_| AnnotationError::Closing)
        }
    }

    fn retired_check(&self, folder: &Path) -> impl FnOnce() -> bool + Send + 'static {
        let (retired, folder) = (Arc::clone(&self.retired), folder.to_owned());
        move || {
            let mut retired = lock(&retired);
            let is_retired = retired
                .get(&folder)
                .is_some_and(|since| since.elapsed() < RETIRED_OWNER);
            if !is_retired {
                retired.remove(&folder);
            }
            is_retired
        }
    }

    /// # Errors
    /// When the owner's key is not one. A draft that cannot be read is no draft.
    pub fn load(
        &self,
        project: &Path,
        owner: &str,
    ) -> Result<
        impl Future<Output = Result<Option<Value>, AnnotationError>> + Send + 'static + use<>,
        AnnotationError,
    > {
        let folder = annotation_draft_folder(project, owner)?;
        let file = folder.join(DRAFT_FILE);
        Ok(self.in_order(
            &folder,
            Box::new(move |disk| {
                match again_while_held(BUSY_TRIES, BUSY_DELAY, is_held, || disk.read(&file)) {
                    Ok(bytes) => parse_annotation_draft(&String::from_utf8_lossy(&bytes)),
                    Err(error) => {
                        if !is_not_found(&error) {
                            tracing::warn!(kind = ?error.kind(), "[browser] Could not read annotation draft");
                        }
                        None
                    }
                }
            }),
        ))
    }

    /// Replaces the draft, then deletes the captures it no longer names.
    ///
    /// # Errors
    /// At once when the owner's key or the draft is malformed. Later when it cannot be written.
    pub fn save(
        &self,
        project: &Path,
        owner: &str,
        draft: &Value,
    ) -> Result<
        impl Future<Output = Result<(), AnnotationError>> + Send + 'static + use<>,
        AnnotationError,
    > {
        let draft = normalize_annotation_draft(draft).ok_or(AnnotationError::MalformedDraft)?;
        let folder = annotation_draft_folder(project, owner)?;
        let is_retired = self.retired_check(&folder);
        let saving = self.in_order(
            &folder.clone(),
            Box::new(move |disk| {
                if is_retired() {
                    return Ok(());
                }
                write_in_one_step(
                    disk,
                    &folder.join(DRAFT_FILE),
                    js::stringify(&draft).as_bytes(),
                )?;
                let kept = draft["annotations"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|annotation| annotation["captureId"].as_str())
                    .collect();
                prune(disk, &folder, &kept, SystemTime::now());
                Ok(())
            }),
        );
        Ok(async move { saving.await? })
    }

    /// Saves one picture of the page and answers its id.
    ///
    /// # Errors
    /// At once when it is no picture. Later when the draft was discarded, or it cannot be written.
    pub fn save_capture(
        &self,
        project: &Path,
        owner: &str,
        png_base64: &str,
    ) -> Result<
        impl Future<Output = Result<String, AnnotationError>> + Send + 'static + use<>,
        AnnotationError,
    > {
        if png_base64.is_empty() {
            return Err(AnnotationError::EmptyCapture);
        }
        if js::length(png_base64) > MAX_CAPTURE_BASE64_LENGTH {
            return Err(AnnotationError::CaptureTooLarge);
        }
        let bytes = decode_base64(png_base64);
        if !bytes.starts_with(&PNG_SIGNATURE) {
            return Err(AnnotationError::NotAPng);
        }
        let folder = annotation_draft_folder(project, owner)?;
        let is_retired = self.retired_check(&folder);
        let id = random_id();
        let file = annotation_capture_path(project, owner, &id)?;
        let saving = self.in_order(
            &folder,
            Box::new(move |disk| {
                if is_retired() {
                    return Err(AnnotationError::Discarded);
                }
                write_in_one_step(disk, &file, &bytes)?;
                Ok(id)
            }),
        );
        Ok(async move { saving.await? })
    }

    /// `retire` is for a session that ended: the save its pane may still send is dropped. A user who clears
    /// their notes goes on annotating.
    ///
    /// # Errors
    /// At once when the owner's key is not one. Later when the folder cannot be deleted.
    pub fn discard(
        &self,
        project: &Path,
        owner: &str,
        retire: bool,
    ) -> Result<
        impl Future<Output = Result<(), AnnotationError>> + Send + 'static + use<>,
        AnnotationError,
    > {
        let folder = annotation_draft_folder(project, owner)?;
        if retire {
            lock(&self.retired).insert(folder.clone(), Instant::now());
        }
        let discarding = self.in_order(
            &folder.clone(),
            Box::new(move |disk| {
                let is_passing = |error: &io::Error| {
                    is_held(error) || error.kind() == ErrorKind::DirectoryNotEmpty
                };
                let removed = again_while_held(11, Duration::from_millis(100), is_passing, || {
                    disk.remove_folder(&folder)
                });
                match removed {
                    Err(error) if !is_not_found(&error) => Err(error.into()),
                    _ => Ok(()),
                }
            }),
        );
        Ok(async move { discarding.await? })
    }
}
