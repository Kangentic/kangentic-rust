//! `TrelloAdapter`, and the links to a board.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use kangentic_shared_domain::js::compare_units;
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, FileAttachmentRef, ImportFetchInput,
    ImportFetchInputState, ImportFetchResult, Number,
};
use regex::Regex;

use super::client::{NOT_CONNECTED, TrelloBoard, TrelloClient};
use super::mapper::map_cards;
use crate::error::BoardError;
use crate::js::{pattern, trim};
use crate::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use crate::shared::mapping::extract_inline_image_urls;
use crate::shared::source_store::SourceUrlParser;

const DEFAULT_PAGE_SIZE: f64 = 100.0;

/// Reads a link to a board.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse,
    build_label: |board| format!("Trello board {board}"),
};

/// `parseTrelloUrl`: the board's short link.
fn parse(url: &str) -> Result<String, BoardError> {
    static BOARD: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^https?://(?:www\.)?trello\.com/b/([A-Za-z0-9]+)(?:[/?#]|$)"));
    BOARD
        .captures(trim(url))
        .map(|board| board[1].to_owned())
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid Trello board URL. Expected format: https://trello.com/b/<board_id>/<board_name>",
            )
        })
}

fn matches_search(issue: &ExternalIssue, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let mut searched = vec![
        issue.title.as_str(),
        issue.display_id.as_deref().unwrap_or_default(),
        &issue.state,
        issue.assignee.as_deref().unwrap_or_default(),
    ];
    searched.extend(issue.labels.iter().map(String::as_str));
    searched.join(" ").to_lowercase().contains(query)
}

/// `byBoardPosition`: list by list, and the card that changed last first.
fn by_board_position(left: &ExternalIssue, right: &ExternalIssue) -> Ordering {
    let order = |issue: &ExternalIssue| issue.state_order.map_or(0.0, Number::get);
    order(left)
        .total_cmp(&order(right))
        .then_with(|| compare_units(&right.updated_at, &left.updated_at))
}

/// `TrelloAdapter`
pub struct TrelloAdapter {
    trello: Arc<TrelloClient>,
}

impl TrelloAdapter {
    /// An adapter over this client.
    #[must_use]
    pub const fn new(trello: Arc<TrelloClient>) -> Self {
        Self { trello }
    }

    /// `boardIssues`: mapped once for each time the board is read.
    fn issues_of<'board>(&self, board: &'board TrelloBoard) -> &'board [ExternalIssue] {
        board.issues.get_or_init(|| {
            let now = self.trello.clock.now_ms();
            let mut issues = map_cards(&board.cards, &board.lists, &HashSet::new(), now);
            issues.sort_by(by_board_position);
            issues
        })
    }
}

#[async_trait]
impl BoardAdapter for TrelloAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Trello
    }

    fn display_name(&self) -> &'static str {
        "Trello"
    }

    fn icon(&self) -> &'static str {
        "trello"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let message = if self.trello.credential().await.is_none() {
            Some(NOT_CONNECTED.show())
        } else {
            let failure = self.trello.list_boards().await.err();
            failure.map(|error| error.to_string())
        };
        Ok(PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        })
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let page = input.page.get().max(1.0);
        let board = self
            .trello
            .load_board(&input.repository, page == 1.0)
            .await?;
        let category = match input.state {
            None | Some(ImportFetchInputState::All) => None,
            Some(ImportFetchInputState::Open) => Some(ExternalIssueStateCategory::Open),
            Some(ImportFetchInputState::Closed) => Some(ExternalIssueStateCategory::Closed),
        };
        let query = trim(input.search_query.as_deref().unwrap_or_default()).to_lowercase();
        let matching: Vec<&ExternalIssue> = self
            .issues_of(&board)
            .iter()
            .filter(|issue| category.is_none_or(|category| issue.state_category == category))
            .filter(|issue| matches_search(issue, &query))
            .collect();
        let per_page = if input.per_page > 0.0 {
            input.per_page.get()
        } else {
            DEFAULT_PAGE_SIZE
        };
        let start = (page - 1.0) * per_page;
        let shown = matching
            .iter()
            .skip(start as usize)
            .take(per_page as usize)
            .copied();
        let ids: Vec<String> = shown
            .clone()
            .map(|issue| issue.external_id.clone())
            .collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        Ok(ImportFetchResult {
            issues: shown
                .map(|issue| ExternalIssue {
                    already_imported: already_imported.contains(&issue.external_id),
                    ..issue.clone()
                })
                .collect(),
            total_count: Number::new(matching.len() as f64),
            has_next_page: start + per_page < matching.len() as f64,
        })
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images = extract_inline_image_urls(markdown_body, self.trello.clock.now_ms());
        let files = images.iter().map(|image| (&*image.url, &*image.filename));
        self.trello.download_all(files.collect()).await
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        let files = attachments.iter().map(|file| (&*file.url, &*file.filename));
        Some(Box::pin(self.trello.download_all(files.collect())))
    }

    fn resolve_label<'call>(
        &'call self,
        repository: &'call str,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async {
            Ok(self
                .trello
                .board_name(repository)
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(error = error.name(), "[trello/adapter] resolveLabel failed");
                    None
                }))
        }))
    }
}
