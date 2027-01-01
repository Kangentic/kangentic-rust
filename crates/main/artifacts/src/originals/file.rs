//! A file as an artifact: the file itself, and the page that shows it.

use crate::pictures::picture::{
    MAX_PICTURE_FILE_BYTES, PictureThreadError, PictureThreads, is_heic,
};
use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_shared_content::artifacts::canvas_manifest::{
    CANVAS_MANIFEST_FILE, PAGE_ENTRY_FILE, is_safe_relative_file,
};
use kangentic_shared_content::artifacts::local_artifacts::MAX_ARTIFACT_FILE_BYTES;
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_types::LocalArtifactOriginalKind as Kind;

use super::office::{OfficeDocument, OfficeFormat, office_blocks, office_html, office_markdown};
use crate::blocking;
use crate::error::Result;
use crate::files::ArtifactCopySource;
use crate::js::{encode_uri, replace_units};
use crate::store::{ArtifactFileInput, FileContent, pdf_embed};

mod notebook;
mod page;
mod text;

pub use notebook::notebook_body;
pub use page::{format_file_size, wrapper_page};
pub use text::{Delimited, MAX_TEXT_CHARACTERS, decode_text, parse_delimited};

use page::{SHOW_CARD, file_card};

/// The copy of an Office file an agent can read.
pub const READABLE_COPY_FILE: &str = "readable.md";

/// A larger file is kept beside its card and never read, unless the browser shows it by itself.
pub const MAX_DRAWN_FILE_BYTES: u64 = MAX_ARTIFACT_FILE_BYTES;

const IMAGE_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".avif", ".bmp", ".ico", ".jxl",
];
const VIDEO_EXTENSIONS: &[&str] = &[".mp4", ".m4v", ".webm", ".mov", ".ogv"];
const AUDIO_EXTENSIONS: &[&str] = &[
    ".mp3", ".m4a", ".aac", ".wav", ".flac", ".ogg", ".oga", ".opus",
];
const MARKDOWN_EXTENSIONS: &[&str] = &[".md", ".markdown", ".mdown", ".mkd"];

/// What a file became.
#[derive(Clone)]
pub struct ConvertedFile {
    pub kind: Kind,
    /// The file itself comes first, so that the store records it as the Original's file.
    pub files: Vec<ArtifactFileInput>,
    /// The file an agent reads, when it is not the file itself.
    pub readable: Option<String>,
    /// The app's own fault, which has to be reported.
    ///
    /// Only the picture thread has one. The Office readers of the original could also fail by a bug, and the
    /// ones here refuse every file they cannot read.
    pub defect: Option<PictureThreadError>,
}

impl ConvertedFile {
    const fn new(kind: Kind, files: Vec<ArtifactFileInput>) -> Self {
        Self {
            kind,
            files,
            readable: None,
            defect: None,
        }
    }
}

/// A file somewhere on a disk, that is read only when its page needs that.
#[async_trait]
pub trait FileAtPath: Send + Sync {
    fn file_name(&self) -> &str;
    fn copy_from(&self) -> &ArtifactCopySource;
    async fn read_bytes(&self, max_bytes: u64) -> Result<Vec<u8>>;
}

/// The name a file is kept under: plain characters, and one that every system can hold.
#[must_use]
pub fn safe_file_name(platform: Platform, file_name: &str, fallback: &str) -> String {
    let forward = file_name.replace('\\', "/");
    let base = replace_units(platform.basename(&forward), |character| {
        character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | ' ' | '-')
    });
    let base = trim(base.trim_start_matches('.').trim_end_matches(['.', ' ']));
    if base.is_empty() {
        return fallback.to_owned();
    }
    let name = if is_safe_relative_file(base) {
        base.to_owned()
    } else {
        format!("_{base}")
    };
    if name.len() <= 120 && is_safe_relative_file(&name) {
        name
    } else {
        fallback.to_owned()
    }
}

/// A file that is being made into an artifact.
struct Incoming<'file> {
    platform: Platform,
    /// The name with no folder, as it is shown.
    title: &'file str,
    extension: String,
    /// The name it is kept under.
    kept: String,
    size: u64,
}

impl<'file> Incoming<'file> {
    fn new(platform: Platform, file_name: &'file str, size: u64) -> Self {
        let extension = platform.extname(file_name).to_lowercase();
        let ending = if extension.is_empty() {
            ".bin"
        } else {
            &extension
        };
        let mut kept = safe_file_name(platform, file_name, &format!("original{ending}"));
        if kept == PAGE_ENTRY_FILE || kept == CANVAS_MANIFEST_FILE {
            kept = format!("original-{kept}");
        }
        Self {
            platform,
            title: platform.basename(file_name),
            extension,
            kept,
            size,
        }
    }

    fn is_page(&self) -> bool {
        matches!(self.extension.as_str(), ".html" | ".htm")
    }

    fn is_one_of(&self, extensions: &[&str]) -> bool {
        extensions.contains(&self.extension.as_str())
    }

    fn card(&self) -> String {
        file_card(self.platform, self.title, self.size, false)
    }

    /// An element the browser may fail to play, and the card that takes its place then.
    fn playable(&self, element: &str) -> String {
        let card = file_card(self.platform, self.title, self.size, true);
        format!("{element}{card}")
    }

    /// The body for a file the browser shows by itself.
    fn browser_drawn(&self) -> Option<(Kind, String)> {
        let source = encode_uri(&self.kept);
        if self.extension == ".pdf" {
            return Some((Kind::Pdf, pdf_embed(&self.kept)));
        }
        if self.is_one_of(IMAGE_EXTENSIONS) {
            let image =
                format!(r#"<img src="{source}" alt="" decoding="async" onerror="{SHOW_CARD}">"#);
            let body = format!(r#"<div class="center">{}</div>"#, self.playable(&image));
            return Some((Kind::Image, body));
        }
        if self.is_one_of(VIDEO_EXTENSIONS) {
            let video = format!(
                r#"<video src="{source}" controls preload="metadata" onerror="{SHOW_CARD}"></video>"#
            );
            let body = format!(r#"<div class="media">{}</div>"#, self.playable(&video));
            return Some((Kind::Video, body));
        }
        if self.is_one_of(AUDIO_EXTENSIONS) {
            let audio = format!(
                r#"<audio src="{source}" controls preload="metadata" onerror="{SHOW_CARD}"></audio>"#
            );
            return Some((Kind::Audio, self.playable(&audio)));
        }
        None
    }

    fn page(&self, body: &str) -> ArtifactFileInput {
        ArtifactFileInput::bytes(PAGE_ENTRY_FILE, wrapper_page(self.title, body))
    }

    fn kept(&self, content: FileContent) -> ArtifactFileInput {
        ArtifactFileInput {
            path: self.kept.clone(),
            content,
        }
    }

    fn with_page(&self, kind: Kind, body: &str, content: FileContent) -> ConvertedFile {
        ConvertedFile::new(kind, vec![self.kept(content), self.page(body)])
    }

    /// An HEIC with a PNG beside it, which is what the page shows.
    async fn picture(
        &self,
        content: FileContent,
        bytes: Vec<u8>,
        pictures: &PictureThreads,
    ) -> ConvertedFile {
        let picture = match pictures.decode(bytes).await {
            Ok(picture) => picture,
            Err(error) => {
                return ConvertedFile {
                    defect: (error != PictureThreadError::Unreadable).then_some(error),
                    ..self.with_page(Kind::Image, &self.card(), content)
                };
            }
        };
        let extension = self.platform.extname(&self.kept);
        let copy = match self.kept.strip_suffix(extension).unwrap_or(&self.kept) {
            "" => "picture.png".to_owned(),
            base => format!("{base}.png"),
        };
        let body = format!(
            r#"<div class="center"><img src="{}" alt="" decoding="async"></div>"#,
            encode_uri(&copy)
        );
        ConvertedFile {
            readable: Some(copy.clone()),
            ..ConvertedFile::new(
                Kind::Image,
                vec![
                    self.kept(content),
                    ArtifactFileInput::bytes(copy, picture.png),
                    self.page(&body),
                ],
            )
        }
    }

    fn office(&self, format: OfficeFormat, bytes: &[u8]) -> Option<ConvertedFile> {
        let OfficeDocument { blocks, pictures } = office_blocks(format, bytes).ok()?;
        let readable = office_markdown(&blocks, self.title);
        let mut files = vec![
            self.kept(FileContent::Bytes(bytes.to_vec())),
            ArtifactFileInput::bytes(READABLE_COPY_FILE, readable),
            self.page(&office_html(&blocks, format)),
        ];
        files.extend(
            pictures
                .into_iter()
                .map(|picture| ArtifactFileInput::bytes(picture.path, picture.bytes)),
        );
        Some(ConvertedFile {
            readable: Some(READABLE_COPY_FILE.to_owned()),
            ..ConvertedFile::new(Kind::Document, files)
        })
    }

    fn text_body(&self, text: &str) -> String {
        if self.is_one_of(MARKDOWN_EXTENSIONS) && length(text) <= MAX_TEXT_CHARACTERS {
            return text::markdown_body(text);
        }
        match self.extension.as_str() {
            ".ipynb" => {
                notebook_body(text).unwrap_or_else(|| text::text_body(text, &self.extension))
            }
            ".csv" => text::table_body(text, ','),
            ".tsv" | ".tab" => text::table_body(text, '\t'),
            extension => text::text_body(text, extension),
        }
    }
}

/// `convertFile(fileName, bytes)`: the artifact of a file whose bytes are here. An HEIC gets only its card.
#[must_use]
pub fn convert_file(platform: Platform, file_name: &str, bytes: Vec<u8>) -> ConvertedFile {
    let file = Incoming::new(platform, file_name, bytes.len() as u64);
    if file.is_page() {
        return ConvertedFile::new(
            Kind::Web,
            vec![ArtifactFileInput::bytes(PAGE_ENTRY_FILE, bytes)],
        );
    }
    let (kind, body) = if let Some(drawn) = file.browser_drawn() {
        drawn
    } else if is_heic(&file.extension) {
        (Kind::Image, file.card())
    } else if let Some(format) = OfficeFormat::of_extension(&file.extension) {
        if let Some(converted) = file.office(format, &bytes) {
            return converted;
        }
        (Kind::Document, file.card())
    } else if let Some(text) = decode_text(&bytes) {
        (Kind::Text, file.text_body(text))
    } else {
        (Kind::File, file.card())
    };
    file.with_page(kind, &body, FileContent::Bytes(bytes))
}

/// [`convert_file`] away from the threads that answer the app.
async fn convert_aside(
    platform: Platform,
    file_name: &str,
    bytes: Vec<u8>,
) -> Result<ConvertedFile> {
    let file_name = file_name.to_owned();
    blocking(move || Ok(convert_file(platform, &file_name, bytes))).await
}

/// `convertFileWithPictures(fileName, bytes, decodePicture)`
///
/// # Errors
/// Only when the app is ending.
pub async fn convert_file_with_pictures(
    platform: Platform,
    file_name: &str,
    bytes: Vec<u8>,
    pictures: &PictureThreads,
) -> Result<ConvertedFile> {
    let file = Incoming::new(platform, file_name, bytes.len() as u64);
    if !is_heic(&file.extension) {
        return convert_aside(platform, file_name, bytes).await;
    }
    let content = FileContent::Bytes(bytes.clone());
    Ok(file.picture(content, bytes, pictures).await)
}

/// `convertFileAt(file, decodePicture)`: the artifact of a file on a disk. The file itself is copied from where
/// it is. With no picture thread an HEIC gets only its card.
///
/// # Errors
/// When the file cannot be read.
pub async fn convert_file_at(
    platform: Platform,
    at: &dyn FileAtPath,
    pictures: Option<&PictureThreads>,
) -> Result<ConvertedFile> {
    let source = at.copy_from();
    let copied = || FileContent::CopyFrom(source.clone());
    let file = Incoming::new(platform, at.file_name(), source.size);
    if file.is_page() {
        let page = ArtifactFileInput::copy_from(PAGE_ENTRY_FILE, source.clone());
        return Ok(ConvertedFile::new(Kind::Web, vec![page]));
    }
    if let Some((kind, body)) = file.browser_drawn() {
        return Ok(file.with_page(kind, &body, copied()));
    }
    if is_heic(&file.extension) {
        let Some(pictures) = pictures.filter(|_| source.size <= MAX_PICTURE_FILE_BYTES) else {
            return Ok(file.with_page(Kind::Image, &file.card(), copied()));
        };
        let bytes = at.read_bytes(MAX_PICTURE_FILE_BYTES).await?;
        return Ok(file.picture(copied(), bytes, pictures).await);
    }
    if source.size <= MAX_DRAWN_FILE_BYTES {
        let bytes = at.read_bytes(MAX_DRAWN_FILE_BYTES).await?;
        let mut converted = convert_aside(platform, at.file_name(), bytes).await?;
        for kept in converted
            .files
            .iter_mut()
            .filter(|entry| entry.path == file.kept)
        {
            kept.content = copied();
        }
        return Ok(converted);
    }
    let kind = if OfficeFormat::of_extension(&file.extension).is_some() {
        Kind::Document
    } else {
        Kind::File
    };
    Ok(file.with_page(kind, &file.card(), copied()))
}
