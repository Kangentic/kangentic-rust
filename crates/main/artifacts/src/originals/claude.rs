//! The page claude.ai shows an artifact in: the frame that is the artifact, its name, and a report when the page
//! is not built as this code knows it.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use crate::artifacts::domain_report::MessageReports;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_content::artifacts::local_artifacts::clean_artifact_name;
use kangentic_shared_domain::js::trim;
use serde_json::Value;

use crate::error::Result;
use crate::lock;
use crate::page::live_page::{LivePage, PageFrame, within};

/// The title of the page around an artifact, which is no name of it.
const SHELL_TITLE: &str = "Claude User Content";
const SHELL_ANSWER_TIMEOUT: Duration = Duration::from_secs(5);

/// Whether a page is nothing but one frame that fills it. claude.ai's page runs it, so it stays JavaScript.
pub const HOLDS_ONLY_A_FRAME_SCRIPT: &str =
    include_str!("../scripts/holds-only-a-frame.js").trim_ascii_end();
/// Whether claude.ai's page holds the artifact in a way [`HOLDS_ONLY_A_FRAME_SCRIPT`] does not see.
pub const HOLDS_ANOTHER_FRAME_SCRIPT: &str =
    include_str!("../scripts/holds-another-frame.js").trim_ascii_end();

/// What this code takes for given about claude.ai's page, and found otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ClaudeLayoutAssumption {
    ContentFrameTimeout,
    CanvasWithoutBoards,
    NoBoardRead,
    BoardsMissing,
    ShellLayout,
}

impl ClaudeLayoutAssumption {
    const fn as_str(self) -> &'static str {
        match self {
            Self::ContentFrameTimeout => "content_frame_timeout",
            Self::CanvasWithoutBoards => "canvas_without_boards",
            Self::NoBoardRead => "no_board_read",
            Self::BoardsMissing => "boards_missing",
            Self::ShellLayout => "shell_layout",
        }
    }
}

/// Tells each of them once. The app makes one of these and shares it.
pub struct ClaudeLayoutReports {
    reports: Arc<dyn MessageReports>,
    sent: Mutex<HashSet<ClaudeLayoutAssumption>>,
}

impl ClaudeLayoutReports {
    #[must_use]
    pub fn new(reports: Arc<dyn MessageReports>) -> Self {
        Self {
            reports,
            sent: Mutex::default(),
        }
    }

    /// `reportClaudeLayout(assumption)`. Only one that was sent counts, so one made while reporting is off is
    /// made again.
    pub fn report(&self, assumption: ClaudeLayoutAssumption) {
        if lock(&self.sent).contains(&assumption) {
            return;
        }
        let name = assumption.as_str().to_owned();
        let was_sent = self.reports.report_message(
            "claude.ai artifact page was not laid out as expected",
            [("layout_assumption".to_owned(), name.clone())].into(),
            vec!["claude-artifact-layout".to_owned(), name],
        );
        if was_sent {
            lock(&self.sent).insert(assumption);
        }
    }
}

/// `claudeArtifactFrame(content)`: an HTML artifact is a frame that fills claude.ai's page, and a React one is
/// drawn in that page itself.
///
/// # Errors
/// When the page is gone.
pub async fn claude_artifact_frame(content: Arc<dyn PageFrame>) -> Result<Arc<dyn PageFrame>> {
    let frames = content.children().await?;
    let [inner] = frames.as_slice() else {
        return Ok(content);
    };
    if inner.url() != "about:srcdoc" {
        return Ok(content);
    }
    let holds_only_it = content.evaluate(HOLDS_ONLY_A_FRAME_SCRIPT).await?;
    Ok(if holds_only_it == Value::Bool(true) {
        Arc::clone(inner)
    } else {
        content
    })
}

/// `claudeArtifactName(pageTitle, guest)`: the artifact's own title, or else the tab's.
#[must_use]
pub fn claude_artifact_name(page_title: &str, tab_title: &str) -> Option<String> {
    static ENDING: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\s+-\s+Claude\s*$", ""));
    let own_title = Some(page_title).filter(|title| trim(title) != SHELL_TITLE);
    own_title
        .and_then(clean_artifact_name)
        .or_else(|| clean_artifact_name(&ENDING.replace(tab_title, "")))
}

/// `checkClaudeShell(guest, content, report)`
pub(super) async fn check_claude_shell(
    page: &dyn LivePage,
    content: &dyn PageFrame,
    layout: &ClaudeLayoutReports,
) {
    let answer = within(
        SHELL_ANSWER_TIMEOUT,
        content.evaluate(HOLDS_ANOTHER_FRAME_SCRIPT),
    )
    .await;
    if answer == Some(Value::Bool(true)) && !page.is_destroyed() {
        layout.report(ClaudeLayoutAssumption::ShellLayout);
    }
}
