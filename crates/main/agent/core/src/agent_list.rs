//! The agents a project can use: each one's CLI, its version, whether it is signed in, and what it can do.
//!
//! Finding that out starts every CLI three or four times, so the answer is kept for each set of CLI paths until
//! something invalidates it. A read nobody forced starts a CLI only for an agent in use:
//!
//! - One that nothing has started since the app did is answered from the probe store, as an earlier launch left it.
//! - One in use is read from its CLI. While the launch settles the store answers for it, and the read follows.
//! - What the store has nothing for, and every forced read, comes from the CLI.
//!
//! When a read that followed finds something else than was shown, the app hears of it
//! ([`AgentListHooks::on_changed`]).

use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::{BoxFuture, FutureExt};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::agent_detector::{
    AgentInfo, DetectOptions, DetectionServices,
};
use kangentic_agent_common::agent::cli::agent_probe_store::{
    AgentProbeStore, InventoryKey, RememberedInventory,
};
use kangentic_agent_common::agent::wsl_distro::WslDistros;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::shared::cached_singleton::CachedSingleton;
use kangentic_agent_common::shared::map_with_concurrency::map_with_concurrency;
use kangentic_agent_mcp_http::ToolError;
use kangentic_agent_mcp_http::tools::spawn_override_validation::AgentInventory;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ChokepointReporter};
use kangentic_shared_domain::js::to_iso_string;
use kangentic_shared_types::{AgentCapabilities, AgentDetectionInfo};

use crate::adapter::AgentAdapter;
use crate::lock;
use crate::registry::AgentRegistry;

mod entry;
mod host;

pub use entry::{name_learned_models, workflow_agent_facts};
pub use host::HostProbe;

/// How many agents one build reads at a time.
const LIST_BUILD_CONCURRENCY: usize = 4;
/// How many agents a read that follows runs at a time.
const IN_USE_READ_CONCURRENCY: usize = 2;
/// How long after an agent is first started its entry is read. The start runs the same discovery, so by then
/// the adapter answers from what that left.
const IN_USE_READ_DELAY: Duration = Duration::from_secs(5);
/// How many inventories are kept. The Agent tab asks for one with every key typed into a CLI path.
const MAX_AGENT_LIST_CACHES: usize = 8;

/// The CLI path each agent has in a project, by the agent's name.
pub type CliPathOverrides = IndexMap<String, Option<String>>;

/// One entry for each agent, in the order of the registry.
pub type Inventory = Arc<[AgentDetectionInfo]>;

type InventoryCache = CachedSingleton<Inventory, Caught>;

/// `boot-settle.ts`: whether the agents that start with the app have started.
pub trait BootSettle: Send + Sync {
    /// `isBootSettled()`
    fn is_settled(&self) -> bool;

    /// `whenBootSettled()`. It never ends when the app quits first.
    fn when_settled(&self) -> Pin<Box<dyn Future<Output = ()> + Send>>;
}

/// Who hears about a read that followed.
#[derive(Clone, Default)]
pub struct AgentListHooks {
    /// It found something else than what was shown.
    pub on_changed: Option<Arc<dyn Fn() + Send + Sync>>,
    /// It failed. Without one, nothing is sent.
    pub failure_reporter: Option<Arc<ChokepointReporter>>,
}

/// What the list reads from.
#[derive(Clone)]
pub struct AgentListParts {
    pub registry: Arc<AgentRegistry>,
    pub store: Arc<AgentProbeStore>,
    pub distros: Arc<WslDistros>,
    pub clock: Arc<dyn Clock>,
    pub boot: Arc<dyn BootSettle>,
}

impl AgentListParts {
    /// The ones the adapters detect with.
    #[must_use]
    pub fn new(
        registry: Arc<AgentRegistry>,
        detection: &DetectionServices,
        boot: Arc<dyn BootSettle>,
    ) -> Self {
        Self {
            registry,
            store: Arc::clone(&detection.store),
            distros: Arc::clone(&detection.distros),
            clock: Arc::clone(&detection.clock),
            boot,
        }
    }
}

/// An inventory the store answered a part of.
struct StoreServed {
    cli_path_overrides: CliPathOverrides,
    shown: Mutex<Shown>,
}

struct Shown {
    list: Inventory,
    /// The agents the store answered for.
    agent_names: IndexSet<&'static str>,
}

/// The configured CLI paths, sorted by agent. Two projects with the same ones share an inventory.
type CliPathsKey = Vec<(String, String)>;

#[derive(Default)]
struct State {
    hooks: AgentListHooks,
    /// The least recently used first.
    caches: IndexMap<CliPathsKey, Arc<InventoryCache>>,
    store_served: IndexMap<CliPathsKey, Arc<StoreServed>>,
    is_in_use_read_scheduled: bool,
    /// Goes up with each invalidation, so that a read one overtook changes nothing.
    epoch: u64,
    /// The agents whose late capabilities are listened for.
    watched: HashSet<&'static str>,
}

impl State {
    fn cache_for(&mut self, overrides: &CliPathOverrides) -> Arc<InventoryCache> {
        let key = cli_paths_key(overrides);
        let cache = if let Some(cache) = self.caches.shift_remove(&key) {
            cache
        } else {
            if self.caches.len() >= MAX_AGENT_LIST_CACHES
                && let Some((oldest_key, oldest)) = self.caches.shift_remove_index(0)
            {
                oldest.invalidate();
                self.store_served.shift_remove(&oldest_key);
            }
            Arc::new(InventoryCache::new())
        };
        self.caches.insert(key, Arc::clone(&cache));
        cache
    }

    fn invalidate(&mut self) {
        self.epoch += 1;
        for cache in self.caches.values() {
            cache.invalidate();
        }
        self.caches.clear();
        self.store_served.clear();
    }
}

fn cli_paths_key(overrides: &CliPathOverrides) -> CliPathsKey {
    let configured = overrides.iter().filter_map(|(agent, path)| {
        let path = path.as_ref().filter(|path| !path.is_empty())?;
        Some((agent.clone(), path.clone()))
    });
    let mut key: CliPathsKey = configured.collect();
    key.sort_unstable();
    key
}

/// Reads several agents. A read that fails ends none of the others, which record what they find. The first error is
/// the answer, once all have ended.
async fn read_all<Read, Reading>(
    adapters: impl IntoIterator<Item = Arc<dyn AgentAdapter>>,
    concurrency: usize,
    mut read: impl FnMut(Arc<dyn AgentAdapter>) -> Reading,
) -> Result<Vec<Read>, Caught>
where
    Reading: Future<Output = Result<Read, Caught>>,
{
    let reads = map_with_concurrency(adapters, concurrency, |adapter, _| {
        let reading = read(adapter);
        async move { Ok::<_, Infallible>(reading.await) }
    });
    match reads.await {
        Ok(reads) => reads.into_iter().collect(),
        Err(never) => match never {},
    }
}

/// What a CLI said about itself just now.
struct CliRead {
    /// `None` when nobody asked, `Some(None)` when nobody can tell.
    authenticated: Option<Option<bool>>,
    capabilities: Option<AgentCapabilities>,
}

struct AgentRead {
    entry: AgentDetectionInfo,
    name: &'static str,
    from_store: bool,
    /// Something has started this agent since the app started.
    is_in_use: bool,
}

struct Inner {
    parts: AgentListParts,
    state: Mutex<State>,
    hosts: Mutex<HashMap<String, Arc<InventoryCache>>>,
}

/// The inventories. The app has one of these, and calls it inside a tokio runtime.
#[derive(Clone)]
pub struct AgentList {
    inner: Arc<Inner>,
}

impl AgentList {
    #[must_use]
    pub fn new(parts: AgentListParts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                state: Mutex::default(),
                hosts: Mutex::default(),
            }),
        }
    }

    /// `setAgentListHooks(next)`. They take the place of the ones before.
    pub fn set_hooks(&self, hooks: AgentListHooks) {
        lock(&self.inner.state).hooks = hooks;
    }

    /// `listAgents(cliPathOverrides, forceRefresh)`. A forced read also finds the CLIs again, those of a WSL distro
    /// included, and has each adapter ask its CLI for its models again.
    ///
    /// # Errors
    ///
    /// When looking for a CLI failed. One that is not there is no failure.
    pub async fn list(
        &self,
        cli_path_overrides: &CliPathOverrides,
        force_refresh: bool,
    ) -> Result<Inventory, Caught> {
        if force_refresh {
            for adapter in self.inner.parts.registry.adapters() {
                adapter.invalidate_detection_cache();
            }
            self.inner.parts.distros.invalidate();
            self.invalidate();
        }
        let cache = lock(&self.inner.state).cache_for(cli_path_overrides);
        let (inner, overrides) = (Arc::clone(&self.inner), cli_path_overrides.clone());
        cache
            .get(
                move || async move { inner.build(overrides, force_refresh).await },
                force_refresh,
            )
            .await
    }

    /// `invalidateAgentListCache()`: the next [`list`](Self::list) reads everything again.
    pub fn invalidate(&self) {
        lock(&self.inner.state).invalidate();
    }

    /// `agentNowInUse()`: something started an agent for the first time, so its entry is read from its CLI. The
    /// app has the detectors call this
    /// ([`DetectionServices::set_first_live_detection_listener`]).
    pub fn agent_now_in_use(&self) {
        self.inner.schedule_in_use_read(IN_USE_READ_DELAY);
    }
}

impl AgentInventory for AgentList {
    fn names(&self) -> Vec<String> {
        let names = self.inner.parts.registry.list();
        names.into_iter().map(str::to_owned).collect()
    }

    fn list(
        &self,
        cli_path_overrides: &CliPathOverrides,
    ) -> BoxFuture<'static, Result<Vec<AgentDetectionInfo>, ToolError>> {
        let (list, overrides) = (self.clone(), cli_path_overrides.clone());
        async move { Ok(Self::list(&list, &overrides, false).await?.to_vec()) }.boxed()
    }
}

impl Inner {
    /// An inventory never expires, so one built while an agent was still reading its models stays without them.
    fn watch_late_capabilities(self: &Arc<Self>, adapter: &dyn AgentAdapter) {
        if !lock(&self.state).watched.insert(adapter.name()) {
            return;
        }
        let list = Arc::downgrade(self);
        adapter.on_capabilities_changed(Arc::new(move || {
            let Some(list) = list.upgrade() else {
                return;
            };
            let on_changed = {
                let mut state = lock(&list.state);
                state.invalidate();
                state.hooks.on_changed.clone()
            };
            if let Some(on_changed) = on_changed {
                on_changed();
            }
        }));
    }

    /// `detectForList`: what an earlier launch found is good enough for an agent that nothing has started.
    async fn detect(
        &self,
        adapter: &dyn AgentAdapter,
        overrides: &CliPathOverrides,
        force_refresh: bool,
    ) -> Result<Arc<AgentInfo>, Caught> {
        let path = overrides.get(adapter.name()).and_then(Option::as_deref);
        let allow_remembered = !force_refresh && self.parts.store.is_enabled();
        let options = DetectOptions {
            allow_remembered,
            ..DetectOptions::default()
        };
        adapter.detect(path, options).await
    }

    async fn read_from_cli(
        &self,
        adapter: &dyn AgentAdapter,
        info: &AgentInfo,
        force_refresh: bool,
    ) -> CliRead {
        let Some(path) = found_path(info) else {
            return CliRead {
                authenticated: None,
                capabilities: None,
            };
        };
        let signed_in = async {
            let probe = adapter.probe_auth(path)?;
            Some(probe.await.unwrap_or_default())
        };
        let (authenticated, capabilities) = tokio::join!(
            signed_in,
            adapter.discover_capabilities(path, force_refresh)
        );
        let capabilities = capabilities.ok();
        // Not what a discovery that failed left: a later launch would show the agent with no models.
        if capabilities.is_some() {
            self.parts.store.record_inventory(RememberedInventory {
                agent: adapter.name().to_owned(),
                path: path.to_owned(),
                version: info.version.clone(),
                read_at: self.now(),
                authenticated,
                capabilities: capabilities.clone(),
            });
        }
        CliRead {
            authenticated,
            capabilities,
        }
    }

    fn now(&self) -> String {
        jiff::Timestamp::from_millisecond(self.parts.clock.now_ms())
            .map(to_iso_string)
            .unwrap_or_default()
    }

    async fn read_agent(
        self: &Arc<Self>,
        adapter: &dyn AgentAdapter,
        overrides: &CliPathOverrides,
        force_refresh: bool,
    ) -> Result<AgentRead, Caught> {
        self.watch_late_capabilities(adapter);
        let info = self.detect(adapter, overrides, force_refresh).await?;
        let store_may_answer = !force_refresh && (info.remembered || !self.parts.boot.is_settled());
        let stored = match found_path(&info).filter(|_| store_may_answer) {
            Some(path) => {
                let key = InventoryKey {
                    agent: adapter.name().to_owned(),
                    path: path.to_owned(),
                    version: info.version.clone(),
                };
                self.parts.store.remembered_inventory(&key).await
            }
            None => None,
        };
        let from_store = stored.is_some();
        let read = match stored {
            Some(stored) => CliRead {
                authenticated: stored.authenticated,
                capabilities: stored.capabilities,
            },
            None => self.read_from_cli(adapter, &info, force_refresh).await,
        };
        Ok(AgentRead {
            entry: entry::entry_of(adapter, &info, read),
            name: adapter.name(),
            from_store,
            is_in_use: !info.remembered,
        })
    }

    async fn build(
        self: Arc<Self>,
        overrides: CliPathOverrides,
        force_refresh: bool,
    ) -> Result<Inventory, Caught> {
        let adapters = self.parts.registry.adapters().cloned();
        let (list, paths) = (&self, &overrides);
        // All at once, some of twelve CLIs ran out of time and were kept with less than they offer.
        let reads = read_all(adapters, LIST_BUILD_CONCURRENCY, |adapter| async move {
            list.read_agent(&*adapter, paths, force_refresh).await
        })
        .await?;
        let from_store = reads.iter().filter(|read| read.from_store);
        let agent_names: IndexSet<&'static str> =
            from_store.clone().map(|read| read.name).collect();
        // The clock alone is not enough: a build that ended after the launch settled may hold an agent in use too.
        let has_one_in_use = from_store.clone().any(|read| read.is_in_use);
        let inventory: Inventory = reads.into_iter().map(|read| read.entry).collect();
        let key = cli_paths_key(&overrides);
        if agent_names.is_empty() {
            lock(&self.state).store_served.shift_remove(&key);
            return Ok(inventory);
        }
        let served = StoreServed {
            cli_path_overrides: overrides,
            shown: Mutex::new(Shown {
                list: Arc::clone(&inventory),
                agent_names,
            }),
        };
        lock(&self.state).store_served.insert(key, Arc::new(served));
        if !self.parts.boot.is_settled() || has_one_in_use {
            self.schedule_in_use_read(Duration::ZERO);
        }
        Ok(inventory)
    }

    fn schedule_in_use_read(self: &Arc<Self>, delay: Duration) {
        if std::mem::replace(&mut lock(&self.state).is_in_use_read_scheduled, true) {
            return;
        }
        let list = Arc::clone(self);
        tokio::spawn(async move {
            list.parts.boot.when_settled().await;
            tokio::time::sleep(delay).await;
            list.read_agents_now_in_use().await;
        });
    }

    /// Reads each agent the store answered for that something has started since.
    async fn read_agents_now_in_use(self: Arc<Self>) {
        let all_served: Vec<(CliPathsKey, Arc<StoreServed>)> = {
            let mut state = lock(&self.state);
            state.is_in_use_read_scheduled = false;
            let served = state.store_served.iter();
            served
                .map(|(key, served)| (key.clone(), Arc::clone(served)))
                .collect()
        };
        for (key, served) in all_served {
            if let Err(error) = self.read_again(&key, &served).await {
                let name = error.error().name.as_deref().unwrap_or("unknown");
                tracing::warn!("[agent-list] a deferred read failed: {name}");
                let reporter = lock(&self.state).hooks.failure_reporter.clone();
                if let Some(reporter) = reporter {
                    let tags = [("stage".to_owned(), "in_use_read".to_owned())];
                    reporter.report(
                        &error,
                        ChokepointDetails {
                            tags: tags.into_iter().collect(),
                            ..ChokepointDetails::default()
                        },
                    );
                }
            }
        }
    }

    async fn read_again(&self, key: &CliPathsKey, served: &StoreServed) -> Result<(), Caught> {
        let started_at = self.parts.clock.now_ms();
        let epoch = lock(&self.state).epoch;
        let names = lock(&served.shown).agent_names.clone();
        let adapters = names
            .into_iter()
            .filter_map(|name| self.parts.registry.get(name).cloned());
        let overrides = &served.cli_path_overrides;
        let fresh = read_all(adapters, IN_USE_READ_CONCURRENCY, |adapter| async move {
            let info = self.detect(&*adapter, overrides, false).await?;
            if info.remembered {
                return Ok(None);
            }
            let read = self.read_from_cli(&*adapter, &info, false).await;
            Ok(Some((
                adapter.name(),
                entry::entry_of(&*adapter, &info, read),
            )))
        })
        .await?;
        let mut fresh: HashMap<&'static str, AgentDetectionInfo> =
            fresh.into_iter().flatten().collect();
        let count = fresh.len();

        let (is_changed, on_changed) = {
            let mut state = lock(&self.state);
            // Whoever asks next after an invalidation builds a list of its own.
            if fresh.is_empty() || epoch != state.epoch {
                return Ok(());
            }
            let mut shown = lock(&served.shown);
            shown.agent_names.retain(|name| !fresh.contains_key(name));
            if shown.agent_names.is_empty() {
                state.store_served.shift_remove(key);
            }
            let entries = shown.list.iter();
            let next: Inventory = entries
                .map(|entry| {
                    fresh
                        .remove(entry.name.as_str())
                        .unwrap_or_else(|| entry.clone())
                })
                .collect();
            let is_changed = next != shown.list;
            shown.list = Arc::clone(&next);
            state.cache_for(overrides).replace(next);
            (is_changed, state.hooks.on_changed.clone())
        };
        let took = self.parts.clock.now_ms() - started_at;
        let outcome = if is_changed { "changed" } else { "as shown" };
        tracing::info!("[agent-list] read {count} agents in use in {took} ms: {outcome}");
        if let Some(on_changed) = on_changed.filter(|_| is_changed) {
            on_changed();
        }
        Ok(())
    }
}

/// `info.found && info.path`
fn found_path(info: &AgentInfo) -> Option<&str> {
    let path = info.path.as_deref().filter(|path| !path.is_empty())?;
    info.found.then_some(path)
}
