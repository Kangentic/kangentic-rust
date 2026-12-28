//! `model-inventory-cache.ts`: the models a CLI last listed.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use futures_util::FutureExt as _;
use kangentic_agent_common::SharedAnswer;

use super::discovery::OpenCodeModelInventory;

type Listing = Option<Arc<OpenCodeModelInventory>>;
type ChangeListener = Arc<dyn Fn() + Send + Sync>;

struct Entry {
    cli_path: String,
    inventory: Listing,
    is_stale: bool,
}

struct Pending {
    cli_path: String,
    /// Tells this read from a later one of the same CLI.
    number: u64,
    read: SharedAnswer<Listing>,
}

#[derive(Default)]
struct State {
    entry: Option<Entry>,
    pending: Option<Pending>,
    listener: Option<ChangeListener>,
    reads: u64,
}

impl State {
    fn entry_of(&self, cli_path: &str) -> Option<&Entry> {
        self.entry
            .as_ref()
            .filter(|entry| entry.cli_path == cli_path)
    }
}

/// `OpenCodeModelInventoryCache`: the list of one CLI, read again when it is asked for or stale. Its functions are
/// called inside a tokio runtime.
#[derive(Clone, Default)]
pub struct OpenCodeModelInventoryCache {
    state: Arc<Mutex<State>>,
}

impl OpenCodeModelInventoryCache {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `inventoryFor(cliPath, forceRefresh, readModels)`: waits for a new list when it is forced to. Else it answers
    /// the one it has, and tells the listener when a new one is different. A read that failed keeps the last list.
    pub async fn inventory_for<Read>(
        &self,
        cli_path: &str,
        force_refresh: bool,
        read_models: impl FnOnce() -> Read,
    ) -> Listing
    where
        Read: Future<Output = Option<OpenCodeModelInventory>> + Send + 'static,
    {
        let (known, read) = {
            let mut state = self.state();
            let entry = state.entry_of(cli_path);
            let known = entry.and_then(|entry| entry.inventory.clone());
            if !force_refresh && entry.is_some_and(|entry| !entry.is_stale) {
                return known;
            }
            let read = self.start_read(&mut state, cli_path, read_models, known.clone());
            (known, read)
        };
        if force_refresh {
            return read.await;
        }
        let (cache, answered) = (self.clone(), known.clone());
        tokio::spawn(async move {
            if read.await != answered {
                let listener = cache.state().listener.clone();
                if let Some(listener) = listener {
                    listener();
                }
            }
        });
        known
    }

    /// The read that is under way for this CLI, or a new one.
    fn start_read<Read>(
        &self,
        state: &mut State,
        cli_path: &str,
        read_models: impl FnOnce() -> Read,
        fallback: Listing,
    ) -> SharedAnswer<Listing>
    where
        Read: Future<Output = Option<OpenCodeModelInventory>> + Send + 'static,
    {
        if let Some(pending) = state
            .pending
            .as_ref()
            .filter(|pending| pending.cli_path == cli_path)
        {
            return pending.read.clone();
        }
        state.reads += 1;
        let number = state.reads;
        let (cache, path, models) = (self.clone(), cli_path.to_owned(), read_models());
        let landed = tokio::spawn(async move {
            let inventory = models.await.map(Arc::new).or(fallback);
            let mut state = cache.state();
            if state
                .pending
                .take_if(|pending| pending.number == number)
                .is_some()
            {
                state.entry = Some(Entry {
                    cli_path: path,
                    inventory: inventory.clone(),
                    is_stale: false,
                });
            }
            inventory
        });
        let read = landed.map(|landed| landed.ok().flatten()).boxed().shared();
        state.pending = Some(Pending {
            cli_path: cli_path.to_owned(),
            number,
            read: read.clone(),
        });
        read
    }

    /// `inventoryOf(cliPath)`
    #[must_use]
    pub fn inventory_of(&self, cli_path: &str) -> Listing {
        self.state().entry_of(cli_path)?.inventory.clone()
    }

    /// `displayName(modelId)`: from the last list, whichever CLI it is of.
    #[must_use]
    pub fn display_name(&self, model_id: &str) -> Option<String> {
        let state = self.state();
        let inventory = state.entry.as_ref()?.inventory.as_ref()?;
        inventory.display_names.get(model_id).cloned()
    }

    /// `markStale()`: the next call reads again, and what a read under way finds is not kept.
    pub fn mark_stale(&self) {
        let mut state = self.state();
        if let Some(entry) = &mut state.entry {
            entry.is_stale = true;
        }
        state.pending = None;
    }

    /// `onChanged(listener)`. There is one at a time.
    pub fn on_changed(&self, listener: ChangeListener) {
        self.state().listener = Some(listener);
    }
}
