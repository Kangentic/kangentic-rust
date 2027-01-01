//! The files a Publish puts on the web, written beside where the agent runs. The app makes every one, so the agent
//! copies nothing. A page is its version's own files. A canvas is the host's canvas when each board can be drawn
//! there, or else one page with every board on it.

use std::collections::HashSet;
use std::sync::Arc;

use crate::artifacts::drawing_folder::{DRAWINGS_FOLDER, PUBLISH_FOLDER_SUFFIX};
use crate::board_script::{before_body_end, board_height_reporter};
use async_trait::async_trait;
use kangentic_agent_common::agent::artifact_publishing::{
    ArtifactPublishing, PreviousPublish, PublishCalls, PublishCallsInput, WrittenFile,
};
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, CanvasBoard, PAGE_ENTRY_FILE, parse_canvas_manifest,
};
use kangentic_shared_content::artifacts::local_artifacts::version_revision;
use kangentic_shared_types::{
    LocalArtifact, LocalArtifactKind, LocalArtifactPublishedForm, Number,
};

use crate::canvas::drawn_boards::{ReadBoard, read_boards};
use crate::canvas::flat_board::{BoardSource, FlatBoardInput, flat_board};
use crate::canvas::stacked_page::{STACKED_BOARDS_FOLDER, StackedBoard, stacked_page};
use crate::error::{Result, refused};
use crate::files::{ArtifactFs, map_in_batches};
use crate::outside::Machine;
use crate::page::live_page::{StillPages, on_still_page};
use crate::pictures::picture_size::PictureSize;
use crate::pictures::{CaptureOrder, ViewerUrl};
use crate::store::{ArtifactFileInput, Content, FileContent, LocalArtifactStore};
use kangentic_app_traits::PartError;

pub const BOARDS_NOT_DRAWN: &str = "The boards could not be drawn. Try Publish again.";

/// The hidden page the boards are read in: as wide as a card's picture is drawn.
const READ_PAGE: PictureSize = PictureSize {
    width: 1280.0,
    height: 700.0,
};
const COPY_CONCURRENCY: usize = 4;

/// A page that a Publish made and did not finish filling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnfinishedPage {
    pub url: String,
    pub form: LocalArtifactPublishedForm,
    /// What it was to hold. Some of it may be there.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishBuild {
    pub form: LocalArtifactPublishedForm,
    /// Every file, by its path in the folder.
    pub files: Vec<String>,
    /// The page this updates in place, or `None` for a new one.
    pub previous_url: Option<String>,
    pub calls: PublishCalls,
}

pub struct PublishBuildInput<'input> {
    pub artifact: &'input LocalArtifact,
    pub version: Number,
    pub store: &'input LocalArtifactStore,
    pub publishing: &'input dyn ArtifactPublishing,
    /// The folder of drawings where the agent runs.
    pub drawings: &'input dyn ArtifactFs,
    /// A page that an earlier try did not finish, which this one fills.
    pub unfinished: Option<&'input UnfinishedPage>,
}

struct Built {
    form: LocalArtifactPublishedForm,
    files: Vec<ArtifactFileInput>,
}

fn size_of(file: &ArtifactFileInput) -> u64 {
    match &file.content {
        FileContent::Bytes(bytes) => bytes.len() as u64,
        FileContent::CopyFrom(source) => source.size,
    }
}

/// The files of the version that is published.
struct VersionSource<'input>(&'input PublishBuildInput<'input>);

#[async_trait]
impl BoardSource for VersionSource<'_> {
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>> {
        let PublishBuildInput {
            artifact,
            version,
            store,
            ..
        } = self.0;
        let content = Content::Version(*version);
        store
            .read_file(&artifact.task_id, &artifact.id, content, file)
            .await
    }
}

/// The boards of the version. A save checks the manifest, so one that does not read is damage.
async fn boards_of(input: &PublishBuildInput<'_>) -> Result<Vec<CanvasBoard>> {
    let manifest = VersionSource(input).read(CANVAS_MANIFEST_FILE).await?;
    let parsed = match manifest {
        Some(manifest) => parse_canvas_manifest(&String::from_utf8_lossy(&manifest))
            .map_err(|error| error.to_string()),
        None => Err(format!("{CANVAS_MANIFEST_FILE} is missing.")),
    };
    match parsed {
        Ok(manifest) => Ok(manifest.boards),
        Err(error) => refused(format!("v{} cannot be published: {error}", input.version)),
    }
}

/// Writes what is published.
#[derive(Clone)]
pub struct PublishBuilder {
    pages: Arc<dyn StillPages>,
    /// The one the pictures wait in too.
    order: Arc<CaptureOrder>,
    machine: Machine,
}

impl PublishBuilder {
    #[must_use]
    pub fn new(pages: Arc<dyn StillPages>, order: Arc<CaptureOrder>, machine: Machine) -> Self {
        Self {
            pages,
            order,
            machine,
        }
    }

    async fn read_drawn_boards(
        &self,
        input: &PublishBuildInput<'_>,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send,
        board_count: usize,
        nonce: &str,
    ) -> Result<Vec<ReadBoard>> {
        let mut versions = input.artifact.versions.iter();
        let version = versions.find(|entry| entry.number == input.version);
        let revision = version.and_then(|version| version_revision(&version.saved_at));
        let number = input.version.to_string();
        let mut query = vec![("v", number.as_str())];
        query.extend(revision.as_deref().map(|revision| ("r", revision)));
        query.push(("still", "1"));
        let url = viewer_url.await?(&query);
        let read = on_still_page(&*self.pages, &url, READ_PAGE, |page| async move {
            read_boards(&*page, board_count, nonce).await
        });
        match self.order.run(read).await?? {
            Some(drawn) => Ok(drawn),
            None => refused(BOARDS_NOT_DRAWN),
        }
    }

    async fn canvas(
        &self,
        input: &PublishBuildInput<'_>,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send,
    ) -> Result<Built> {
        let artifact = input.artifact;
        let source = VersionSource(input);
        let boards = boards_of(input).await?;
        let nonce = self.machine.random_hex::<8>()?;
        let drawn = self
            .read_drawn_boards(input, viewer_url, boards.len(), &nonce)
            .await?;

        // A host cannot make a canvas of a page, so what was published as a page stays one and keeps its link.
        let earlier_form = match &artifact.published {
            Some(published) => published.form.as_ref().and_then(|form| form.known()),
            None => input.unfinished.map(|page| page.form),
        };
        if input.publishing.has_canvas() && earlier_form != Some(LocalArtifactPublishedForm::Page) {
            let mut flat = Vec::new();
            for (board, read) in boards.iter().zip(&drawn) {
                let copy = FlatBoardInput {
                    title: &board.title,
                    width: board.width.get(),
                    read,
                    nonce: &nonce,
                    files: &source,
                };
                match flat_board(&copy).await? {
                    Some(copied) => flat.push(copied),
                    None => break,
                }
            }
            let is_whole = flat.len() == boards.len();
            let files = is_whole.then(|| input.publishing.canvas_files(&artifact.name, &flat));
            if let Some(files) = files.flatten() {
                let files = files
                    .into_iter()
                    .map(|file| ArtifactFileInput::bytes(file.path, file.bytes));
                return Ok(Built {
                    form: LocalArtifactPublishedForm::Canvas,
                    files: files.collect(),
                });
            }
        }

        let stacked = boards.iter().zip(&drawn).map(|(board, read)| StackedBoard {
            file: board.file.clone(),
            title: board.title.clone(),
            width: board.width,
            height: Number::new(read.height),
        });
        let page = stacked_page(&artifact.name, &stacked.collect::<Vec<_>>());
        let own = input
            .store
            .version_files(&artifact.task_id, &artifact.id, input.version)
            .await?;
        let own = own
            .into_iter()
            .filter(|file| file.path != CANVAS_MANIFEST_FILE);
        let board_files: HashSet<&str> = boards.iter().map(|board| board.file.as_str()).collect();
        let copies = map_in_batches(own, COPY_CONCURRENCY, async |file| {
            let target = format!("{STACKED_BOARDS_FOLDER}/{}", file.path);
            let html = if board_files.contains(file.path.as_str()) {
                source.read(&file.path).await?
            } else {
                None
            };
            Ok::<_, PartError>(match html {
                Some(html) => {
                    let reporter = board_height_reporter("*", false);
                    let html = before_body_end(&String::from_utf8_lossy(&html), &reporter);
                    ArtifactFileInput::bytes(target, html)
                }
                None => ArtifactFileInput::copy_from(target, file.source),
            })
        });
        let mut files = vec![ArtifactFileInput::bytes(PAGE_ENTRY_FILE, page)];
        files.extend(copies.await?);
        Ok(Built {
            form: LocalArtifactPublishedForm::Page,
            files,
        })
    }

    async fn page(input: &PublishBuildInput<'_>) -> Result<Built> {
        let PublishBuildInput {
            artifact,
            version,
            store,
            ..
        } = input;
        let files = store
            .version_files(&artifact.task_id, &artifact.id, *version)
            .await?;
        Ok(Built {
            form: LocalArtifactPublishedForm::Page,
            files: files
                .into_iter()
                .map(|file| ArtifactFileInput::copy_from(file.path, file.source))
                .collect(),
        })
    }

    /// `buildPublish(input)`: writes the publish folder afresh, and says which calls upload it. `viewer_url` is
    /// where the viewer shows this artifact, and is only run for a canvas.
    ///
    /// # Errors
    /// When the version cannot be published, or a file cannot be read or written.
    pub async fn build(
        &self,
        input: &PublishBuildInput<'_>,
        viewer_url: impl Future<Output = Result<ViewerUrl>> + Send,
    ) -> Result<PublishBuild> {
        let PublishBuildInput {
            artifact,
            version,
            publishing,
            drawings,
            ..
        } = input;
        let Built { form, files } = if artifact.kind == LocalArtifactKind::Canvas {
            self.canvas(input, viewer_url).await?
        } else {
            Self::page(input).await?
        };

        let limit = publishing.limits().file_bytes;
        if let Some(too_large) = files.iter().find(|file| size_of(file) > limit) {
            return refused(format!(
                "{} is too large to publish. A published file holds up to {} MB.",
                too_large.path,
                limit / (1024 * 1024)
            ));
        }

        let publish_folder = format!("{}{PUBLISH_FOLDER_SUFFIX}", artifact.task_id);
        // It is named after what it holds. From the folder of an earlier publish, an agent once took the files
        // for that one's and refused.
        let version_folder = format!("{}-v{version}", artifact.id);
        let folder = drawings.join(&[drawings.root(), &publish_folder]);
        drawings.remove_tree(&folder).await?;
        let folder = drawings.join(&[&folder, &version_folder]);
        map_in_batches(&files, COPY_CONCURRENCY, async |file| {
            let mut parts = vec![folder.as_str()];
            parts.extend(file.path.split('/'));
            let target = drawings.join(&parts);
            match &file.content {
                FileContent::Bytes(bytes) => drawings.write_file(&target, bytes).await,
                FileContent::CopyFrom(source) => {
                    drawings.copy_in(&target, source).await.map(|_| ())
                }
            }
        })
        .await?;

        let held: HashSet<&str> = files.iter().map(|file| file.path.as_str()).collect();
        // A page from before the form was recorded says none, and stays as it is.
        let published = artifact.published.as_ref();
        let published = published
            .filter(|page| page.form.as_ref().is_some_and(|earlier| *earlier == form))
            .map(|page| (&page.url, page.files.as_deref().unwrap_or_default()));
        let unfinished = input.unfinished.filter(|page| page.form == form);
        let earlier =
            published.or_else(|| unfinished.map(|page| (&page.url, page.files.as_slice())));
        let previous = earlier.map(|(url, files)| PreviousPublish {
            url: url.clone(),
            removed_files: files
                .iter()
                .filter(|file| !held.contains(file.as_str()))
                .cloned()
                .collect(),
        });
        let previous_url = previous.as_ref().map(|previous| previous.url.clone());
        let written = files.iter().map(|file| WrittenFile {
            path: file.path.clone(),
            bytes: size_of(file),
        });
        let calls = publishing.calls(&PublishCallsInput {
            form,
            folder: format!(".kangentic/{DRAWINGS_FOLDER}/{publish_folder}/{version_folder}"),
            title: artifact.name.clone(),
            files: written.collect(),
            previous,
        });
        Ok(PublishBuild {
            form,
            files: files.into_iter().map(|file| file.path).collect(),
            previous_url,
            calls,
        })
    }
}
