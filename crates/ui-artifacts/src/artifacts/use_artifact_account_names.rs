//! The accounts behind a task's published links.

use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::artifacts::task_artifacts::artifacts_span_accounts;
use kangentic_shared_types::TaskArtifact;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::accounts::{AccountsState, artifact_account_name_for};

use crate::app::use_artifacts_app;

/// The name each account goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactAccountNames(Rc<IndexMap<String, Option<String>>>);

impl ArtifactAccountNames {
    /// `None` when the links are not from two accounts, which is nearly every task.
    #[must_use]
    pub fn of(artifacts: &[TaskArtifact], accounts: &AccountsState) -> Option<Self> {
        if !artifacts_span_accounts(artifacts) {
            return None;
        }
        let ids = artifacts
            .iter()
            .filter_map(|artifact| artifact.account_id.as_ref());
        let ids: IndexSet<&String> = ids.filter(|id| !id.is_empty()).collect();
        let name_of = |id: &str| {
            let name = artifact_account_name_for(&accounts.cards, &accounts.removed_names, id);
            name.map(str::to_owned)
        };
        let names = ids.into_iter().map(|id| (id.clone(), name_of(id)));
        Some(Self(Rc::new(names.collect())))
    }

    /// For `list_artifacts`.
    #[must_use]
    pub fn get(&self, account_id: &str) -> Option<String> {
        self.0.get(account_id).cloned().flatten()
    }
}

/// [`ArtifactAccountNames::of`] some links, kept up to date. A card is drawn again only when a name changes.
#[must_use]
pub fn use_artifact_account_names(artifacts: &[TaskArtifact]) -> Option<ArtifactAccountNames> {
    let app = use_artifacts_app();
    let artifacts = artifacts.to_vec();
    use_store(&app.accounts, move |accounts| {
        ArtifactAccountNames::of(&artifacts, accounts)
    })
}
