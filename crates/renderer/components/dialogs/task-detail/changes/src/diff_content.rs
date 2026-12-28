//! Both sides of a changed file, as text and as pictures: `diff-content.ts`.
//!
//! [`DiffContent`] and its parts are types of `ui-stores-board`, because its windows hold them.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, join, try_join};
use indexmap::IndexMap;
use js_sys::Promise;
use kangentic_artifact_viewer::bridge::messages::git;
use kangentic_core_link::Request;
use kangentic_diff_editor::page::Side;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::git::{ImageKind, image_kind_for_path, image_mime_type_for_path};
use kangentic_shared_domain::js;
use kangentic_shared_domain::pop_out::{
    CHANGES_FILE_SEED_MAX_CHARS, PopOutChangesFileSeed, changes_file_seed_for,
};
use kangentic_shared_types::{
    GitDiffStatus, GitFileContentInput, GitFileContentResult, GitFileImageInput,
    GitFileImageInputKnownFingerprints, GitImageSide, Number,
};
use kangentic_ui_hooks::read_as_data_url::read_as_data_url;
use kangentic_ui_kit::link::Core;
use kangentic_ui_pop_out::app::DiffContentScope;
use kangentic_ui_stores::Shared;
use kangentic_ui_stores_board::open::{DiffContent, DiffImageContent, DiffImageSide};
use kangentic_ui_stores_board::screen::caught;
use serde_json::{Value, json};
use wasm_bindgen::JsValue;
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlImageElement;

/// Finds out how large a picture is. The browser does it, by reading the picture.
pub trait ImageDecoder {
    /// `loadImage`: the width and the height, or nothing for what is no picture.
    fn size_of(&self, data_url: &str) -> LocalBoxFuture<'static, Option<(u32, u32)>>;
}

/// `loadImage`: a picture that the browser has read.
///
/// # Errors
/// When it is no picture.
pub async fn load_image(data_url: &str) -> Result<HtmlImageElement, JsValue> {
    let image = HtmlImageElement::new()?;
    let read = Promise::new(&mut |resolve, reject| {
        image.set_onload(Some(&resolve));
        image.set_onerror(Some(&reject));
        image.set_src(data_url);
    });
    JsFuture::from(read).await?;
    Ok(image)
}

/// The browser this page runs in.
#[derive(Debug, Clone, Copy, Default)]
pub struct BrowserImages;

impl ImageDecoder for BrowserImages {
    fn size_of(&self, data_url: &str) -> LocalBoxFuture<'static, Option<(u32, u32)>> {
        let data_url = data_url.to_owned();
        async move {
            let image = load_image(&data_url).await.ok()?;
            Some((image.natural_width(), image.natural_height()))
        }
        .boxed_local()
    }
}

/// What a read of a file's sides needs.
#[derive(Clone)]
pub struct DiffReads {
    pub core: Core,
    pub images: Rc<dyn ImageDecoder>,
}

impl DiffReads {
    async fn ask<Message: Request>(
        &self,
        message: Message,
    ) -> Result<Message::Answer, CaughtError> {
        self.core.request(&message).await.map_err(caught)
    }
}

/// Names a scope, so that what was read for one is not shown for another.
#[must_use]
pub fn diff_scope_key(scope: &DiffContentScope) -> String {
    json!([
        scope.worktree_path,
        scope.project_path,
        scope.base_branch,
        scope.commit_oid,
        scope.range.as_ref().map(|range| [&range.base, &range.head]),
        scope.scope,
    ])
    .to_string()
}

fn image_input(
    scope: &DiffContentScope,
    file_path: &str,
    status: GitDiffStatus,
    old_path: Option<String>,
) -> GitFileImageInput {
    GitFileImageInput {
        worktree_path: scope.worktree_path.clone(),
        project_path: scope.project_path.clone(),
        base_branch: scope.base_branch.clone(),
        file_path: file_path.to_owned(),
        status,
        old_path,
        scope: scope.scope.map(Into::into),
        commit_oid: scope.commit_oid.clone(),
        range: scope.range.clone(),
        known_fingerprints: None,
    }
}

/// A picture a document names, as it was on one side.
///
/// # Errors
/// When the core could not read it.
pub async fn fetch_document_image(
    reads: &DiffReads,
    scope: &DiffContentScope,
    file_path: &str,
    side: Side,
) -> Result<Option<String>, CaughtError> {
    let Some(mime_type) = image_mime_type_for_path(file_path) else {
        return Ok(None);
    };
    let status = match side {
        Side::Original => GitDiffStatus::D,
        Side::Modified => GitDiffStatus::A,
    };
    let input = image_input(scope, file_path, status, None);
    let result = reads.ask(git::FileImage { input }).await?;
    let read = match side {
        Side::Original => result.original,
        Side::Modified => result.modified,
    };
    Ok(match read {
        Some(GitImageSide::Bytes { bytes, .. }) => Some(read_as_data_url(&bytes.0, mime_type)),
        _ => None,
    })
}

/// What a window of its own is given to draw at once. Nothing for a picture and for a long text.
#[must_use]
pub fn changes_file_seed_from(
    file_path: &str,
    content: &DiffContent,
) -> Option<PopOutChangesFileSeed> {
    if content.image.is_some() {
        return None;
    }
    let GitFileContentResult {
        original,
        modified,
        language,
    } = &content.text;
    if js::length(original) + js::length(modified) > CHANGES_FILE_SEED_MAX_CHARS {
        return None;
    }
    Some(PopOutChangesFileSeed {
        file_path: file_path.to_owned(),
        original: original.clone(),
        modified: modified.clone(),
        language: language.clone(),
    })
}

/// What a window got to draw at once, when it is this file's.
#[must_use]
pub fn diff_content_from_seed(seed: &Value, file_path: &str) -> Option<DiffContent> {
    let seed = changes_file_seed_for(seed, file_path)?;
    Some(DiffContent {
        text: GitFileContentResult {
            original: seed.original,
            modified: seed.modified,
            language: seed.language,
        },
        image: None,
    })
}

/// `EMPTY_DIFF_TEXT`
#[must_use]
pub fn empty_diff_text() -> GitFileContentResult {
    GitFileContentResult {
        original: String::new(),
        modified: String::new(),
        language: "plaintext".to_owned(),
    }
}

/// `EMPTY_DIFF_CONTENT`
#[must_use]
pub fn empty_diff_content() -> DiffContent {
    DiffContent {
        text: empty_diff_text(),
        image: None,
    }
}

/// `IMAGE_CACHE_BUDGET_BYTES`
const IMAGE_CACHE_BUDGET: usize = 64 * 1024 * 1024;

/// Reads both sides of a file. `previous` is what is shown of it now: a side that is still the same stays the same
/// [`Shared`].
///
/// # Errors
/// When the core could not read the file. The picture of an SVG that cannot be read is left out instead.
pub async fn fetch_diff_content(
    reads: &DiffReads,
    input: GitFileContentInput,
    binary: bool,
    previous: Option<&DiffContent>,
) -> Result<DiffContent, CaughtError> {
    let image_kind = image_kind_for_path(&input.file_path);
    let previous_image = previous.and_then(|content| content.image.as_ref());
    match image_kind {
        None if binary => Ok(empty_diff_content()),
        None => Ok(DiffContent {
            text: reads.ask(git::FileContent { input }).await?,
            image: None,
        }),
        Some(ImageKind::Raster) => Ok(DiffContent {
            text: empty_diff_text(),
            image: Some(fetch_image_sides(reads, &input, previous_image).await?),
        }),
        Some(ImageKind::Svg) => {
            let text = reads.ask(git::FileContent {
                input: input.clone(),
            });
            let image = async { Ok(fetch_image_sides(reads, &input, previous_image).await.ok()) };
            let (text, image) = try_join(text, image).await?;
            Ok(DiffContent { text, image })
        }
    }
}

async fn fetch_image_sides(
    reads: &DiffReads,
    input: &GitFileContentInput,
    previous: Option<&DiffImageContent>,
) -> Result<DiffImageContent, CaughtError> {
    let known = previous
        .map(|image| image.fingerprints.clone())
        .unwrap_or_default();
    let message = git::FileImage {
        input: GitFileImageInput {
            worktree_path: input.worktree_path.clone(),
            project_path: input.project_path.clone(),
            base_branch: input.base_branch.clone(),
            file_path: input.file_path.clone(),
            status: input.status,
            old_path: input.old_path.clone(),
            scope: input.scope.clone(),
            commit_oid: input.commit_oid.clone(),
            range: input.range.clone(),
            known_fingerprints: Some(known.clone()),
        },
    };
    let result = reads.ask(message).await?;
    let mime_type =
        image_mime_type_for_path(&input.file_path).unwrap_or("application/octet-stream");
    let before = |side: fn(&DiffImageContent) -> &Option<Shared<DiffImageSide>>| {
        previous.and_then(|image| side(image).clone())
    };
    let (original, modified) = join(
        prepare_image_side(
            reads,
            result.original,
            before(|image| &image.original),
            known.original,
            mime_type,
        ),
        prepare_image_side(
            reads,
            result.modified,
            before(|image| &image.modified),
            known.modified,
            mime_type,
        ),
    )
    .await;
    Ok(DiffImageContent {
        original: original.0,
        modified: modified.0,
        fingerprints: GitFileImageInputKnownFingerprints {
            original: original.1,
            modified: modified.1,
        },
    })
}

/// A side, and what it was when it was read.
type PreparedSide = (Option<Shared<DiffImageSide>>, Option<String>);

async fn prepare_image_side(
    reads: &DiffReads,
    side: Option<GitImageSide>,
    previous: Option<Shared<DiffImageSide>>,
    previous_fingerprint: Option<String>,
    mime_type: &str,
) -> PreparedSide {
    let unreadable = || (Some(Shared::new(DiffImageSide::Unreadable)), None);
    match side {
        None => (None, None),
        Some(GitImageSide::Unreadable) => unreadable(),
        Some(GitImageSide::Unchanged { fingerprint }) => match previous {
            Some(previous)
                if *previous != DiffImageSide::Unreadable
                    && previous_fingerprint.as_ref() == Some(&fingerprint) =>
            {
                (Some(previous), Some(fingerprint))
            }
            _ => unreadable(),
        },
        Some(GitImageSide::TooLarge { size, fingerprint }) => (
            Some(Shared::new(DiffImageSide::TooLarge { size })),
            Some(fingerprint),
        ),
        Some(GitImageSide::LfsPointer { size, fingerprint }) => (
            Some(Shared::new(DiffImageSide::LfsPointer { size })),
            Some(fingerprint),
        ),
        Some(GitImageSide::Bytes {
            size,
            bytes,
            fingerprint,
        }) => {
            let data_url = read_as_data_url(&bytes.0, mime_type);
            let is_same = |side: &DiffImageSide| matches!(side, DiffImageSide::Image { data_url: held, .. } if *held == data_url);
            let side = match previous.filter(|side| is_same(side)) {
                Some(previous) => previous,
                None => Shared::new(decode_side(reads, data_url, size).await),
            };
            (Some(side), Some(fingerprint))
        }
    }
}

async fn decode_side(reads: &DiffReads, data_url: String, size: Number) -> DiffImageSide {
    match reads.images.size_of(&data_url).await {
        Some((width, height)) if width > 0 && height > 0 => DiffImageSide::Image {
            size,
            data_url,
            width: width.into(),
            height: height.into(),
        },
        _ => DiffImageSide::Undecodable { size },
    }
}

fn is_same_image_side(first: Option<&DiffImageSide>, second: Option<&DiffImageSide>) -> bool {
    match (first, second) {
        // Its width and height follow from the bytes.
        (
            Some(DiffImageSide::Image { size, data_url, .. }),
            Some(DiffImageSide::Image {
                size: other_size,
                data_url: other_url,
                ..
            }),
        ) => size == other_size && data_url == other_url,
        _ => first == second,
    }
}

/// `diffContentEqual`: whether the two look the same. What a side was when it was read is not looked at.
#[must_use]
pub fn is_same_diff_content(first: &DiffContent, second: &DiffContent) -> bool {
    if first.text != second.text {
        return false;
    }
    match (&first.image, &second.image) {
        (None, None) => true,
        (Some(first), Some(second)) => {
            is_same_image_side(first.original.as_deref(), second.original.as_deref())
                && is_same_image_side(first.modified.as_deref(), second.modified.as_deref())
        }
        _ => false,
    }
}

/// How much the pictures take. The original counts the characters of their addresses.
#[must_use]
pub fn diff_content_image_bytes(content: &DiffContent) -> usize {
    let Some(image) = &content.image else {
        return 0;
    };
    [&image.original, &image.modified]
        .into_iter()
        .flatten()
        .map(|side| match &**side {
            DiffImageSide::Image { data_url, .. } => data_url.len(),
            _ => 0,
        })
        .sum()
}

/// What an entry of a [`DiffContentCache`] holds.
pub trait HoldsDiffContent {
    fn content(&self) -> &DiffContent;
}

impl HoldsDiffContent for DiffContent {
    fn content(&self) -> &DiffContent {
        self
    }
}

/// `trimImageCache`: forgets the oldest pictures until the rest fits. The newest entry and one with no picture stay.
pub fn trim_image_cache<Entry: HoldsDiffContent>(
    cache: &mut IndexMap<String, Entry>,
    budget: usize,
) {
    let mut total: usize = cache
        .values()
        .map(|entry| diff_content_image_bytes(entry.content()))
        .sum();
    let mut index = 0;
    while total > budget && index + 1 < cache.len() {
        let weight = cache
            .get_index(index)
            .map_or(0, |(_, entry)| diff_content_image_bytes(entry.content()));
        if weight == 0 {
            index += 1;
        } else {
            cache.shift_remove_index(index);
            total -= weight;
        }
    }
}

/// What was read of the files shown before. The one used last is the newest.
#[derive(Debug, Clone)]
pub struct DiffContentCache<Entry> {
    entries: IndexMap<String, Entry>,
    image_budget: usize,
}

impl<Entry> Default for DiffContentCache<Entry> {
    fn default() -> Self {
        Self {
            entries: IndexMap::new(),
            image_budget: IMAGE_CACHE_BUDGET,
        }
    }
}

impl<Entry: HoldsDiffContent> DiffContentCache<Entry> {
    #[must_use]
    pub fn with_budget(image_budget: usize) -> Self {
        Self {
            image_budget,
            ..Self::default()
        }
    }

    /// A read is a use.
    pub fn get(&mut self, key: &str) -> Option<&Entry> {
        let index = self.entries.get_index_of(key)?;
        self.entries.move_index(index, self.entries.len() - 1);
        self.entries.get(key)
    }

    pub fn set(&mut self, key: String, entry: Entry) {
        self.entries.shift_remove(&key);
        self.entries.insert(key, entry);
        trim_image_cache(&mut self.entries, self.image_budget);
    }

    /// From the oldest to the newest.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }
}

/// How two pictures are put beside each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ImageCompareMode {
    SideBySide,
    Slider,
    Overlay,
    Diff,
}

/// What can be done with a pair of pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageCompareState {
    pub comparable: bool,
    pub effective_mode: ImageCompareMode,
    pub shows_mode_row: bool,
    pub shows_layout_toggle: bool,
}

#[must_use]
pub fn image_compare_state(image: &DiffImageContent, mode: ImageCompareMode) -> ImageCompareState {
    let is_image = |side: &Option<Shared<DiffImageSide>>| {
        matches!(side.as_deref(), Some(DiffImageSide::Image { .. }))
    };
    let (original, modified) = (is_image(&image.original), is_image(&image.modified));
    let comparable = original && modified;
    let effective_mode = if comparable {
        mode
    } else {
        ImageCompareMode::SideBySide
    };
    let shows_mode_row =
        image.original.is_some() && image.modified.is_some() && (original || modified);
    ImageCompareState {
        comparable,
        effective_mode,
        shows_mode_row,
        shows_layout_toggle: shows_mode_row && effective_mode == ImageCompareMode::SideBySide,
    }
}
