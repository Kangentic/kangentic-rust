//! What the server answers, with no network in it.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bytes::Bytes;
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_artifact_viewer::board_script::{before_body_end, board_height_reporter};
use kangentic_protocol::crypto::primitives::bytes_to_hex;
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, MAX_ARTIFACT_FILES, VersionDigest,
};
use sha2::{Digest, Sha256};

use super::request::{
    ArtifactRequest, PDF, RequestedRange, Served, VIEWER_CSP, artifact_file_csp, artifact_pdf_csp,
    content_type_of, entity_tag_of, is_allowed_host, is_media, is_page,
    parse_artifact_request_path, requested_range,
};
use crate::blocking;
use crate::error::{ArtifactError, Result, failed};
use crate::files::{ArtifactFileHash, ArtifactReadHandle, is_inside_root};
use crate::js::in_object_order;
use crate::outside::Machine;

/// A file above this is sent in pieces, and is not held in memory.
pub const STREAM_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;
const STREAM_PIECE_BYTES: u64 = 1024 * 1024;
const MAX_CACHE_BYTES: usize = 64 * 1024 * 1024;

/// The viewer's own files, and the word a report uses for each.
pub const ARTIFACT_VIEWER_FILES: [(&str, &str); 3] = [
    ("index.html", "page"),
    ("viewer.css", "style"),
    ("viewer.js", "script"),
];

/// The files of one artifact, for the server to read.
#[async_trait]
pub trait ServedArtifact: Send + Sync {
    /// `None` for a file that is not there.
    async fn read(&self, content: Served, file: &str) -> Result<Option<Vec<u8>>>;
    /// Whether [`ServedArtifact::open`] can be asked. Without it a file is always read whole.
    fn opens_files(&self) -> bool {
        false
    }
    /// `None` for a file that is not there.
    async fn open(
        &self,
        _content: Served,
        _file: &str,
    ) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        Ok(None)
    }
    /// `None` for a version that is gone, or an artifact that lists no files.
    async fn list(&self, _version: u32) -> Result<Option<Vec<ArtifactFileHash>>> {
        Ok(None)
    }
}

/// The folder of the viewer page. Without a root there is no viewer.
#[derive(Clone)]
pub struct ViewerFolder {
    pub root: Option<String>,
    pub platform: Platform,
    pub files: Arc<dyn Files>,
}

impl ViewerFolder {
    /// `None` for anything that is not a plain file in the folder.
    async fn read(&self, file: &str) -> Result<Option<Vec<u8>>> {
        let Some(root) = self.root.clone() else {
            return Ok(None);
        };
        let target = self.platform.join(&[&root, file]);
        if !is_inside_root(self.platform, &root, &target) {
            return Ok(None);
        }
        let files = self.files.clone();
        blocking(move || {
            let is_file = files
                .link_stat(&target)
                .is_ok_and(|stat| stat.kind == EntryKind::File);
            Ok(if is_file {
                files.read(&target).ok()
            } else {
                None
            })
        })
        .await
    }
}

/// The parts of a request that change the answer.
#[derive(Debug, Clone, Default)]
pub struct Head {
    pub method: String,
    /// The path and what follows it.
    pub target: String,
    pub host: Option<String>,
    pub range: Option<String>,
    pub if_range: Option<String>,
    pub if_none_match: Option<String>,
}

/// An answer, before it is written as HTTP.
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: AnswerBody,
}

pub enum AnswerBody {
    Nothing,
    Whole(Bytes),
    Pieces(Pieces),
}

/// A span of a file, read piece by piece as it is sent.
pub struct Pieces {
    handle: Arc<dyn ArtifactReadHandle>,
    /// Read before the answer began, so that a file that cannot be read is an error and not half a file.
    first: Option<Bytes>,
    offset: u64,
    end: u64,
}

impl Pieces {
    async fn open(handle: Arc<dyn ArtifactReadHandle>, span: RangeInclusive<u64>) -> Result<Self> {
        let mut pieces = Self {
            handle,
            first: None,
            offset: *span.start(),
            end: *span.end(),
        };
        pieces.first = pieces.read().await?;
        Ok(pieces)
    }

    async fn read(&mut self) -> Result<Option<Bytes>> {
        if self.offset > self.end {
            return Ok(None);
        }
        let length = STREAM_PIECE_BYTES.min(self.end - self.offset + 1);
        let piece = self.handle.read(self.offset, length).await?;
        if piece.is_empty() {
            return Err(failed("The file ended before its span."));
        }
        self.offset += piece.len() as u64;
        Ok(Some(piece.into()))
    }

    /// The next piece, or `None` at the end of the span.
    ///
    /// # Errors
    /// When the file cannot be read, or ends before its span.
    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        match self.first.take() {
            Some(piece) => Ok(Some(piece)),
            None => self.read().await,
        }
    }
}

impl Answer {
    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: AnswerBody::Nothing,
        }
    }

    fn with(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers.push((name, value.into()));
        self
    }

    fn unsatisfiable(length: u64) -> Self {
        Self::empty(416)
            .with("accept-ranges", "bytes")
            .with("content-range", format!("bytes */{length}"))
    }

    fn whole(head: &Head, whole: Bytes, words: &FileWords<'_>) -> Self {
        let mut answer = Self::empty(200);
        let mut bytes = whole.clone();
        if is_media(words.content_type) {
            let length = whole.len() as u64;
            match requested_range(head.range.as_deref(), length) {
                RequestedRange::Unsatisfiable => return Self::unsatisfiable(length),
                RequestedRange::Whole => {}
                RequestedRange::Span(span) => {
                    bytes = bytes_in(&whole, &span);
                    answer = Self::empty(206).with("content-range", content_range(&span, length));
                }
            }
            answer = answer.with("accept-ranges", "bytes");
        }
        let length = bytes.len() as u64;
        if head.method != "HEAD" {
            answer.body = AnswerBody::Whole(bytes);
        }
        words.on(answer, length)
    }

    async fn pieces(
        head: &Head,
        handle: Arc<dyn ArtifactReadHandle>,
        words: &FileWords<'_>,
    ) -> Result<Self> {
        let size = handle.size();
        let is_changed = match (&head.if_range, &words.entity_tag) {
            (Some(asked), Some(tag)) => !asked.is_empty() && asked != tag,
            _ => false,
        };
        let range = if is_changed {
            None
        } else {
            head.range.as_deref()
        };
        let (answer, span) = match requested_range(range, size) {
            RequestedRange::Unsatisfiable => return Ok(Self::unsatisfiable(size)),
            RequestedRange::Whole => (Self::empty(200), (size > 0).then(|| 0..=size - 1)),
            RequestedRange::Span(span) => {
                let range = content_range(&span, size);
                (Self::empty(206).with("content-range", range), Some(span))
            }
        };
        let length = span
            .as_ref()
            .map_or(0, |span| span.end() - span.start() + 1);
        let mut answer = words.on(answer.with("accept-ranges", "bytes"), length);
        if let Some(span) = span.filter(|_| head.method != "HEAD") {
            answer.body = AnswerBody::Pieces(Pieces::open(handle, span).await?);
        }
        Ok(answer)
    }
}

fn content_range(span: &RangeInclusive<u64>, length: u64) -> String {
    format!("bytes {}-{}/{length}", span.start(), span.end())
}

fn bytes_in(whole: &Bytes, span: &RangeInclusive<u64>) -> Bytes {
    let place = |at: u64| usize::try_from(at).map_or(whole.len(), |at| at.min(whole.len()));
    whole.slice(place(*span.start())..place(span.end() + 1))
}

/// What the headers of a file's answer say about it.
struct FileWords<'site> {
    content_type: &'static str,
    csp: &'site str,
    cache_control: &'static str,
    entity_tag: Option<String>,
    is_same_origin_only: bool,
}

impl FileWords<'_> {
    fn on(&self, answer: Answer, length: u64) -> Answer {
        let mut answer = answer
            .with("content-type", self.content_type)
            .with("content-length", length.to_string())
            .with("content-security-policy", self.csp)
            .with("cache-control", self.cache_control);
        if self.is_same_origin_only {
            answer = answer.with("cross-origin-resource-policy", "same-origin");
        }
        match &self.entity_tag {
            Some(tag) => answer.with("etag", tag),
            None => answer,
        }
    }
}

struct Registration {
    artifact: Arc<dyn ServedArtifact>,
    /// Goes up each time a version is forgotten, so that a read from before that is not kept.
    generation: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    token: String,
    version: u32,
    file: String,
}

#[derive(Default)]
struct State {
    registrations: HashMap<String, Registration>,
    tokens: HashMap<String, String>,
    /// The files of versions, the one that was asked for last at the end.
    cache: IndexMap<CacheKey, Bytes>,
    cache_bytes: usize,
    digests: HashMap<(String, u32), Arc<VersionDigest>>,
}

impl State {
    fn evict(&mut self, key: &CacheKey) {
        if let Some(bytes) = self.cache.shift_remove(key) {
            self.cache_bytes -= bytes.len();
        }
    }

    fn evict_all(&mut self, is_gone: impl Fn(&CacheKey) -> bool) {
        self.cache.retain(|key, _| !is_gone(key));
        self.cache_bytes = self.cache.values().map(Bytes::len).sum();
    }

    fn remember(&mut self, key: CacheKey, bytes: Bytes) {
        if bytes.len() > MAX_CACHE_BYTES / 4 {
            return;
        }
        self.evict(&key);
        self.cache_bytes += bytes.len();
        self.cache.insert(key, bytes);
        while self.cache_bytes > MAX_CACHE_BYTES {
            let Some((_, bytes)) = self.cache.shift_remove_index(0) else {
                break;
            };
            self.cache_bytes -= bytes.len();
        }
    }
}

/// A registration as it was when a request came.
struct Visit {
    token: String,
    artifact: Arc<dyn ServedArtifact>,
    generation: u64,
}

/// Every artifact the server shows, and the viewer page.
pub struct ArtifactSite {
    origin: String,
    port: u16,
    file_csp: String,
    pdf_csp: String,
    viewer: ViewerFolder,
    machine: Machine,
    reporter: ChokepointReporter,
    state: Mutex<State>,
}

impl ArtifactSite {
    #[must_use]
    pub fn new(
        port: u16,
        viewer: ViewerFolder,
        machine: Machine,
        reports: Arc<dyn ErrorReports>,
    ) -> Self {
        let origin = format!("http://127.0.0.1:{port}");
        Self {
            port,
            file_csp: artifact_file_csp(&origin),
            pdf_csp: artifact_pdf_csp(&origin),
            origin,
            viewer,
            machine,
            reporter: ChokepointReporter::new("artifact_server", reports),
            state: Mutex::default(),
        }
    }

    /// `http://127.0.0.1:<port>`
    #[must_use]
    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub(super) const fn port(&self) -> u16 {
        self.port
    }

    /// Shows an artifact, and gives the token its addresses hold. An artifact shown already keeps its token.
    ///
    /// # Errors
    /// When the computer gives no random bytes.
    pub fn register(&self, key: &str, artifact: Arc<dyn ServedArtifact>) -> Result<String> {
        let mut state = crate::lock(&self.state);
        let known = state.tokens.get(key).cloned();
        let token = match known {
            Some(token) => token,
            None => self.machine.random_hex::<24>()?,
        };
        let generation = state
            .registrations
            .get(&token)
            .map_or(0, |registration| registration.generation);
        state.tokens.insert(key.to_owned(), token.clone());
        let registration = Registration {
            artifact,
            generation,
        };
        state.registrations.insert(token.clone(), registration);
        Ok(token)
    }

    /// Stops showing an artifact.
    pub fn unregister(&self, key: &str) {
        let mut state = crate::lock(&self.state);
        let Some(token) = state.tokens.remove(key) else {
            return;
        };
        state.registrations.remove(&token);
        state.evict_all(|cached| cached.token == token);
        state.digests.retain(|(owner, _), _| *owner != token);
    }

    /// Reads a version again the next time, because its files were replaced or deleted.
    pub fn forget_version(&self, key: &str, version: u32) {
        let mut state = crate::lock(&self.state);
        let Some(token) = state.tokens.get(key).cloned() else {
            return;
        };
        if let Some(registration) = state.registrations.get_mut(&token) {
            registration.generation += 1;
        }
        state.evict_all(|cached| cached.token == token && cached.version == version);
        state.digests.remove(&(token, version));
    }

    /// The address of the viewer page.
    #[must_use]
    pub fn viewer_url(&self, query: &[(&str, &str)]) -> String {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(query)
            .finish();
        format!("{}/viewer/index.html?{query}", self.origin)
    }

    fn visit(&self, token: &str) -> Option<Visit> {
        let state = crate::lock(&self.state);
        let registration = state.registrations.get(token)?;
        Some(Visit {
            token: token.to_owned(),
            artifact: registration.artifact.clone(),
            generation: registration.generation,
        })
    }

    /// The state, while the artifact is still the one of the visit, and no version of it was forgotten since.
    fn keep(&self, visit: &Visit, keep: impl FnOnce(&mut State)) {
        let mut state = crate::lock(&self.state);
        let is_unchanged = state.registrations.get(&visit.token).is_some_and(|now| {
            now.generation == visit.generation && Arc::ptr_eq(&now.artifact, &visit.artifact)
        });
        if is_unchanged {
            keep(&mut state);
        }
    }

    async fn digest_of(&self, visit: &Visit, version: u32) -> Result<Option<Arc<VersionDigest>>> {
        let key = (visit.token.clone(), version);
        let kept = crate::lock(&self.state).digests.get(&key).cloned();
        if kept.is_some() {
            return Ok(kept);
        }
        let Some(listed) = visit.artifact.list(version).await? else {
            return Ok(None);
        };
        if listed.len() > MAX_ARTIFACT_FILES {
            return Ok(None);
        }
        let mut files = IndexMap::new();
        for ArtifactFileHash { path, size, hash } in listed {
            let hash = match hash {
                Some(hash) => Some(hash),
                None => self.hash_of(visit, version, &path, size).await?,
            };
            files.insert(path, hash);
        }
        in_object_order(&mut files);
        let digest = Arc::new(VersionDigest { files });
        if digest.files.values().all(Option::is_some) {
            self.keep(visit, |state| {
                state.digests.insert(key, digest.clone());
            });
        }
        Ok(Some(digest))
    }

    /// `None` for a file that is gone, or that ends before its size.
    async fn hash_of(
        &self,
        visit: &Visit,
        version: u32,
        file: &str,
        size: u64,
    ) -> Result<Option<String>> {
        if size <= STREAM_THRESHOLD_BYTES {
            let key = CacheKey {
                token: visit.token.clone(),
                version,
                file: file.to_owned(),
            };
            let kept = crate::lock(&self.state).cache.get(&key).cloned();
            let bytes = match kept {
                Some(bytes) => bytes,
                None => match visit.artifact.read(Served::Version(version), file).await? {
                    None => return Ok(None),
                    Some(bytes) => {
                        let bytes = Bytes::from(bytes);
                        self.keep(visit, |state| state.remember(key, bytes.clone()));
                        bytes
                    }
                },
            };
            return blocking(move || Ok(Some(bytes_to_hex(&Sha256::digest(&bytes))))).await;
        }
        if !visit.artifact.opens_files() {
            return Ok(None);
        }
        let Some(handle) = visit.artifact.open(Served::Version(version), file).await? else {
            return Ok(None);
        };
        let mut hash = Sha256::new();
        let mut offset = 0;
        while offset < handle.size() {
            let length = STREAM_PIECE_BYTES.min(handle.size() - offset);
            let piece = handle.read(offset, length).await?;
            if piece.is_empty() {
                return Ok(None);
            }
            offset += piece.len() as u64;
            hash = blocking(move || Ok(hash.chain_update(&piece))).await?;
        }
        Ok(Some(bytes_to_hex(&hash.finalize())))
    }

    /// The answer to a request. A failure is reported, and is an empty answer.
    pub async fn answer(&self, head: &Head) -> Answer {
        let answer = match self.try_answer(head).await {
            Ok(answer) => answer,
            Err(error) => self.failure(&error),
        };
        answer
            .with("x-content-type-options", "nosniff")
            .with("referrer-policy", "no-referrer")
    }

    fn failure(&self, error: &ArtifactError) -> Answer {
        self.report(&error.caught(), &[("stage", "request")]);
        Answer::empty(500)
    }

    /// An error the running server met.
    pub(super) fn report_server_error(&self, error: &ArtifactError) {
        self.report(&error.caught(), &[("stage", "server_error")]);
    }

    fn report(&self, error: &Caught, tags: &[(&str, &str)]) {
        let tags = tags
            .iter()
            .map(|&(name, value)| (name.to_owned(), value.to_owned()));
        let details = ChokepointDetails {
            tags: tags.collect(),
            ..ChokepointDetails::default()
        };
        self.reporter.report(error, details);
    }

    async fn try_answer(&self, head: &Head) -> Result<Answer> {
        if !is_allowed_host(head.host.as_deref(), self.port) {
            return Ok(Answer::empty(403));
        }
        if head.method != "GET" && head.method != "HEAD" {
            return Ok(Answer::empty(405).with("allow", "GET, HEAD"));
        }
        match parse_artifact_request_path(&head.target) {
            None => Ok(Answer::empty(404)),
            Some(ArtifactRequest::Viewer { file }) => self.viewer_file(head, &file).await,
            Some(ArtifactRequest::Digest { token, version }) => {
                let Some(visit) = self.visit(&token) else {
                    return Ok(Answer::empty(404));
                };
                self.digest(head, &visit, version).await
            }
            Some(ArtifactRequest::Artifact {
                token,
                content,
                file,
            }) => {
                let Some(visit) = self.visit(&token) else {
                    return Ok(Answer::empty(404));
                };
                let answer = self.artifact_file(head, &visit, content, &file).await;
                let answer = answer.unwrap_or_else(|error| self.failure(&error));
                // The origin of a sandboxed page. A web font or a module script beside it loads only with this.
                Ok(answer.with("access-control-allow-origin", "null"))
            }
        }
    }

    async fn viewer_file(&self, head: &Head, file: &str) -> Result<Answer> {
        let Some(bytes) = self.viewer.read(file).await? else {
            if let Some((_, word)) = ARTIFACT_VIEWER_FILES.iter().find(|(name, _)| *name == file) {
                let error = Caught::named("Error", "A viewer file is missing");
                self.report(&error, &[("stage", "viewer_file"), ("viewer_file", word)]);
            }
            return Ok(Answer::empty(404));
        };
        let words = FileWords {
            content_type: content_type_of(file),
            csp: VIEWER_CSP,
            cache_control: "no-store",
            entity_tag: None,
            is_same_origin_only: true,
        };
        Ok(Answer::whole(head, bytes.into(), &words))
    }

    async fn digest(&self, head: &Head, visit: &Visit, version: u32) -> Result<Answer> {
        let Some(digest) = self.digest_of(visit, version).await? else {
            return Ok(Answer::empty(404));
        };
        let text =
            serde_json::to_string(digest.as_ref()).map_err(|error| failed(&error.to_string()))?;
        let words = FileWords {
            content_type: content_type_of("digest.json"),
            csp: &self.file_csp,
            cache_control: "no-store",
            entity_tag: None,
            is_same_origin_only: true,
        };
        Ok(Answer::whole(head, text.into(), &words))
    }

    async fn artifact_file(
        &self,
        head: &Head,
        visit: &Visit,
        content: Served,
        file: &str,
    ) -> Result<Answer> {
        let content_type = content_type_of(file);
        let mut words = FileWords {
            content_type,
            csp: if content_type == PDF {
                &self.pdf_csp
            } else {
                &self.file_csp
            },
            cache_control: match content {
                Served::Version(_) => "private, max-age=31536000, immutable",
                Served::Original => "no-cache",
            },
            entity_tag: None,
            is_same_origin_only: false,
        };
        // Only a version is kept. A copy of a page can be taken again.
        let key = match content {
            Served::Original => None,
            Served::Version(version) => Some(CacheKey {
                token: visit.token.clone(),
                version,
                file: file.to_owned(),
            }),
        };
        let bytes = match key.as_ref().and_then(|key| self.cached(key)) {
            Some(bytes) => bytes,
            None => {
                let bytes = if visit.artifact.opens_files() {
                    let Some(handle) = visit.artifact.open(content, file).await? else {
                        return Ok(Answer::empty(404));
                    };
                    if key.is_none() {
                        words.entity_tag = entity_tag_of(handle.size(), handle.modified_ms());
                    }
                    if let Some(tag) = &words.entity_tag
                        && head.if_none_match.as_ref() == Some(tag)
                    {
                        return Ok(Answer::empty(304)
                            .with("etag", tag)
                            .with("cache-control", words.cache_control));
                    }
                    if is_sent_in_pieces(content_type, handle.size()) {
                        return Answer::pieces(head, handle, &words).await;
                    }
                    Some(handle.read(0, handle.size()).await?)
                } else {
                    visit.artifact.read(content, file).await?
                };
                let Some(bytes) = bytes.map(Bytes::from) else {
                    return Ok(Answer::empty(404));
                };
                if let Some(key) = key {
                    self.keep(visit, |state| state.remember(key, bytes.clone()));
                }
                bytes
            }
        };
        let bytes = if is_page(content_type) {
            with_board_height_reporter(&bytes, &self.origin).into()
        } else {
            bytes
        };
        Ok(Answer::whole(head, bytes, &words))
    }

    /// A kept file, which is now the one that was asked for last.
    fn cached(&self, key: &CacheKey) -> Option<Bytes> {
        let mut state = crate::lock(&self.state);
        let place = state.cache.get_index_of(key)?;
        let last = state.cache.len() - 1;
        state.cache.move_index(place, last);
        state.cache.get(key).cloned()
    }
}

/// Whether a file is read as it is sent. A page never is, up to the size one may have, because the height
/// reporter goes into it.
fn is_sent_in_pieces(content_type: &str, size: u64) -> bool {
    if is_page(content_type) {
        return size > MAX_ARTIFACT_FILE_BYTES;
    }
    is_media(content_type) || size > STREAM_THRESHOLD_BYTES
}

/// The page with the script that tells the viewer how high it is.
#[must_use]
pub fn with_board_height_reporter(html: &[u8], origin: &str) -> Vec<u8> {
    let html = String::from_utf8_lossy(html);
    before_body_end(&html, &board_height_reporter(origin, true)).into_bytes()
}
