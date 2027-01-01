//! The page in an agent's own browser, as an artifact's original or as a design kit.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_browser_sessions::drive::pane_driver::DriveRefusal;
use kangentic_shared_content::artifacts::canvas_manifest::PAGE_ENTRY_FILE;
use kangentic_shared_content::artifacts::local_artifacts::{
    MAX_ARTIFACT_FILE_BYTES, UNNAMED_ORIGINAL, clean_artifact_name,
};
use kangentic_shared_domain::browser::is_design_agent_browser_owner;
use kangentic_shared_types::LocalArtifactOriginalKind;
use serde_json::Value;
use url::Url;

use super::brought::{OriginalInput, link_board_manifest};
use crate::design_kit::PageKit;
use crate::page::live_page::PageFiles;
use crate::page::page_copy::{
    SerializedPage, inline_files, kit_from_page, serialize_kit_script, serialize_page_script,
};
use crate::store::ArtifactFileInput;

/// What a capture says when it had to open the page itself, because nobody saw that page.
pub const CAPTURE_OPENED_PAGE_NOTE: &str = "No page was open, so this tool opened one and captured it as soon as it loaded. Check that the capture shows the screen you want and not a loading state. If it does not, get the page to that screen and call this tool again.";

const PAGE_NOT_SAVED: &str = "page-not-saved";

/// What a page answered, and what is needed to copy its files once an agent may drive it again.
pub struct PaneAnswer {
    /// The value, or why the script gave none.
    pub evaluated: Result<Value, String>,
    pub url: String,
    pub files: Arc<dyn PageFiles>,
    /// What the driver has to say to the agent beside it.
    pub note: Option<&'static str>,
}

/// The browser of the agent that asks.
#[async_trait]
pub trait CallerBrowser: Send + Sync {
    /// Whose browser it is, as [`kangentic_shared_domain::browser`] writes it.
    fn owner(&self) -> Option<&str>;

    /// Runs a script in the page, which leaves the page to the user.
    async fn read(&self, script: String) -> Result<PaneAnswer, DriveRefusal>;

    /// Opens a page for the agent's own work. The note is what the opener has to say about it.
    async fn open(&self) -> Result<Option<&'static str>, DriveRefusal>;
}

/// Something that was captured, and what its agent has to know about it.
#[derive(Clone)]
pub struct Captured<Held> {
    pub held: Held,
    pub note: Option<String>,
}

/// What the agent has to know, as one text. `None` when there is nothing.
fn one_note(notes: [Option<&str>; 3]) -> Option<String> {
    let given = notes.into_iter().flatten().filter(|note| !note.is_empty());
    Some(given.collect::<Vec<_>>().join(" ")).filter(|note| !note.is_empty())
}

/// A page that was read and is not one to save. The note goes with it, because this answer takes the capture's place.
fn not_saved(detail: &str, note: Option<&String>) -> DriveRefusal {
    let detail = note.map_or_else(|| detail.to_owned(), |note| format!("{detail} {note}"));
    DriveRefusal::new(PAGE_NOT_SAVED, detail)
}

/// `readOwnPage(request, script)`. The hidden page of a Design agent closes at the end of each turn, so the
/// first capture of a turn opens it.
async fn read_own_page(
    browser: &dyn CallerBrowser,
    script: String,
) -> Result<(PaneAnswer, Option<String>), DriveRefusal> {
    let refusal = match browser.read(script.clone()).await {
        Ok(answer) => {
            let note = one_note([answer.note, None, None]);
            return Ok((answer, note));
        }
        Err(refusal) => refusal,
    };
    let may_open = browser.owner().is_some_and(is_design_agent_browser_owner);
    if refusal.kind != "no-pane-open" || !may_open {
        return Err(refusal);
    }
    let opened = browser.open().await?;
    let answer = browser.read(script).await?;
    let note = one_note([Some(CAPTURE_OPENED_PAGE_NOTE), opened, answer.note]);
    Ok((answer, note))
}

/// A page of the web that was handed over.
struct OwnPage {
    address: Url,
    page: SerializedPage,
    files: Arc<dyn PageFiles>,
    note: Option<String>,
}

async fn own_page(
    browser: &dyn CallerBrowser,
    script: String,
    no_page: &str,
) -> Result<OwnPage, DriveRefusal> {
    let (answer, note) = read_own_page(browser, script).await?;
    let address = Url::parse(&answer.url).ok();
    let Some(address) = address.filter(|address| matches!(address.scheme(), "http" | "https"))
    else {
        return Err(not_saved(no_page, note.as_ref()));
    };
    let read = answer
        .evaluated
        .and_then(|value| SerializedPage::read(value).ok_or_else(String::new));
    let page = read.map_err(|error| {
        let reason = if error.is_empty() {
            ".".to_owned()
        } else {
            format!(": {error}")
        };
        let detail = format!("The page in your browser could not be read{reason}");
        not_saved(&detail, note.as_ref())
    })?;
    Ok(OwnPage {
        address,
        page,
        files: answer.files,
        note,
    })
}

/// A design kit, and the page it is of.
#[derive(Clone)]
pub struct PaneKit {
    pub url: String,
    pub kit: PageKit,
}

/// `kitFromPane(request, selectors)`
///
/// # Errors
/// When the agent has no page of the web open, or it cannot be read.
pub async fn kit_from_pane(
    browser: &dyn CallerBrowser,
    selectors: &[String],
) -> Result<Captured<PaneKit>, DriveRefusal> {
    let no_page = "Your browser shows no web page. Open the app's page in it first (kangentic_browser_open_pane), served from the current code.";
    let own = own_page(browser, serialize_kit_script(selectors), no_page).await?;
    let kit = kit_from_page(&*own.files, &own.page).await;
    Ok(Captured {
        held: PaneKit {
            url: own.address.into(),
            kit,
        },
        note: own.note,
    })
}

/// `originalFromPane(request)`
///
/// # Errors
/// When the agent has no page of the web open, or it cannot be saved.
pub async fn original_from_pane(
    browser: &dyn CallerBrowser,
) -> Result<Captured<OriginalInput>, DriveRefusal> {
    let no_page = "Your browser shows no web page. Open the app's page in it first (kangentic_browser_open_pane), or pass path to a screenshot of the app.";
    let own = own_page(browser, serialize_page_script(""), no_page).await?;
    let html = inline_files(&*own.files, &own.page).await;
    if html.len() as u64 > MAX_ARTIFACT_FILE_BYTES {
        let detail = "That page is larger than 25 MB. Pass path to a screenshot of it instead.";
        return Err(not_saved(detail, own.note.as_ref()));
    }
    let name = clean_artifact_name(&own.page.title)
        .or_else(|| clean_artifact_name(own.address.host_str().unwrap_or_default()))
        .unwrap_or_else(|| UNNAMED_ORIGINAL.to_owned());
    let manifest = link_board_manifest(&name, Some(own.page.width.get()))
        .map_err(|error| DriveRefusal::new(PAGE_NOT_SAVED, error.to_string()))?;
    let files = vec![ArtifactFileInput::bytes(PAGE_ENTRY_FILE, html), manifest];
    Ok(Captured {
        held: OriginalInput {
            url: Some(own.address.into()),
            captured: true,
            ..OriginalInput::new(name, LocalArtifactOriginalKind::Web, files)
        },
        note: own.note,
    })
}
