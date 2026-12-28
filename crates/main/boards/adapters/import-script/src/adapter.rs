//! `ImportScriptAdapter`

use std::sync::Arc;

use async_trait::async_trait;
use jiff::tz::TimeZone;
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, ImportFetchInput, ImportFetchResult,
    Number,
};

use super::parse_output::{ScriptImportItem, parse_script_output};
use super::runner::{
    LocalScripts, ScriptHosts, ScriptRun, TIME_LIMIT, run_local, run_on_host, stderr_tail_lines,
};
use crate::error::BoardError;
use crate::js::{to_iso_string, trim};
use crate::outside::Clock;
use crate::shared::adapter::{
    BoardAdapter, Downloads, FindImported, PrerequisiteResult, SourceProject, Supported,
    look_up_imported,
};
use crate::shared::recent::Recent;
use crate::shared::source_store::SourceUrlParser;

/// Takes the script as it was typed. Its first line is the name of the source.
pub const URL_PARSER: SourceUrlParser = SourceUrlParser {
    parse: |script| Ok(trim(script).to_owned()),
    build_label: |script| first_line_of(script).to_owned(),
};

/// `firstLineOf`
pub(super) fn first_line_of(script: &str) -> &str {
    let mut lines = script.split('\n').map(trim);
    lines.find(|line| !line.is_empty()).unwrap_or(script)
}

/// `ImportScriptAdapter`
#[derive(Clone)]
pub struct ImportScriptAdapter {
    local: Arc<dyn LocalScripts>,
    hosts: Arc<dyn ScriptHosts>,
    clock: Arc<dyn Clock>,
    recent: Arc<Recent<Vec<ScriptImportItem>>>,
}

fn require_project(project: Option<&SourceProject>) -> Result<&SourceProject, BoardError> {
    project.ok_or_else(|| BoardError::refusal("No project is open."))
}

async fn run(
    local: Arc<dyn LocalScripts>,
    hosts: Arc<dyn ScriptHosts>,
    zone: TimeZone,
    script: String,
    folder: String,
) -> Result<Vec<ScriptImportItem>, BoardError> {
    let result = match hosts.host_of(&folder) {
        Some(host) => run_on_host(&*hosts, host, &script).await?,
        None => run_local(&*local, &script, &folder).await?,
    };
    let refusal = match result {
        ScriptRun::Ended {
            code: Some(0),
            stdout,
            ..
        } => return parse_script_output(&stdout, &zone),
        ScriptRun::Ended { code, stderr, .. } => {
            let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
            let reason = stderr_tail_lines(&stderr);
            let space = if reason.is_empty() { "" } else { " " };
            format!("Script exited with code {code}.{space}{reason}")
        }
        ScriptRun::TimedOut => {
            format!(
                "The script did not finish within {} s.",
                TIME_LIMIT.as_secs()
            )
        }
        ScriptRun::Refused(refusal) => refusal,
        ScriptRun::NotStarted(error) => {
            return Err(BoardError::Other(format!(
                "The script could not start: {error}"
            )));
        }
    };
    Err(BoardError::Refusal(refusal))
}

impl ImportScriptAdapter {
    /// An adapter over these programs and hosts.
    #[must_use]
    pub fn new(
        local: Arc<dyn LocalScripts>,
        hosts: Arc<dyn ScriptHosts>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            local,
            hosts,
            clock,
            recent: Arc::default(),
        }
    }

    /// `runScript`. A fetch always runs the script. The look at its ids after that takes the same run.
    async fn items(
        &self,
        repository: &str,
        project: Option<&SourceProject>,
        reuses_recent_run: bool,
    ) -> Result<Arc<Vec<ScriptImportItem>>, BoardError> {
        let folder = require_project(project)?.path.clone();
        let script = trim(repository).to_owned();
        if script.is_empty() {
            return Err(BoardError::refusal("No script to run."));
        }
        let key = format!("{folder}\0{script}");
        let (local, hosts) = (self.local.clone(), self.hosts.clone());
        let run = run(local, hosts, self.clock.zone(), script, folder);
        if reuses_recent_run {
            self.recent.get_or_read(&key, run).await
        } else {
            self.recent.read(&key, run).await
        }
    }

    fn to_issue(
        &self,
        item: &ScriptImportItem,
        fetched_at: &str,
        already_imported: bool,
    ) -> ExternalIssue {
        ExternalIssue {
            external_id: item.id.clone(),
            external_source: self.id().into(),
            external_url: String::new(),
            title: item.title.clone(),
            body: item.body.clone(),
            labels: item.labels.clone(),
            assignee: None,
            state: String::new(),
            state_category: ExternalIssueStateCategory::Open.into(),
            work_item_type: None,
            display_id: Some(item.id.clone()),
            priority: None,
            due_date: None,
            state_order: None,
            created_at: item.updated_at.clone().unwrap_or_default(),
            updated_at: item
                .updated_at
                .clone()
                .unwrap_or_else(|| fetched_at.to_owned()),
            already_imported,
            attachment_count: Number::ZERO,
            file_attachments: None,
        }
    }
}

#[async_trait]
impl BoardAdapter for ImportScriptAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Script
    }

    fn display_name(&self) -> &'static str {
        "Script"
    }

    fn icon(&self) -> &'static str {
        "terminal"
    }

    async fn check_prerequisites(
        &self,
        _repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        Ok(PrerequisiteResult {
            cli_ok: true,
            auth_ok: true,
            message: None,
        })
    }

    /// Everything is on the first page.
    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        if input.page > 1.0 {
            return Ok(ImportFetchResult {
                issues: Vec::new(),
                total_count: Number::ZERO,
                has_next_page: false,
            });
        }
        let items = self.items(&input.repository, project, false).await?;
        let ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
        let already_imported = look_up_imported(find_already_imported, self.id(), ids).await?;
        let fetched_at = to_iso_string(self.clock.now_ms()).unwrap_or_default();
        let issues: Vec<ExternalIssue> = items
            .iter()
            .map(|item| self.to_issue(item, &fetched_at, already_imported.contains(&item.id)))
            .collect();
        Ok(ImportFetchResult {
            total_count: Number::new(issues.len() as f64),
            issues,
            has_next_page: false,
        })
    }

    fn list_external_ids<'call>(
        &'call self,
        _source: ExternalSource,
        repository: &'call str,
        project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        Some(Box::pin(async move {
            let items = self.items(repository, project, true).await?;
            Ok(items.iter().map(|item| item.id.clone()).collect())
        }))
    }

    /// A script's items have no images of their own.
    async fn download_images(&self, _markdown_body: &str) -> Result<Downloads, BoardError> {
        Ok(Downloads::default())
    }
}
