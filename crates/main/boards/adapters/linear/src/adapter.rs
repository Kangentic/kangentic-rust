//! `LinearAdapter`, and the links to a team.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use async_trait::async_trait;
use kangentic_shared_types::{
    ExternalSource, ImportFetchInput, ImportFetchResult, IssueTracker, Number,
};
use regex::Regex;

use super::client::LinearClient;
use super::mapper::map_issues;
use crate::answer::text;
use crate::error::{BoardError, ServiceError};
use crate::js::{pattern, trim};
use crate::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use crate::shared::connect_messages::not_connected_message;
use crate::shared::in_order::lock;
use crate::shared::network_error::{is_no_answer_status, network_code};
use crate::shared::source_store::SourceUrlParser;
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};

/// Reads a link to a team.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse,
    build_label: |team| format!("Linear team {team}"),
};

/// `parseLinearUrl`: the team's key.
fn parse(url: &str) -> Result<String, BoardError> {
    static TEAM: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^https?://linear\.app/[^/?#]+/team/([A-Za-z0-9]+)(?:[/?#]|$)"));
    TEAM.captures(url)
        .map(|team| team[1].to_uppercase())
        .ok_or_else(|| {
            BoardError::refusal(
                "Invalid Linear team URL. Expected format: https://linear.app/<workspace>/team/<KEY>",
            )
        })
}

/// `buildLinearTeamUrl`
pub(super) fn team_url(organization_url_key: &str, team_key: &str) -> String {
    format!("https://linear.app/{organization_url_key}/team/{team_key}/all")
}

/// `isLinearNoAnswer`: whether Linear said nothing about the issue itself. A code in small letters comes
/// from its sign-in server.
fn is_no_answer(error: &ServiceError) -> bool {
    let code = error.code.as_deref().unwrap_or_default();
    let is_sign_in_code =
        !code.is_empty() && code.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'_'));
    is_no_answer_status(error.status)
        || matches!(code, "AUTHENTICATION_ERROR" | "FORBIDDEN" | "RATELIMITED")
        || (error.status == 400 && is_sign_in_code)
}

type StateOrder = Arc<HashMap<String, usize>>;

/// `LinearAdapter`
pub struct LinearAdapter {
    linear: Arc<LinearClient>,
    /// The place of each state on a team's board, by the team's key.
    state_orders: Mutex<HashMap<String, StateOrder>>,
}

impl LinearAdapter {
    /// An adapter over this client.
    #[must_use]
    pub fn new(linear: Arc<LinearClient>) -> Self {
        Self {
            linear,
            state_orders: Mutex::default(),
        }
    }

    async fn state_order_for(
        &self,
        team_key: &str,
        refresh: bool,
    ) -> Result<StateOrder, BoardError> {
        let cached = lock(&self.state_orders).get(team_key).cloned();
        if let Some(cached) = cached.filter(|_| !refresh) {
            return Ok(cached);
        }
        let team = self.linear.team(team_key).await?.ok_or_else(|| {
            BoardError::refusal(format!(
                "No Linear team with key {team_key} is visible to this sign-in."
            ))
        })?;
        let ids = team.state_ids.into_iter().enumerate();
        let order: StateOrder = Arc::new(ids.map(|(place, id)| (id, place)).collect());
        lock(&self.state_orders).insert(team_key.to_owned(), order.clone());
        Ok(order)
    }

    async fn title_of(&self, link: &ParsedIssueLink) -> Result<IssueLookupResult, BoardError> {
        let workspace = link.repository.as_deref().filter(|name| !name.is_empty());
        let (IssueTracker::Linear, Some(workspace)) = (link.tracker, workspace) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let credential = self.linear.credential().await;
        let is_signed_in = credential.is_some_and(|credential| {
            credential.organization_url_key.to_lowercase() == workspace.to_lowercase()
        });
        if !is_signed_in {
            return Ok(IssueLookupResult::Unavailable);
        }
        match self.linear.issue_title(&link.issue_id).await {
            Ok(Some(title)) => Ok(IssueLookupResult::Found { title }),
            Ok(None) => Ok(IssueLookupResult::NotFound),
            Err(error)
                if error.is_refusal()
                    || error.service().is_some_and(is_no_answer)
                    || network_code(&error).is_some() =>
            {
                Ok(IssueLookupResult::Unavailable)
            }
            Err(error) => Err(error),
        }
    }

    async fn name_of(&self, team_key: &str) -> Option<String> {
        match self.linear.team(team_key).await {
            Ok(team) => team
                .map(|team| trim(&team.name).to_owned())
                .filter(|name| !name.is_empty()),
            Err(error) => {
                tracing::warn!(error = error.name(), "[linear/adapter] resolveLabel failed");
                None
            }
        }
    }
}

#[async_trait]
impl BoardAdapter for LinearAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Linear
    }

    fn display_name(&self) -> &'static str {
        "Linear"
    }

    fn icon(&self) -> &'static str {
        "linear"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let message = if self.linear.credential().await.is_none() {
            Some(not_connected_message("Linear").show())
        } else {
            let failure = self.linear.check_viewer().await.err();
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
        let team_key = &input.repository;
        let state_order = self.state_order_for(team_key, input.page <= 1.0).await?;
        let page = self
            .linear
            .list_issues(team_key, input.page, input.per_page, input.since.as_deref())
            .await?;
        let ids: Vec<String> = page.issues.iter().map(|issue| text(&issue["id"])).collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let now = self.linear.account.clock.now_ms();
        let issues = map_issues(&page.issues, &state_order, &already_imported, now)?;
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page: page.has_next_page,
        })
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        self.linear.download_inline_images(markdown_body).await
    }

    fn resolve_label<'call>(
        &'call self,
        repository: &'call str,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async { Ok(self.name_of(repository).await) }))
    }

    fn keep_sign_in_alive(&self, now: Option<i64>) -> Supported<'_, ()> {
        let now = now.unwrap_or_else(|| self.linear.account.clock.now_ms());
        Some(Box::pin(self.linear.keep_sign_in_alive(now)))
    }

    fn get_issue<'call>(
        &'call self,
        link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        Some(Box::pin(self.title_of(link)))
    }
}
