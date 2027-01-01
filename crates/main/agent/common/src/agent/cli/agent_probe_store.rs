//! `agent-probe-store.ts`: what each CLI answered in an earlier launch of the app, so a list of agents does
//! not have to start every one of them.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::task::AbortHandle;

use kangentic_shared_types::AgentCapabilities;

use crate::files::{FileIdentity, Files};
use crate::{Platform, SharedAnswer, blocking, lock, share};

const STORE_SCHEMA: u32 = 1;
const WRITE_DEBOUNCE: Duration = Duration::from_secs(2);
const MAX_PROBES: usize = 400;
const MAX_INVENTORY: usize = 100;

/// `ProbeFileIdentity`: a [`FileIdentity`] as the store holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeFileIdentity {
    pub real_path: String,
    pub device: String,
    pub inode: String,
    pub size: String,
    pub modified_at_ns: String,
}

impl From<FileIdentity> for ProbeFileIdentity {
    fn from(identity: FileIdentity) -> Self {
        Self {
            real_path: identity.real_path,
            device: identity.device.to_string(),
            inode: identity.inode.to_string(),
            size: identity.size.to_string(),
            modified_at_ns: identity.modified_ns.to_string(),
        }
    }
}

/// `readProbeFileIdentity(filePath)`: `None` for a file that cannot be read. It blocks.
#[must_use]
pub fn read_probe_file_identity(files: &dyn Files, file_path: &str) -> Option<ProbeFileIdentity> {
    files.identity(file_path).ok().map(ProbeFileIdentity::from)
}

/// `RememberedProbeOutcome`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum RememberedProbeOutcome {
    Version {
        /// Always true.
        ok: bool,
        version: String,
    },
    Failure {
        /// Always false.
        ok: bool,
        detail: String,
    },
}

impl RememberedProbeOutcome {
    #[must_use]
    pub const fn version(version: String) -> Self {
        Self::Version { ok: true, version }
    }

    #[must_use]
    pub const fn failure(detail: String) -> Self {
        Self::Failure { ok: false, detail }
    }
}

/// `ProbeKey`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeKey {
    pub detector: String,
    pub args: String,
    pub path: String,
}

/// `RememberedProbe`
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedProbe {
    pub detector: String,
    pub args: String,
    pub path: String,
    /// The files the answer came from. One that changed makes it worthless.
    pub files: Vec<ProbeFileIdentity>,
    pub outcome: RememberedProbeOutcome,
    pub probed_at: String,
}

/// `InventoryKey`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InventoryKey {
    pub agent: String,
    pub path: String,
    pub version: Option<String>,
}

/// `RememberedInventory`: what an agent offered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedInventory {
    pub agent: String,
    pub path: String,
    pub version: Option<String>,
    pub read_at: String,
    /// Missing when nobody asked, and `Some(None)` when the agent did not say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authenticated: Option<Option<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<AgentCapabilities>,
}

/// `probeFrom(value)`
fn probe_from(value: &Value) -> Option<RememberedProbe> {
    let text = |key: &str| value.get(key)?.as_str().map(str::to_owned);
    let file = |file: &Value| {
        // Read from the object only: serde also takes a list for a structure.
        file.as_object()?;
        ProbeFileIdentity::deserialize(file).ok()
    };
    Some(RememberedProbe {
        detector: text("detector")?,
        args: text("args")?,
        path: text("path")?,
        files: value
            .get("files")?
            .as_array()?
            .iter()
            .map(file)
            .collect::<Option<_>>()?,
        outcome: outcome_from(value.get("outcome")?)?,
        probed_at: text("probedAt")?,
    })
}

/// `outcomeFrom(value)`
fn outcome_from(value: &Value) -> Option<RememberedProbeOutcome> {
    let text = |key: &str| value.get(key)?.as_str();
    if value.get("ok")?.as_bool()? {
        let version = text("version").filter(|version| !version.is_empty())?;
        Some(RememberedProbeOutcome::version(version.to_owned()))
    } else {
        Some(RememberedProbeOutcome::failure(text("detail")?.to_owned()))
    }
}

/// `isAgentCapabilities(value)`, and the value as one. A key that is there with no value is a wrong one,
/// which serde does not mind.
fn capabilities_from(value: &Value) -> Option<AgentCapabilities> {
    const KEYS: [&str; 8] = [
        "effortLevels",
        "effortLevelsByModel",
        "sessionEffortFollowsModel",
        "supportsModelOverride",
        "models",
        "modelDisplayNames",
        "modelAliases",
        "permissions",
    ];
    let value = value.as_object()?;
    let is_null = |entry: Option<&Value>| entry.is_some_and(Value::is_null);
    let entries_of = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let are_objects = ["modelAliases", "permissions"]
        .into_iter()
        .flat_map(entries_of)
        .all(Value::is_object);
    let has_empty_alias = entries_of("modelAliases").any(|alias| is_null(alias.get("resolvesTo")));
    if KEYS.iter().any(|key| is_null(value.get(*key))) || !are_objects || has_empty_alias {
        return None;
    }
    let capabilities = AgentCapabilities::deserialize(value).ok()?;
    let mut permissions = capabilities.permissions.iter().flatten();
    permissions
        .all(|entry| entry.mode.known().is_some())
        .then_some(capabilities)
}

/// `inventoryFrom(value)`
fn inventory_from(value: &Value) -> Option<RememberedInventory> {
    let text = |key: &str| value.get(key)?.as_str().map(str::to_owned);
    Some(RememberedInventory {
        agent: text("agent")?,
        path: text("path")?,
        version: match value.get("version")? {
            Value::Null => None,
            version => Some(version.as_str()?.to_owned()),
        },
        read_at: text("readAt")?,
        authenticated: match value.get("authenticated") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(authenticated) => Some(Some(authenticated.as_bool()?)),
        },
        capabilities: match value.get("capabilities") {
            None => None,
            Some(capabilities) => Some(capabilities_from(capabilities)?),
        },
    })
}

struct HeldInventory {
    entry: RememberedInventory,
    /// The capabilities as the file had them. The original writes them back whole, with what it does not know.
    capabilities_as_read: Option<Value>,
    /// Whether the file had it. The original builds such an entry with `readAt` before what is optional, and
    /// `agent-list.ts` records a new one with `readAt` last.
    is_loaded: bool,
}

impl HeldInventory {
    /// The entry as the file holds it.
    fn saved(&self) -> Option<Value> {
        let mut saved = serde_json::to_value(&self.entry).ok()?;
        if let Some(as_read) = &self.capabilities_as_read {
            saved["capabilities"] = as_read.clone();
        }
        if !self.is_loaded {
            let fields = saved.as_object_mut()?;
            let read_at = fields.shift_remove("readAt")?;
            fields.insert("readAt".to_owned(), read_at);
        }
        Some(saved)
    }
}

#[derive(Default)]
struct Entries {
    probes: IndexMap<String, RememberedProbe>,
    inventory: IndexMap<String, HeldInventory>,
    write_timer: Option<AbortHandle>,
    writing: Option<SharedAnswer<()>>,
    dirty: bool,
}

/// `StoreState`: one file, and what it holds.
struct OpenStore {
    files: Arc<dyn Files>,
    platform: Platform,
    file_path: String,
    entries: Mutex<Entries>,
    loading: Mutex<Option<SharedAnswer<()>>>,
}

/// `prune(entries, limit)`
fn prune<T>(entries: &mut IndexMap<String, T>, limit: usize) {
    let too_many = entries.len().saturating_sub(limit);
    entries.drain(..too_many);
}

impl OpenStore {
    fn path_key(&self, path: &str) -> String {
        if self.platform.is_windows() {
            path.to_lowercase()
        } else {
            path.to_owned()
        }
    }

    fn probe_key(&self, detector: &str, args: &str, path: &str) -> String {
        format!("{detector}\n{args}\n{}", self.path_key(path))
    }

    fn inventory_key(&self, agent: &str, path: &str, version: Option<&str>) -> String {
        format!(
            "{agent}\n{}\n{}",
            self.path_key(path),
            version.unwrap_or_default()
        )
    }

    /// `load(current)`. What was recorded before the file is read stays.
    async fn load(self: Arc<Self>) {
        let store = Arc::clone(&self);
        let saved = blocking(move || -> Option<Map<String, Value>> {
            let text = store.files.read_text(&store.file_path).ok()?;
            match crate::json::parse(&text)? {
                Value::Object(saved) => Some(saved),
                _ => None,
            }
        });
        let Some(saved) = saved.await else {
            return;
        };
        let schema = saved.get("schema").and_then(Value::as_f64);
        if schema != Some(f64::from(STORE_SCHEMA)) {
            return;
        }
        let values = |key: &str| {
            saved
                .get(key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        };
        let mut entries = lock(&self.entries);
        for probe in values("probes").filter_map(probe_from) {
            let key = self.probe_key(&probe.detector, &probe.args, &probe.path);
            entries.probes.entry(key).or_insert(probe);
        }
        for value in values("inventory") {
            let Some(entry) = inventory_from(value) else {
                continue;
            };
            let key = self.inventory_key(&entry.agent, &entry.path, entry.version.as_deref());
            entries
                .inventory
                .entry(key)
                .or_insert_with(|| HeldInventory {
                    entry,
                    capabilities_as_read: value.get("capabilities").cloned(),
                    is_loaded: true,
                });
        }
    }

    /// `loaded(current)`
    fn loaded(self: &Arc<Self>) -> SharedAnswer<()> {
        let mut loading = lock(&self.loading);
        loading
            .get_or_insert_with(|| share(Arc::clone(self).load()))
            .clone()
    }

    /// `write(current)`. A write that fails costs only the next launch its memory.
    async fn write(self: Arc<Self>) {
        let content = {
            let mut entries = lock(&self.entries);
            entries.dirty = false;
            #[derive(Serialize)]
            struct Saved<'a> {
                schema: u32,
                probes: Vec<&'a RememberedProbe>,
                inventory: Vec<Value>,
            }
            serde_json::to_vec(&Saved {
                schema: STORE_SCHEMA,
                probes: entries.probes.values().collect(),
                inventory: entries
                    .inventory
                    .values()
                    .filter_map(HeldInventory::saved)
                    .collect(),
            })
        };
        let Ok(content) = content else {
            return;
        };
        blocking(move || {
            let temporary_path = format!("{}.{}.tmp", self.file_path, std::process::id());
            let files = &self.files;
            let written = files
                .create_directories(&self.platform.dirname(&self.file_path))
                .and_then(|()| files.write(&temporary_path, &content))
                .and_then(|()| files.rename(&temporary_path, &self.file_path));
            if written.is_err() {
                // What cannot be removed either is replaced by the next write of this run. After that it stays.
                let _ = files.remove_file(&temporary_path);
            }
        })
        .await;
    }
}

/// The store, which is off until the app says where its file is. The app has one. Recording has to be called
/// inside a tokio runtime.
pub struct AgentProbeStore {
    files: Arc<dyn Files>,
    platform: Platform,
    open: Arc<Mutex<Option<Arc<OpenStore>>>>,
}

type Current = Weak<Mutex<Option<Arc<OpenStore>>>>;

fn is_current(open: &Current, store: &Arc<OpenStore>) -> bool {
    open.upgrade().is_some_and(|open| {
        lock(&open)
            .as_ref()
            .is_some_and(|open| Arc::ptr_eq(open, store))
    })
}

/// `scheduleWrite(current)`
fn schedule_write(open: &Current, store: &Arc<OpenStore>) {
    let mut entries = lock(&store.entries);
    entries.dirty = true;
    if entries.write_timer.is_some() || entries.writing.is_some() {
        return;
    }
    let (open, later) = (open.clone(), Arc::clone(store));
    let timer = tokio::spawn(async move {
        tokio::time::sleep(WRITE_DEBOUNCE).await;
        lock(&later.entries).write_timer = None;
        run_write(open, &later).await;
    });
    entries.write_timer = Some(timer.abort_handle());
}

/// `runWrite(current)`
fn run_write(open: Current, store: &Arc<OpenStore>) -> SharedAnswer<()> {
    let mut entries = lock(&store.entries);
    let later = Arc::clone(store);
    entries
        .writing
        .get_or_insert_with(|| {
            share(async move {
                later.loaded().await;
                Arc::clone(&later).write().await;
                let is_dirty = {
                    let mut entries = lock(&later.entries);
                    entries.writing = None;
                    entries.dirty
                };
                if is_dirty && is_current(&open, &later) {
                    schedule_write(&open, &later);
                }
            })
        })
        .clone()
}

impl AgentProbeStore {
    #[must_use]
    pub fn new(files: Arc<dyn Files>, platform: Platform) -> Self {
        Self {
            files,
            platform,
            open: Arc::default(),
        }
    }

    /// `enableAgentProbeStore(filePath)`
    pub fn enable(&self, file_path: &str) {
        let mut open = lock(&self.open);
        if open
            .as_ref()
            .is_some_and(|store| store.file_path == file_path)
        {
            return;
        }
        let store = OpenStore {
            files: Arc::clone(&self.files),
            platform: self.platform,
            file_path: file_path.to_owned(),
            entries: Mutex::default(),
            loading: Mutex::default(),
        };
        let before = open.replace(Arc::new(store));
        let timer = before.and_then(|before| lock(&before.entries).write_timer.take());
        if let Some(timer) = timer {
            timer.abort();
        }
    }

    fn current(&self) -> Option<Arc<OpenStore>> {
        lock(&self.open).clone()
    }

    /// `isAgentProbeStoreEnabled()`
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        lock(&self.open).is_some()
    }

    /// `rememberedProbe(key)`
    pub async fn remembered_probe(&self, key: &ProbeKey) -> Option<RememberedProbe> {
        let store = self.current()?;
        store.loaded().await;
        let key = store.probe_key(&key.detector, &key.args, &key.path);
        lock(&store.entries).probes.get(&key).cloned()
    }

    /// `recordProbe(probe)`
    pub fn record_probe(&self, probe: RememberedProbe) {
        let Some(store) = self.current() else {
            return;
        };
        let key = store.probe_key(&probe.detector, &probe.args, &probe.path);
        {
            let probes = &mut lock(&store.entries).probes;
            probes.shift_remove(&key);
            probes.insert(key, probe);
            prune(probes, MAX_PROBES);
        }
        schedule_write(&Arc::downgrade(&self.open), &store);
    }

    /// `rememberedInventory(key)`
    pub async fn remembered_inventory(&self, key: &InventoryKey) -> Option<RememberedInventory> {
        let store = self.current()?;
        store.loaded().await;
        let key = store.inventory_key(&key.agent, &key.path, key.version.as_deref());
        let entries = lock(&store.entries);
        entries.inventory.get(&key).map(|held| held.entry.clone())
    }

    /// `recordInventory(entry)`: in place of what the agent offered at that path in another version.
    pub fn record_inventory(&self, entry: RememberedInventory) {
        let Some(store) = self.current() else {
            return;
        };
        let key = store.inventory_key(&entry.agent, &entry.path, entry.version.as_deref());
        {
            let inventory = &mut lock(&store.entries).inventory;
            let path = store.path_key(&entry.path);
            inventory.retain(|_, HeldInventory { entry: held, .. }| {
                held.agent != entry.agent || store.path_key(&held.path) != path
            });
            let held = HeldInventory {
                entry,
                capabilities_as_read: None,
                is_loaded: false,
            };
            inventory.insert(key, held);
            prune(inventory, MAX_INVENTORY);
        }
        schedule_write(&Arc::downgrade(&self.open), &store);
    }

    /// `flushAgentProbeStoreForTests()`
    #[cfg(test)]
    pub(crate) async fn flush(&self) {
        let Some(store) = self.current() else {
            return;
        };
        let writing = lock(&store.entries).writing.clone();
        if let Some(writing) = writing {
            writing.await;
        }
        let is_dirty = {
            let mut entries = lock(&store.entries);
            if let Some(timer) = entries.write_timer.take() {
                timer.abort();
            }
            entries.dirty
        };
        if is_dirty {
            run_write(Arc::downgrade(&self.open), &store).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::MemoryFiles;
    use kangentic_port_fixtures::{Case, load};
    use std::collections::BTreeMap;

    const STORE: &str = r"C:\config\agent-probe-cache.json";

    fn store_over(files: &Arc<MemoryFiles>) -> AgentProbeStore {
        let files: Arc<dyn Files> = files.clone();
        let store = AgentProbeStore::new(files, Platform::Windows);
        store.enable(STORE);
        store
    }

    fn probe_key(detector: &str) -> ProbeKey {
        ProbeKey {
            detector: detector.to_owned(),
            args: "--version".to_owned(),
            path: r"c:\A.EXE".to_owned(),
        }
    }

    fn inventory_key(path: &str, version: Option<&str>) -> InventoryKey {
        InventoryKey {
            agent: "cli".to_owned(),
            path: path.to_owned(),
            version: version.map(str::to_owned),
        }
    }

    fn an_inventory(version: &str) -> RememberedInventory {
        RememberedInventory {
            agent: "cli".to_owned(),
            path: r"C:\a.exe".to_owned(),
            version: Some(version.to_owned()),
            read_at: "2026-11-23T00:00:00.000Z".to_owned(),
            authenticated: None,
            capabilities: None,
        }
    }

    fn a_probe(version: &str) -> RememberedProbe {
        RememberedProbe {
            detector: "cli".to_owned(),
            args: "--version".to_owned(),
            path: r"C:\a.exe".to_owned(),
            files: Vec::new(),
            outcome: RememberedProbeOutcome::version(version.to_owned()),
            probed_at: "2026-11-23T00:00:00.000Z".to_owned(),
        }
    }

    #[tokio::test]
    async fn reads_a_file_as_the_original() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "probe-store-read") {
            let store = store_over(&Arc::new(MemoryFiles::new(case.files())));
            case.assert_returns(&(
                store.remembered_probe(&probe_key("cli")).await,
                store.remembered_probe(&probe_key("other")).await,
                store
                    .remembered_inventory(&inventory_key(r"c:\A.EXE", Some("1.0")))
                    .await,
                store
                    .remembered_inventory(&inventory_key(r"C:\a.exe", None))
                    .await,
            ));
        }
    }

    #[tokio::test]
    async fn writes_a_file_as_the_original() {
        let values = |case: &Case, index| case.argument::<Vec<Value>>(index);
        for case in load(env!("CARGO_MANIFEST_DIR"), "probe-store-write") {
            let files = Arc::new(MemoryFiles::new(case.files()));
            let store = store_over(&files);
            for probe in values(&case, 1) {
                store.record_probe(probe_from(&probe).unwrap());
            }
            for entry in values(&case, 2) {
                store.record_inventory(inventory_from(&entry).unwrap());
            }
            store.flush().await;
            case.assert_files(&files.left());
        }
    }

    #[tokio::test]
    async fn is_off_until_it_has_a_file() {
        let files = Arc::new(MemoryFiles::default());
        let store = AgentProbeStore::new(files.clone(), Platform::Windows);
        assert!(!store.is_enabled());
        store.record_probe(a_probe("1.0"));
        store.record_inventory(an_inventory("1.0"));
        store.flush().await;
        assert_eq!(store.remembered_probe(&probe_key("cli")).await, None);
        assert_eq!(files.left(), BTreeMap::new());
    }

    #[tokio::test(start_paused = true)]
    async fn writes_once_two_seconds_after_the_first_change() {
        let files = Arc::new(MemoryFiles::default());
        let store = store_over(&files);
        store.record_probe(a_probe("1.0"));
        tokio::time::sleep(Duration::from_millis(1_990)).await;
        store.record_probe(a_probe("2.0"));
        assert_eq!(files.left(), BTreeMap::new());
        tokio::time::sleep(Duration::from_millis(20)).await;
        store.flush().await;
        let next = store_over(&files);
        let remembered = next.remembered_probe(&probe_key("cli")).await;
        assert_eq!(remembered, Some(a_probe("2.0")));
    }

    #[tokio::test]
    async fn a_write_that_fails_leaves_no_half_file_and_the_next_one_works() {
        let files = Arc::new(MemoryFiles::default());
        let store = store_over(&files);
        files.refuse_next_write(&format!("{STORE}.{}.tmp", std::process::id()));
        store.record_probe(a_probe("1.0"));
        store.flush().await;
        assert_eq!(files.left(), BTreeMap::new());
        store.record_probe(a_probe("2.0"));
        store.flush().await;
        let remembered = store_over(&files).remembered_probe(&probe_key("cli")).await;
        assert_eq!(remembered, Some(a_probe("2.0")));
    }

    #[tokio::test]
    async fn keeps_what_was_recorded_before_the_file_was_read() {
        let files = Arc::new(MemoryFiles::default());
        let store = store_over(&files);
        store.record_probe(a_probe("1.0"));
        store.flush().await;
        let next = store_over(&files);
        next.record_probe(a_probe("2.0"));
        // The same path again changes nothing.
        next.enable(STORE);
        let remembered = next.remembered_probe(&probe_key("cli")).await;
        assert_eq!(remembered, Some(a_probe("2.0")));
    }

    #[test]
    fn tells_a_replaced_file_from_an_untouched_one() {
        let files = MemoryFiles::default();
        files.write("cli", b"version one").unwrap();
        let read = || read_probe_file_identity(&files, "cli");
        let before = read();
        assert!(before.is_some());
        assert_eq!(read(), before);
        files.write("cli", b"version two, a longer file").unwrap();
        assert_ne!(read(), before);
        assert_eq!(read_probe_file_identity(&files, "missing"), None);
    }

    /// A record that comes while the file is being written is not in it, so it is written after.
    #[test]
    fn writes_once_more_what_was_recorded_during_a_write_unless_the_file_changed() {
        // All work on the disk has one thread, so that the test can hold it.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        for changes_file in [false, true] {
            runtime.block_on(records_during_a_write(changes_file));
        }
    }

    async fn records_during_a_write(changes_file: bool) {
        use futures_util::FutureExt;

        {
            let files = Arc::new(MemoryFiles::default());
            let store = store_over(&files);
            // Reads the file, so that the write starts at once.
            assert_eq!(store.remembered_probe(&probe_key("cli")).await, None);
            store.record_probe(a_probe("1.0"));
            let held = store.current().unwrap();
            // Without the first record's timer, only the write itself can set one.
            if let Some(timer) = lock(&held.entries).write_timer.take() {
                timer.abort();
            }
            let (release, released) = std::sync::mpsc::channel::<()>();
            let disk = tokio::task::spawn_blocking(move || released.recv());
            let writing = run_write(Arc::downgrade(&store.open), &held);
            assert!(writing.clone().now_or_never().is_none());
            store.record_probe(a_probe("2.0"));
            if changes_file {
                store.enable(r"C:\other\agent-probe-cache.json");
            }
            release.send(()).unwrap();
            disk.await.unwrap().unwrap();
            writing.await;
            let waits = lock(&held.entries).write_timer.is_some();
            assert_eq!(waits, !changes_file);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn drops_the_write_that_waits_when_it_gets_another_file() {
        let files = Arc::new(MemoryFiles::default());
        let store = store_over(&files);
        store.record_probe(a_probe("1.0"));
        store.enable(r"C:\other\agent-probe-cache.json");
        tokio::time::sleep(Duration::from_secs(5)).await;
        assert_eq!(files.left(), BTreeMap::new());
    }

    #[tokio::test]
    async fn keeps_what_an_agent_offers_in_one_version_at_a_path() {
        let store = store_over(&Arc::new(MemoryFiles::default()));
        for version in ["1.0", "2.0"] {
            store.record_inventory(an_inventory(version));
        }
        let of = |version| inventory_key(r"C:\a.exe", Some(version));
        assert_eq!(store.remembered_inventory(&of("1.0")).await, None);
        assert!(store.remembered_inventory(&of("2.0")).await.is_some());
    }
}
