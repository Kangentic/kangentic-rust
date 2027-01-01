//! A link as an artifact: its page is opened where nobody sees it, and copied. A link that does not open saves
//! nothing.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::escape_html::escape_html;
use kangentic_i18n::t;
use kangentic_shared_content::artifacts::canvas_manifest::PAGE_ENTRY_FILE;
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, UNNAMED_ORIGINAL, clean_artifact_name,
};
use kangentic_shared_domain::js::{decode_uri_component, trim};
use kangentic_shared_types::LocalArtifactOriginalKind;
use serde_json::Value;
use tokio::time::{Instant, sleep};
use url::Url;

use super::brought::{OriginalInput, link_board_manifest};
use super::claude::{
    ClaudeLayoutAssumption, ClaudeLayoutReports, check_claude_shell, claude_artifact_frame,
    claude_artifact_name,
};
use super::claude_canvas::original_from_claude_canvas;
use super::file::wrapper_page;
use crate::error::{Result, refused};
use crate::page::live_page::{
    LivePage, PageFrame, SnapshotPage, SnapshotPages, SnapshotRequest, frame_below,
    on_snapshot_page,
};
use crate::page::page_copy::saved_frame;
use crate::pictures::{PicturePngs, PicturePurpose};
use crate::store::ArtifactFileInput;

/// How long a page is given to draw once it is loaded.
const SETTLE: Duration = Duration::from_millis(1500);
const FIGMA_SETTLE: Duration = Duration::from_secs(6);
const CLAUDE_FRAME_WAIT: Duration = Duration::from_secs(10);
/// How long a page of claude.ai may hold no frame before it holds none.
const CLAUDE_NO_FRAME: Duration = Duration::from_secs(1);
const CLAUDE_FRAME_POLL: Duration = Duration::from_millis(250);
const CLAUDE_WARM_UP_PATH: &str = "/_warmup";
pub const FIGMA_PICTURE_FILE: &str = "figma.png";

// The page runs these, so they stay JavaScript.
/// Where a page landed, how it answered, and whether it asks for a password.
pub const PAGE_ANSWER_SCRIPT: &str = include_str!("../scripts/page-answer.js").trim_ascii_end();
pub const FRAME_ADDRESSES_SCRIPT: &str =
    "[...document.querySelectorAll('iframe')].map((frame) => frame.src)";

/// What became of a link.
#[derive(Clone)]
pub enum LinkOriginal {
    Opened(OriginalInput),
    Unopened,
}

/// `linkKind(rawUrl)`
///
/// # Errors
/// When it is no address of the web.
pub fn link_kind(raw_url: &str) -> Result<(Url, LocalArtifactOriginalKind)> {
    let url = Url::parse(trim(raw_url)).ok();
    let Some(url) = url.filter(|url| matches!(url.scheme(), "http" | "https")) else {
        return refused("That is not a web address.");
    };
    let host = url.host_str().unwrap_or_default().to_lowercase();
    let kind = if is_host_or_subdomain(&host, "figma.com") {
        LocalArtifactOriginalKind::Figma
    } else if is_host_or_subdomain(&host, "claude.ai") {
        LocalArtifactOriginalKind::Claude
    } else {
        LocalArtifactOriginalKind::Web
    };
    Ok((url, kind))
}

fn is_host_or_subdomain(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|before| before.is_empty() || before.ends_with('.'))
}

/// `isClaudeContentHost(hostname)`: where claude.ai keeps the pages of artifacts.
#[must_use]
pub fn is_claude_content_host(host: &str) -> bool {
    is_host_or_subdomain(&host.to_lowercase(), "claudeusercontent.com")
}

fn is_claude_content(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    is_claude_content_host(url.host_str().unwrap_or_default()).then_some(url)
}

/// `findClaudeContentFrame(main)`. The page claude.ai warms up with is blank, and is never the one.
async fn find_claude_content_frame(main: &dyn PageFrame) -> Result<Option<Arc<dyn PageFrame>>> {
    let is_it =
        |url: &str| is_claude_content(url).is_some_and(|url| url.path() != CLAUDE_WARM_UP_PATH);
    frame_below(main, is_it).await
}

/// `figmaOriginal(url, picture, pageTitle)`: the picture of a Figma file, or a page that says what comes next.
///
/// # Errors
/// Never: a manifest always has a JSON form.
pub fn figma_original(
    url: &Url,
    picture: Option<Vec<u8>>,
    page_title: &str,
) -> Result<OriginalInput> {
    static TITLE_ENDING: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"\s*[|\u2013-]\s*Figma\s*$", "i"));
    let from_path = || {
        let part = url
            .path()
            .split('/')
            .rfind(|part| !part.is_empty())
            .unwrap_or_default();
        let part = decode_uri_component(part).unwrap_or_else(|| part.to_owned());
        clean_artifact_name(&part.replace('-', " "))
    };
    let name = clean_artifact_name(&TITLE_ENDING.replace(page_title, ""))
        .or_else(from_path)
        .unwrap_or_else(|| "Figma file".to_owned());
    let mut files = Vec::new();
    let body = if let Some(picture) = picture.filter(|picture| !picture.is_empty()) {
        files.push(ArtifactFileInput::bytes(FIGMA_PICTURE_FILE, picture));
        format!(r#"<img src="{FIGMA_PICTURE_FILE}" alt="">"#)
    } else {
        let link = t!("Figma file: {address}", address = url.as_str());
        let next_step = t!(
            "{editButton} asks the agent to rebuild it from Figma.",
            editButton = t!("Edit")
        );
        format!(
            r#"<div class="link">{}<br><br>{}</div>"#,
            escape_html(&link),
            escape_html(&next_step)
        )
    };
    files.push(ArtifactFileInput::bytes(
        PAGE_ENTRY_FILE,
        wrapper_page(&name, &body),
    ));
    files.push(link_board_manifest(&name, None)?);
    Ok(OriginalInput {
        url: Some(url.to_string()),
        ..OriginalInput::new(name, LocalArtifactOriginalKind::Figma, files)
    })
}

/// `url.host`: with the port, when it is not the usual one.
fn host_of(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    url.port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"))
}

/// `keptThePath(link, landed)`
fn kept_the_path(link: &Url, landed: &Url) -> bool {
    let link_path = link.path().trim_end_matches('/');
    if link_path.is_empty() {
        return host_of(landed) == host_of(link) && landed.path() == link.path();
    }
    format!("{}/", landed.path()).contains(&format!("{link_path}/"))
}

/// `comesBackTo(link, landed)`: whether the page names the link as the place to go to next.
fn comes_back_to(link: &Url, landed: &Url) -> bool {
    let host = host_of(link);
    let has_path = link.path().len() > 1;
    landed
        .query_pairs()
        .any(|(_, value)| value.contains(&host) || (has_path && value.contains(link.path())))
}

/// Whether a link opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageJudgement {
    Opened,
    /// It asks for a password, which its own page may do.
    Unsure,
    Unopened,
}

/// `judgePage(guest, link)`: a page that answers with an error, or with a sign-in, did not open.
pub async fn judge_page(page: &dyn LivePage, link: &Url) -> PageJudgement {
    let Ok(answer) = page.main_frame().evaluate(PAGE_ANSWER_SCRIPT).await else {
        return PageJudgement::Opened;
    };
    if answer["status"]
        .as_f64()
        .is_some_and(|status| status >= 400.0)
    {
        return PageJudgement::Unopened;
    }
    let asks_for_password = answer["asksForPassword"] == Value::Bool(true);
    let landed = answer["address"]
        .as_str()
        .and_then(|address| Url::parse(address).ok());
    if let Some(landed) = landed.filter(|landed| !kept_the_path(link, landed))
        && (comes_back_to(link, &landed) || (asks_for_password && link.path().len() > 1))
    {
        return PageJudgement::Unopened;
    }
    if asks_for_password {
        PageJudgement::Unsure
    } else {
        PageJudgement::Opened
    }
}

/// A link to copy, and the task it is for.
#[derive(Debug, Clone)]
pub struct LinkRequest {
    pub project_id: String,
    pub task_id: String,
    pub url: Url,
    pub kind: LocalArtifactOriginalKind,
}

/// Copies links. The app makes one and shares it, so that a change to claude.ai's page is reported once.
pub struct LinkOriginals {
    pages: Arc<dyn SnapshotPages>,
    pngs: PicturePngs,
    layout: ClaudeLayoutReports,
}

impl LinkOriginals {
    #[must_use]
    pub const fn new(
        pages: Arc<dyn SnapshotPages>,
        pngs: PicturePngs,
        layout: ClaudeLayoutReports,
    ) -> Self {
        Self {
            pages,
            pngs,
            layout,
        }
    }

    /// `originalFromAnyLink(input)`
    ///
    /// # Errors
    /// When the page cannot be opened or read.
    pub async fn original_from_link(&self, link: &LinkRequest) -> Result<LinkOriginal> {
        let request = SnapshotRequest {
            project_id: link.project_id.clone(),
            owner_key: link.task_id.clone(),
            url: link.url.to_string(),
        };
        on_snapshot_page(&*self.pages, request, |page| async move {
            if link.kind == LocalArtifactOriginalKind::Figma {
                self.figma(&*page, link).await
            } else {
                self.page(&*page, link).await
            }
        })
        .await
    }

    /// `originalFromFigma(input)`. A picture that did not come leaves a weak copy.
    async fn figma(&self, page: &dyn SnapshotPage, link: &LinkRequest) -> Result<LinkOriginal> {
        sleep(SETTLE).await;
        if judge_page(page, &link.url).await == PageJudgement::Unopened {
            return Ok(LinkOriginal::Unopened);
        }
        sleep(FIGMA_SETTLE - SETTLE).await;
        let image = Arc::new(page.capture(None).await?);
        let picture = self.pngs.png(&image, PicturePurpose::LinkOriginal).await?;
        let picture = Some(picture).filter(|picture| !picture.is_empty());
        let judged = judge_page(page, &link.url).await;
        if judged == PageJudgement::Unopened {
            return Ok(LinkOriginal::Unopened);
        }
        let provisional = judged == PageJudgement::Unsure || picture.is_none();
        let original = figma_original(&link.url, picture, &page.title().await)?;
        Ok(LinkOriginal::Opened(OriginalInput {
            provisional,
            ..original
        }))
    }

    /// `originalFromLink(input)`
    async fn page(&self, page: &dyn SnapshotPage, link: &LinkRequest) -> Result<LinkOriginal> {
        sleep(SETTLE).await;
        let judged = judge_page(page, &link.url).await;
        if judged == PageJudgement::Unopened {
            return Ok(LinkOriginal::Unopened);
        }
        let is_claude = link.kind == LocalArtifactOriginalKind::Claude;
        let mut frame = page.main_frame();
        if is_claude {
            let Some(content) = self.claude_content_frame(page).await? else {
                return Ok(LinkOriginal::Unopened);
            };
            frame = content;
            if let Some(canvas) = original_from_claude_canvas(page, &frame, &self.layout).await? {
                let mut name = canvas.title.as_deref().and_then(clean_artifact_name);
                if name.is_none() {
                    name = clean_artifact_name(&page.title().await);
                }
                let name = name.unwrap_or_else(|| UNNAMED_ORIGINAL.to_owned());
                return Ok(LinkOriginal::Opened(OriginalInput {
                    url: Some(link.url.to_string()),
                    ..OriginalInput::new(name, link.kind, canvas.files)
                }));
            }
            check_claude_shell(page, &*frame, &self.layout).await;
            frame = claude_artifact_frame(frame).await?;
        }
        let copy = saved_frame(&*page.files(), &*frame, "").await?;
        if copy.html.len() as u64 > MAX_ARTIFACT_FILE_BYTES {
            return refused("That page is larger than 25 MB.");
        }
        let shown_name = if is_claude {
            claude_artifact_name(&copy.title, &page.title().await)
        } else {
            clean_artifact_name(&copy.title)
        };
        let name = shown_name
            .or_else(|| clean_artifact_name(link.url.host_str().unwrap_or_default()))
            .unwrap_or_else(|| UNNAMED_ORIGINAL.to_owned());
        let files = vec![
            ArtifactFileInput::bytes(PAGE_ENTRY_FILE, copy.html),
            link_board_manifest(&name, None)?,
        ];
        Ok(LinkOriginal::Opened(OriginalInput {
            url: Some(link.url.to_string()),
            provisional: judged == PageJudgement::Unsure,
            ..OriginalInput::new(name, link.kind, files)
        }))
    }

    /// `claudeContentFrame(guest)`: waits for the frame while the page has one on the way.
    async fn claude_content_frame(
        &self,
        page: &dyn SnapshotPage,
    ) -> Result<Option<Arc<dyn PageFrame>>> {
        let main = page.main_frame();
        let started = Instant::now();
        let mut last_held = started;
        let mut holds_frame = false;
        while started.elapsed() < CLAUDE_FRAME_WAIT {
            // A page that loads again cannot list its frames for a moment. The next look can.
            if let Ok(Some(frame)) = find_claude_content_frame(&*main).await {
                sleep(SETTLE).await;
                return Ok(Some(frame));
            }
            let held = holds_claude_frame(&*main).await;
            holds_frame = held.unwrap_or(holds_frame);
            if held != Some(false) {
                last_held = Instant::now();
            } else if last_held.elapsed() >= CLAUDE_NO_FRAME {
                return Ok(None);
            }
            sleep(CLAUDE_FRAME_POLL).await;
        }
        if holds_frame && !page.is_destroyed() {
            self.layout
                .report(ClaudeLayoutAssumption::ContentFrameTimeout);
        }
        Ok(None)
    }
}

/// `holdsClaudeFrame(main)`. `None` when the page does not answer.
async fn holds_claude_frame(main: &dyn PageFrame) -> Option<bool> {
    let addresses = main.evaluate(FRAME_ADDRESSES_SCRIPT).await.ok()?;
    let mut addresses = addresses
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    Some(addresses.any(|address| is_claude_content(address).is_some()))
}
