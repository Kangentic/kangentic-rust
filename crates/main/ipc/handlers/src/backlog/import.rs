//! `IPC.BACKLOG_IMPORT_*`: issues of other services become items of the backlog.

use std::collections::HashSet;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::shared::priority_scale::{
    priority_index_for_name, priority_scale_from,
};
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, DownloadedAttachment, FindImported, PreparedSource, SourceProject,
};
use kangentic_boards_shared::shared::source_store::ImportSourceStore;
use kangentic_db_repositories::{NewAttachment, RemoteItemCacheRepository};
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AppConfigBacklogPriority, BacklogImportSourcesAddInput, BacklogImportSourcesUpdateInput,
    BacklogTask, BacklogTaskCreateInput, ExternalIssue, ExternalSource, ImportCacheQuery,
    ImportCheckCliResult, ImportExecuteInput, ImportExecuteInputIssue, ImportExecuteResult,
    ImportFetchInput, ImportFetchInputState, ImportReconcileInput, ImportReconcileInputMode,
    ImportSource, Number, OrUnknown, OrValue,
};
use serde::Serialize;
use serde_json::{Value, json};

use super::{BacklogMessages, BacklogRepos, ProjectOf, no_project};
use crate::app::Failure;

/// How many issues each round trip asks for.
const RECONCILE_PAGE_SIZE: u32 = 100;

/// After this long a service that cannot list its ids cheaply is read whole, or what was deleted there would stay in
/// the dialog for good.
const FULL_RECONCILE_MAX_AGE_MS: i64 = 24 * 60 * 60 * 1000;

/// How long a source's name can be.
const LONGEST_NAME: usize = 100;

/// `ImportCachedResult`. An issue that an earlier version stored in another form comes as it is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CachedIssueList {
    pub issues: Vec<OrValue<ExternalIssue>>,
}

/// `ImportReconcileResult`, with the issues as in [`CachedIssueList`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReconciledIssues {
    pub issues: Vec<OrValue<ExternalIssue>>,
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

/// `withSourceTaskLabel`: the labels with the source's own, unless one of them is that already in any letter case.
#[must_use]
pub fn with_source_task_label(mut labels: Vec<String>, task_label: Option<&str>) -> Vec<String> {
    let own = js::trim(task_label.unwrap_or_default());
    let lowered = own.to_lowercase();
    if !own.is_empty() && !labels.iter().any(|label| label.to_lowercase() == lowered) {
        labels.push(own.to_owned());
    }
    labels
}

fn external_id(issue: &OrValue<ExternalIssue>) -> &str {
    match issue {
        OrValue::Read(issue) => &issue.external_id,
        OrValue::Unknown(issue) => issue["externalId"].as_str().unwrap_or_default(),
    }
}

/// `stampAlreadyImported`: whether an issue is here changes as the user imports, so it is never stored.
fn stamp_already_imported(
    backlog: &BacklogRepos<'_>,
    source: ExternalSource,
    mut issues: Vec<OrValue<ExternalIssue>>,
    repository: &str,
) -> Result<Vec<OrValue<ExternalIssue>>, Failure> {
    let ids: Vec<String> = issues
        .iter()
        .map(|issue| external_id(issue).to_owned())
        .collect();
    let items = backlog.items();
    let imported = items.find_by_external_ids(source.as_str(), &ids, Some(repository))?;
    for issue in &mut issues {
        let is_here = imported.contains(external_id(issue));
        match issue {
            OrValue::Read(issue) => issue.already_imported = is_here,
            OrValue::Unknown(issue) => issue["alreadyImported"] = json!(is_here),
        }
    }
    Ok(issues)
}

/// What every issue of one import goes in with.
struct Import<'a> {
    project: ProjectOf,
    adapter: Arc<dyn BoardAdapter>,
    source: ExternalSource,
    repository: &'a str,
    task_label: Option<String>,
    priorities: Vec<AppConfigBacklogPriority>,
    servers: IssueLinkServers,
}

impl Import<'_> {
    fn item_of(
        &self,
        issue: ImportExecuteInputIssue,
        downloaded: &[DownloadedAttachment],
    ) -> BacklogTaskCreateInput {
        let files = downloaded
            .iter()
            .map(|file| json!({ "originalUrl": file.source_url, "filename": file.filename }));
        let files: Vec<Value> = files.collect();
        let filled = |text: Option<String>| text.filter(|text| !text.is_empty());
        let item_type =
            filled(issue.item_type).filter(|_| self.adapter.work_item_type_is_item_type());
        BacklogTaskCreateInput {
            title: issue.title,
            description: Some(issue.body),
            priority: Some(
                priority_index_for_name(issue.priority.as_deref(), &self.priorities).into(),
            ),
            labels: Some(with_source_task_label(
                issue.labels,
                self.task_label.as_deref(),
            )),
            assignee: issue.assignee,
            item_type,
            due_date: filled(issue.due_date),
            external_id: Some(issue.external_id),
            external_source: Some(self.source.as_str().to_owned()),
            external_url: Some(issue.external_url),
            external_repository: Some(self.repository.to_owned()),
            sync_status: Some("imported".to_owned()),
            external_metadata: (!files.is_empty())
                .then(|| IndexMap::from([("attachments".to_owned(), Value::Array(files))])),
            pending_attachments: None,
            issue_links: None,
        }
    }
}

impl BacklogMessages {
    /// `sourceProjectFor`: the project of a source, for a service that reads the project's folder.
    fn source_project(&self, project_id: Option<&str>) -> Result<Option<SourceProject>, Failure> {
        let path = self.repos.context(project_id)?.project_path;
        let path = path.filter(|path| !path.is_empty());
        Ok(path.map(|path| SourceProject { path }))
    }

    fn board(&self, source: &OrUnknown<ExternalSource>) -> Option<Arc<dyn BoardAdapter>> {
        self.import.boards.get(source.known()?).cloned()
    }

    /// `boardRegistry.requireStable`
    fn stable_board(
        &self,
        source: &OrUnknown<ExternalSource>,
    ) -> Result<(ExternalSource, Arc<dyn BoardAdapter>), BoardError> {
        let Some(known) = source.known() else {
            return Err(BoardError::Other(format!(
                "Board adapter not registered: {source}"
            )));
        };
        Ok((known, self.import.boards.require_stable(known)?.clone()))
    }

    /// `IPC.BACKLOG_IMPORT_CHECK_CLI`
    ///
    /// # Errors
    /// When the service's own check fails.
    pub async fn check_import(
        &self,
        source: &OrUnknown<ExternalSource>,
        repository: Option<&str>,
    ) -> Result<ImportCheckCliResult, Failure> {
        let Some(board) = self.board(source) else {
            return Ok(ImportCheckCliResult {
                available: false,
                authenticated: false,
                error: Some(t!("Unsupported source: {source}", source = source.as_str())),
            });
        };
        Ok(board.check_cli(repository, None).await?)
    }

    /// The project a dialog was opened for, or else the open one.
    fn import_project(&self, project_id: Option<&str>) -> Result<String, Failure> {
        let id = project_id
            .map(str::to_owned)
            .or_else(|| self.repos.open.id());
        id.filter(|id| !id.is_empty()).ok_or_else(no_project)
    }

    /// `IPC.BACKLOG_IMPORT_GET_CACHED`: the issues of the last fetch, without asking the service.
    ///
    /// # Errors
    /// A refusal without a project. Otherwise when its database cannot be read.
    pub fn cached_issues(&self, input: &ImportCacheQuery) -> Result<CachedIssueList, Failure> {
        let project_id = self.import_project(input.project_id.as_deref())?;
        let backlog = self.backlog_of(&project_id)?;
        let Some(source) = input.source.known() else {
            return Ok(CachedIssueList { issues: Vec::new() });
        };
        let cache = RemoteItemCacheRepository::new(backlog.connection());
        let issues = cache.get_for_source(source, &input.repository)?;
        let issues = stamp_already_imported(&backlog, source, issues, &input.repository)?;
        Ok(CachedIssueList { issues })
    }

    /// `IPC.BACKLOG_IMPORT_RECONCILE`: fetches what changed, drops what the service no longer has, and gives all of it.
    ///
    /// # Errors
    /// A refusal without a project, and for a service this version has no board for. Otherwise when the service or the
    /// database fails.
    pub async fn reconcile_issues(
        &self,
        input: &ImportReconcileInput,
    ) -> Result<ReconciledIssues, Failure> {
        let project_id = self.import_project(input.project_id.as_deref())?;
        let key = format!("{project_id}::{}::{}", input.source, input.repository);
        let _turn = self.reconciles.place(&key).await;
        self.reconcile(project_id, input).await
    }

    async fn reconcile(
        &self,
        project_id: String,
        input: &ImportReconcileInput,
    ) -> Result<ReconciledIssues, Failure> {
        let repository = &*input.repository;
        let (source, board) = self.stable_board(&input.source)?;
        let project = self.source_project(Some(&project_id))?;
        let lists_ids = board
            .list_external_ids(source, repository, project.as_ref())
            .is_some();
        let (is_full, since) = {
            let backlog = self.backlog_of(&project_id)?;
            let cache = RemoteItemCacheRepository::new(backlog.connection());
            let oldest = cache.get_oldest_fetched_at(source, repository)?;
            // A time that cannot be read is never too old.
            let oldest = oldest.and_then(|time| js::parse_date(&time, &self.import.clock.zone()));
            let age = oldest.map(|oldest| self.import.clock.now_ms() - oldest);
            let is_overdue = !lists_ids && age.is_some_and(|age| age > FULL_RECONCILE_MAX_AGE_MS);
            let is_full = input.mode == Some(ImportReconcileInputMode::Full)
                || cache.count(source, repository)? == Number::ZERO
                || is_overdue;
            let since = if is_full {
                None
            } else {
                cache.get_watermark(source, repository)?
            };
            (is_full, since)
        };
        let fetched = self
            .fetch_all(&*board, &project_id, input, since, project.as_ref())
            .await?;

        // An issue can be on two pages when the order changes in between. The later one is the newer.
        let mut issues = IndexMap::new();
        for issue in fetched {
            issues.insert(issue.external_id.clone(), issue);
        }
        let fetched_ids: Vec<String> = issues.keys().cloned().collect();
        let issues: Vec<ExternalIssue> = issues.into_values().collect();
        let counts = {
            let backlog = self.kept_backlog(&project_id)?;
            let cache = RemoteItemCacheRepository::new(backlog.connection());
            cache.upsert_many(source, repository, &issues, &self.repos.stamps.now())?
        };

        // What was fetched is stored by now, so a failure here only leaves deleted issues for the next time.
        let keep = async {
            match board.list_external_ids(source, repository, project.as_ref()) {
                Some(listing) => listing.await,
                None if is_full => Ok(fetched_ids),
                None => Ok(Vec::new()),
            }
        };
        let pruned = match keep.await {
            Ok(keep) => self.prune(&project_id, source, repository, &keep),
            Err(error) => Err(error.into()),
        };
        let removed = pruned.unwrap_or_else(|error| {
            self.report(&error, "import_prune");
            tracing::warn!(
                "[BACKLOG_IMPORT_RECONCILE] prune step failed; skipping prune this round: {error}"
            );
            0
        });

        let backlog = self.kept_backlog(&project_id)?;
        let all = RemoteItemCacheRepository::new(backlog.connection())
            .get_for_source(source, repository)?;
        Ok(ReconciledIssues {
            issues: stamp_already_imported(&backlog, source, all, repository)?,
            added: counts.added,
            updated: counts.updated,
            removed,
        })
    }

    /// Nothing is dropped for an empty list, which is also what a service answers that could not be asked.
    fn prune(
        &self,
        project_id: &str,
        source: ExternalSource,
        repository: &str,
        keep: &[String],
    ) -> Result<usize, Failure> {
        if keep.is_empty() {
            return Ok(0);
        }
        let backlog = self.kept_backlog(project_id)?;
        let cache = RemoteItemCacheRepository::new(backlog.connection());
        Ok(cache.prune_missing(source, repository, keep)?)
    }

    async fn fetch_all(
        &self,
        board: &dyn BoardAdapter,
        project_id: &str,
        input: &ImportReconcileInput,
        since: Option<String>,
        project: Option<&SourceProject>,
    ) -> Result<Vec<ExternalIssue>, BoardError> {
        let find: FindImported = {
            let imported = self.import.imported.clone();
            let (project_id, repository) = (project_id.to_owned(), input.repository.clone());
            Arc::new(move |source, ids| imported.find(&project_id, source, ids, &repository))
        };
        let mut fetched = Vec::new();
        for page in 1_u32.. {
            let page = ImportFetchInput {
                source: input.source.clone(),
                repository: input.repository.clone(),
                page: page.into(),
                per_page: RECONCILE_PAGE_SIZE.into(),
                state: Some(ImportFetchInputState::All),
                since: since.clone(),
                search_query: None,
            };
            let result = board.fetch(&page, find.clone(), project).await?;
            fetched.extend(result.issues);
            if !result.has_next_page {
                break;
            }
        }
        Ok(fetched)
    }

    /// `IPC.BACKLOG_IMPORT_EXECUTE`
    ///
    /// The original reads the open project's folder again after it asked the service, so an import that another project
    /// is opened during takes that one's settings and puts its files there. This keeps that.
    ///
    /// # Errors
    /// A refusal without an open project, and for a service this version has no board for. Otherwise when the service or
    /// the database fails. What was imported before that stays.
    pub async fn import_issues(
        &self,
        input: ImportExecuteInput,
    ) -> Result<ImportExecuteResult, Failure> {
        let project = self.open_project()?;
        let (source, adapter) = self.stable_board(&input.source)?;
        let count = input.issues.len();
        let ids: Vec<String> = input
            .issues
            .iter()
            .map(|issue| issue.external_id.clone())
            .collect();
        let here: HashSet<String> = {
            let backlog = self.backlog_of(&project.id)?;
            let here = backlog.items().find_by_external_ids(
                source.as_str(),
                &ids,
                Some(&input.repository),
            )?;
            here.into_iter().collect()
        };
        let mut detail_unavailable = 0;
        let mut issues = input.issues;
        if let Some(completing) = adapter.hydrate_for_import(&input.repository, issues.clone()) {
            match completing.await {
                Ok(complete) => issues = complete,
                Err(error) => {
                    tracing::warn!(
                        "[BACKLOG_IMPORT_EXECUTE] hydrate step failed; importing without deferred detail: {error}"
                    );
                    detail_unavailable = count;
                }
            }
        }
        let import = Import {
            priorities: self.priorities(),
            task_label: self
                .label_of_import(input.task_label.as_deref(), input.source_id.as_deref())?,
            servers: self.servers.ready().await,
            project,
            adapter,
            source,
            repository: &input.repository,
        };
        let (mut items, mut skipped_duplicates, mut skipped_files) = (Vec::new(), 0_usize, 0_usize);
        for issue in issues {
            if here.contains(&issue.external_id) {
                skipped_duplicates += 1;
                continue;
            }
            let (item, skipped) = self.import_issue(&import, issue).await?;
            items.push(item);
            skipped_files += skipped;
        }
        Ok(ImportExecuteResult {
            imported: items.len().into(),
            skipped_duplicates: skipped_duplicates.into(),
            skipped_attachments: skipped_files.into(),
            detail_unavailable: Some(detail_unavailable.into()),
            items,
        })
    }

    fn priorities(&self) -> Vec<AppConfigBacklogPriority> {
        let settings = &self.import.settings;
        let config = match self.repos.open.path() {
            Some(path) => settings.effective(&path),
            None => settings.global(),
        };
        priority_scale_from(Some(&config.backlog.priorities)).into_owned()
    }

    /// The label the dialog had, or else the saved source's.
    fn label_of_import(
        &self,
        from_dialog: Option<&str>,
        source_id: Option<&str>,
    ) -> Result<Option<String>, Failure> {
        let from_dialog = js::trim(from_dialog.unwrap_or_default());
        if !from_dialog.is_empty() {
            return Ok(Some(from_dialog.to_owned()));
        }
        let Some(source_id) = source_id.filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        let mut sources = self.sources()?.list().into_iter();
        let source = sources.find(|source| source.id == source_id);
        Ok(source.and_then(|source| source.task_label))
    }

    /// The item, and how many of the issue's files could not be had.
    async fn import_issue(
        &self,
        import: &Import<'_>,
        issue: ImportExecuteInputIssue,
    ) -> Result<(BacklogTask, usize), Failure> {
        let mut downloads = import.adapter.download_images(&issue.body).await?;
        if let Some(files) = issue
            .file_attachments
            .as_deref()
            .filter(|files| !files.is_empty())
            && let Some(downloading) = import.adapter.download_file_attachments(files)
        {
            let files = downloading.await?;
            downloads.attachments.extend(files.attachments);
            downloads.skipped_count += files.skipped_count;
        }
        let input = import.item_of(issue, &downloads.attachments);
        let backlog = self.kept_backlog(&import.project.id)?;
        let item = backlog.items().create(input, &import.servers)?;
        if !downloads.attachments.is_empty() {
            let files = downloads.attachments.iter().map(|file| NewAttachment {
                filename: &file.filename,
                base64_data: &file.data,
                media_type: &file.media_type,
            });
            backlog.save_attachments(&self.open_path()?, &item.id, files)?;
        }
        Ok((backlog.fresh(item)?, downloads.skipped_count))
    }

    /// The saved sources of the open project.
    fn sources(&self) -> Result<ImportSourceStore, Failure> {
        let parts = &self.import;
        Ok(ImportSourceStore::new(
            self.open_path()?,
            parts.overrides.clone(),
            parts.parsers.clone(),
            parts.clock.clone(),
        ))
    }

    /// `IPC.BACKLOG_IMPORT_SOURCES_LIST`
    ///
    /// # Errors
    /// A refusal without an open project.
    pub fn list_sources(&self) -> Result<Vec<ImportSource>, Failure> {
        Ok(self.sources()?.list())
    }

    /// `IPC.BACKLOG_IMPORT_SOURCES_ADD`
    ///
    /// # Errors
    /// A refusal without an open project, and for a link that is not one of the service. A service that looks at a source
    /// before it is saved refuses one it cannot open.
    pub async fn add_source(
        &self,
        input: &BacklogImportSourcesAddInput,
    ) -> Result<ImportSource, Failure> {
        let store = self.sources()?;
        let Some(kind) = input.source.known() else {
            return Err(
                BoardError::Other(format!("Unsupported source type: {}", input.source)).into(),
            );
        };
        let board = self.board(&input.source);
        let (url, task_label) = (&*input.url, input.task_label.as_deref());
        let name = js::trim(input.name.as_deref().unwrap_or_default());
        let name = Some(js::first_units(name, LONGEST_NAME)).filter(|name| !name.is_empty());

        if let Some(board) = &board
            && board.prepare_source("", None).is_some()
        {
            let repository = self.import.parsers.parse(kind, url)?;
            let project = self.source_project(None)?;
            if let Some(preparing) = board.prepare_source(&repository, project.as_ref()) {
                let prepared = preparing.await?;
                let prepared = PreparedSource {
                    repository: prepared.repository.or_else(|| Some(repository.clone())),
                    ..prepared
                };
                return Ok(store.add(kind, url, Some(&prepared), task_label, None)?);
            }
        }

        let source = store.add(kind, url, None, task_label, name)?;
        // A service can know a better name than the link has. Without it the link's stays.
        if let Some(board) = &board
            && name.is_none()
            && let Some(resolving) = board.resolve_label(&source.repository)
            && let Ok(Some(label)) = resolving.await
            && !label.is_empty()
            && label != source.label
            && let Some(renamed) = store.update_label(&source.id, &label)
        {
            return Ok(renamed);
        }
        Ok(source)
    }

    /// `IPC.BACKLOG_IMPORT_SOURCES_REMOVE`
    ///
    /// # Errors
    /// A refusal without an open project.
    pub fn remove_source(&self, id: &str) -> Result<(), Failure> {
        self.sources()?.remove(id);
        Ok(())
    }

    /// `IPC.BACKLOG_IMPORT_SOURCES_UPDATE`
    ///
    /// # Errors
    /// A refusal without an open project, and when the source is gone.
    pub fn update_source(
        &self,
        input: &BacklogImportSourcesUpdateInput,
    ) -> Result<ImportSource, Failure> {
        let name = input.name.as_deref().map(js::trim);
        let name = name.map(|name| js::first_units(name, LONGEST_NAME));
        let updated = self.sources()?.update(&input.id, &input.task_label, name);
        updated.ok_or_else(|| RefusalError::new("That source is no longer saved.").into())
    }
}
