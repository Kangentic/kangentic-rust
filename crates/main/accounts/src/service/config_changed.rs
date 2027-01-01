//! Says that something the accounts list is built from has changed.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

type Listener = Arc<dyn Fn() + Send + Sync>;

/// The one listener there can be. The app has one of these.
#[derive(Default)]
pub struct AccountsConfigChanges {
    listener: Mutex<Option<Listener>>,
}

impl fmt::Debug for AccountsConfigChanges {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountsConfigChanges")
            .finish_non_exhaustive()
    }
}

impl AccountsConfigChanges {
    /// `setAccountsConfigListener`
    pub fn set_listener(&self, listener: Option<Listener>) {
        *self.listener.lock().unwrap_or_else(PoisonError::into_inner) = listener;
    }

    fn tell(&self) {
        let listener = self
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(listener) = listener {
            listener();
        }
    }

    /// The user saved settings that name the agents or their order.
    pub fn note_accounts_config_changed(&self) {
        self.tell();
    }

    /// A check found other agents installed than before.
    pub fn note_installed_agents_changed(&self) {
        self.tell();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn tells_the_list_of_saved_settings_and_of_agents_installed_since() {
        let changes = AccountsConfigChanges::default();
        let told = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&told);
        changes.set_listener(Some(Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
        })));
        changes.note_accounts_config_changed();
        changes.note_installed_agents_changed();
        assert_eq!(told.load(Ordering::Relaxed), 2);
        changes.set_listener(None);
        changes.note_installed_agents_changed();
        assert_eq!(told.load(Ordering::Relaxed), 2);
    }
}
