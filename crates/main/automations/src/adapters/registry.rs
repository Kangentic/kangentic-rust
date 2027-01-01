//! `automation-registry.ts`: the types of automation there are.

use std::fmt;
use std::rc::Rc;

use kangentic_shared_content::automations::manifest::AutomationStatus;
use kangentic_shared_types::{AutomationType, OrUnknown};

use crate::adapters::adapter::AutomationAdapter;
use crate::adapters::{
    LegacySpawnAgentAdapter, MoveToColumnAdapter, NotifyAdapter, RunScriptAdapter,
    SendMessageAdapter, WebhookAdapter,
};

/// A type was added twice.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("Automation adapter '{0}' is already registered")]
pub struct AlreadyRegistered(pub AutomationType);

#[derive(Default)]
pub struct AutomationRegistry {
    adapters: Vec<Rc<dyn AutomationAdapter>>,
}

impl AutomationRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// `automationRegistry`: every type of the manifest.
    #[must_use]
    pub fn with_all(run_script: RunScriptAdapter, webhook: WebhookAdapter) -> Self {
        Self {
            adapters: vec![
                Rc::new(SendMessageAdapter),
                Rc::new(run_script),
                Rc::new(webhook),
                Rc::new(NotifyAdapter),
                Rc::new(MoveToColumnAdapter),
                Rc::new(LegacySpawnAgentAdapter),
            ],
        }
    }

    /// # Errors
    /// When the type is there already.
    pub fn register(
        &mut self,
        adapter: Rc<dyn AutomationAdapter>,
    ) -> Result<(), AlreadyRegistered> {
        if self.get(adapter.id()).is_some() {
            return Err(AlreadyRegistered(adapter.id()));
        }
        self.adapters.push(adapter);
        Ok(())
    }

    #[must_use]
    pub fn get(&self, id: AutomationType) -> Option<&Rc<dyn AutomationAdapter>> {
        self.adapters.iter().find(|adapter| adapter.id() == id)
    }

    /// The adapter of a row, whose type a later version may have written.
    #[must_use]
    pub fn of(&self, r#type: &OrUnknown<AutomationType>) -> Option<&Rc<dyn AutomationAdapter>> {
        self.get(r#type.known()?)
    }

    #[must_use]
    pub fn list(&self) -> &[Rc<dyn AutomationAdapter>] {
        &self.adapters
    }

    /// The types a user can add.
    pub fn stable(&self) -> impl Iterator<Item = &Rc<dyn AutomationAdapter>> {
        let adapters = self.adapters.iter();
        adapters.filter(|adapter| adapter.manifest().status == AutomationStatus::Stable)
    }
}

impl fmt::Debug for AutomationRegistry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = self.adapters.iter().map(|adapter| adapter.id());
        formatter.debug_list().entries(ids).finish()
    }
}
