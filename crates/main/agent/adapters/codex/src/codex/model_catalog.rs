//! `model-catalog.ts`: Codex's own list of its models, their names and the efforts each one takes.
//!
//! It depends on the account, so the read runs on the user's own Codex folder and may use the network.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use indexmap::IndexMap;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::agent::cli::cli_print::{CliRuns, CliStart, stop_cli};
use kangentic_agent_common::agent::cli::cli_target::CliTarget;
use kangentic_agent_common::utility_process::off_main_cli::OffMainChild;
use kangentic_agent_launch::bounded::bounded_wait;
use kangentic_agent_launch::launch::shim_family_key;
use kangentic_shared_domain::js;
use serde::Serialize;
use serde_json::{Value, json};

use super::app_server_rpc::{AppServer, AppServerError, request};
use crate::Machine;
use crate::json::{filled_text, is_truthy, list, text};
use crate::shared::{filled, locked, share};

/// `CodexModelCatalog`, in Codex's own order.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodexModelCatalog {
    /// What `--model` takes.
    pub models: Vec<String>,
    pub display_names: IndexMap<String, String>,
    /// Every level any model takes, each once.
    pub effort_levels: Vec<String>,
    pub efforts_by_model: IndexMap<String, Vec<String>>,
}

const CATALOG_READ_TIMEOUT: Duration = Duration::from_secs(20);
/// How long a read is kept.
pub const CATALOG_TTL_MS: i64 = 12 * 60 * 60_000;
/// How long a read that failed is kept.
pub const FAILED_READ_RETRY_MS: i64 = 5 * 60_000;
/// How long a forced refresh leaves the last read alone.
const FORCED_REFRESH_MIN_MS: i64 = 60_000;
/// How long the discovery of capabilities waits for a read.
pub const CATALOG_DISCOVERY_WAIT: Duration = Duration::from_secs(8);
const MAX_PAGES: usize = 5;

impl CodexModelCatalog {
    /// `catalogAcceptsEffort(catalog, effort, model)`: the levels of the model, or of any model when the list does
    /// not have it.
    #[must_use]
    pub fn accepts_effort(&self, effort: &str, model: Option<&str>) -> bool {
        let model = filled(model.map(js::trim));
        model
            .and_then(|model| self.efforts_by_model.get(model))
            .unwrap_or(&self.effort_levels)
            .iter()
            .any(|level| level == effort)
    }

    /// `modelCatalogOf(results)`: `None` when a page is not a list.
    #[must_use]
    pub fn of_pages(pages: &[Value]) -> Option<Self> {
        let mut catalog = Self::default();
        for page in pages {
            for entry in list(page.as_object()?, "data")? {
                catalog.add(entry);
            }
        }
        (!pages.is_empty()).then_some(catalog)
    }

    fn add(&mut self, entry: &Value) {
        let Some(entry) = entry.as_object() else {
            return;
        };
        let model = filled_text(entry, "model").or_else(|| filled_text(entry, "id"));
        let Some(model) = model.filter(|_| entry.get("hidden") != Some(&Value::Bool(true))) else {
            return;
        };
        if self.efforts_by_model.contains_key(model) {
            return;
        }
        self.models.push(model.to_owned());
        if let Some(name) = filled(text(entry, "displayName").map(js::trim)) {
            self.display_names.insert(model.to_owned(), name.to_owned());
        }
        let mut levels: Vec<String> = Vec::new();
        for option in list(entry, "supportedReasoningEfforts")
            .into_iter()
            .flatten()
        {
            let level = match option.as_object() {
                Some(option) => text(option, "reasoningEffort"),
                None => option.as_str(),
            };
            let Some(level) = filled(level) else { continue };
            for known in [&mut levels, &mut self.effort_levels] {
                if !known.iter().any(|known| known == level) {
                    known.push(level.to_owned());
                }
            }
        }
        self.efforts_by_model.insert(model.to_owned(), levels);
    }
}

async fn list_model_pages(run: &mut OffMainChild) -> Result<Vec<Value>, AppServerError> {
    let mut server = AppServer::initialize(run, CATALOG_READ_TIMEOUT).await?;
    let mut pages = Vec::new();
    let mut params = json!({ "includeHidden": false });
    for id in 2.. {
        let mut message = server.ask(id, &request(id, "model/list", params)).await?;
        if is_truthy(message.get("error")) {
            return Err(AppServerError::RequestFailed("model/list"));
        }
        let page = message.remove("result").unwrap_or_default();
        let cursor = page
            .as_object()
            .and_then(|page| filled_text(page, "nextCursor"));
        params = json!({ "includeHidden": false, "cursor": cursor });
        let is_last = cursor.is_none();
        pages.push(page);
        if is_last || pages.len() == MAX_PAGES {
            break;
        }
    }
    Ok(pages)
}

/// `readCodexModelCatalog(codexPath, target)`: `None` when Codex answered with something else than a list. Has to
/// be called inside a tokio runtime.
///
/// # Errors
/// When Codex gave no answer.
pub async fn read_codex_model_catalog(
    runs: &CliRuns,
    machine: &Machine,
    codex_path: &str,
    target: Option<CliTarget>,
) -> Result<Option<CodexModelCatalog>, AppServerError> {
    let mut run = runs.spawn_cli(&CliStart {
        cli_path: codex_path.to_owned(),
        args: vec!["app-server".to_owned()],
        // No project's folder.
        cwd: machine.temp.clone(),
        cli_target: target,
        ..CliStart::default()
    })?;
    let pages = list_model_pages(&mut run).await;
    stop_cli(&run.stopper);
    Ok(CodexModelCatalog::of_pages(&pages?))
}

type Catalog = Option<Arc<CodexModelCatalog>>;

struct CatalogRead {
    pending: SharedAnswer<Catalog>,
    /// The last list there was, which a read that gives none leaves in place.
    catalog: Catalog,
    /// `None` while it runs.
    settled_at: Option<i64>,
    failed: bool,
}

impl CatalogRead {
    const fn is_stale(&self, settled_at: i64, now: i64) -> bool {
        let kept = if self.failed {
            FAILED_READ_RETRY_MS
        } else {
            CATALOG_TTL_MS
        };
        now - settled_at >= kept
    }
}

/// `CodexModelCatalogCache`: one read for each Codex. The files npm makes for one program share theirs.
#[derive(Clone)]
pub struct CodexModelCatalogCache {
    machine: Machine,
    runs: Arc<CliRuns>,
    reads: Arc<Mutex<IndexMap<String, CatalogRead>>>,
}

impl fmt::Debug for CodexModelCatalogCache {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CodexModelCatalogCache")
            .finish_non_exhaustive()
    }
}

impl CodexModelCatalogCache {
    #[must_use]
    pub fn new(machine: Machine, runs: Arc<CliRuns>) -> Self {
        Self {
            machine,
            runs,
            reads: Arc::default(),
        }
    }

    fn key(&self, codex_path: &str) -> String {
        shim_family_key(codex_path, self.machine.platform)
    }

    /// `start(codexPath, target, force)`: reads, unless a read runs or one is fresh. Has to be called inside a
    /// tokio runtime.
    pub fn start(&self, codex_path: &str, target: Option<CliTarget>, force: bool) {
        let key = self.key(codex_path);
        let mut reads = locked(&self.reads);
        let mut catalog = None;
        if let Some(existing) = reads.get(&key) {
            let Some(settled_at) = existing.settled_at else {
                return;
            };
            let now = self.machine.clock.now_ms();
            if !existing.is_stale(settled_at, now)
                && (!force || now - settled_at < FORCED_REFRESH_MIN_MS)
            {
                return;
            }
            catalog.clone_from(&existing.catalog);
        }
        let (cache, its_key, path) = (self.clone(), key.clone(), codex_path.to_owned());
        let pending = share(async move {
            let answer = read_codex_model_catalog(&cache.runs, &cache.machine, &path, target).await;
            let settled_at = cache.machine.clock.now_ms();
            let mut reads = locked(&cache.reads);
            // Only a settled read is replaced, so the one under this key is this one.
            let this = reads.get_mut(&its_key)?;
            this.settled_at = Some(settled_at);
            match answer {
                Ok(Some(catalog)) => this.catalog = Some(Arc::new(catalog)),
                Ok(None) => {}
                Err(error) => {
                    this.failed = true;
                    tracing::warn!("[codex] model list read failed: {error}");
                }
            }
            this.catalog.clone()
        });
        let read = CatalogRead {
            pending,
            catalog,
            settled_at: None,
            failed: false,
        };
        reads.insert(key, read);
    }

    /// `catalogFor(codexPath)`: what is known now.
    #[must_use]
    pub fn catalog_for(&self, codex_path: &str) -> Option<Arc<CodexModelCatalog>> {
        locked(&self.reads)
            .get(&self.key(codex_path))?
            .catalog
            .clone()
    }

    /// `isSettled(codexPath)`: whether a read ended and none runs.
    #[must_use]
    pub fn is_settled(&self, codex_path: &str) -> bool {
        locked(&self.reads)
            .get(&self.key(codex_path))
            .is_some_and(|read| read.settled_at.is_some())
    }

    /// `settle(timeoutMs)`: waits for every read that runs.
    pub async fn settle(&self, timeout: Duration) {
        let pending: Vec<_> = locked(&self.reads)
            .values()
            .filter(|read| read.settled_at.is_none())
            .map(|read| read.pending.clone())
            .collect();
        bounded_wait(join_all(pending), timeout).await;
    }

    /// `wait(codexPath, timeoutMs)`: the list, or what is known when the time is up.
    pub async fn wait(
        &self,
        codex_path: &str,
        timeout: Duration,
    ) -> Option<Arc<CodexModelCatalog>> {
        let pending = {
            let reads = locked(&self.reads);
            let read = reads.get(&self.key(codex_path))?;
            if read.settled_at.is_some() {
                return read.catalog.clone();
            }
            read.pending.clone()
        };
        match bounded_wait(pending, timeout).await {
            Some(catalog) => catalog,
            None => self.catalog_for(codex_path),
        }
    }

    /// `displayNameOf(modelId)`: the name in any list read so far.
    #[must_use]
    pub fn display_name_of(&self, model_id: &str) -> Option<String> {
        locked(&self.reads)
            .values()
            .filter_map(|read| read.catalog.as_ref())
            .find_map(|catalog| catalog.display_names.get(model_id).cloned())
    }
}
