//! Saves the owner's changes to the design guide, made in Settings or by an agent.

use std::sync::{Arc, Mutex};

use jiff::Timestamp;
use kangentic_shared_content::artifacts::design_guide::DEFAULT_DESIGN_GUIDE_RULES;
use kangentic_shared_content::artifacts::design_guide_changes::{
    apply_guide_changes, guide_changes_from_text, merge_guide_edit, stored_guide_changes,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    ArtifactsConfig, ConfigSetResult, DesignGuideChange, DesignGuideEdit, ipc,
};
use serde_json::{Value, json};

use super::ArtifactError;
use super::outside::{Announcements, Settings};
use crate::lock;

/// A list of changes, or `None` when one of them is none.
fn changes_in(edit: &Value, member: &str) -> Option<Vec<DesignGuideChange>> {
    let raw = edit.get(member).filter(|raw| raw.is_array())?;
    let changes = stored_guide_changes(Some(raw));
    (raw.as_array().map(Vec::len) == Some(changes.len())).then_some(changes)
}

fn checked_edit(raw: &Value) -> Result<DesignGuideEdit, ArtifactError> {
    let edit = || {
        Some(DesignGuideEdit {
            opened: changes_in(raw, "opened")?,
            changes: changes_in(raw, "changes")?,
        })
    };
    edit().ok_or_else(|| {
        ArtifactError::Refused("That is not an edit of the design guide.".to_owned())
    })
}

pub struct DesignGuideStore {
    settings: Arc<dyn Settings>,
    announcements: Arc<dyn Announcements>,
    /// Held from the read of the changes to their save, so that of two edits at once none is lost.
    saving: Mutex<()>,
}

impl DesignGuideStore {
    #[must_use]
    pub fn new(settings: Arc<dyn Settings>, announcements: Arc<dyn Announcements>) -> Self {
        Self {
            settings,
            announcements,
            saving: Mutex::default(),
        }
    }

    /// `storedDesignGuideChanges(context)`
    #[must_use]
    pub fn stored(&self) -> Vec<DesignGuideChange> {
        let artifacts = self.settings.load().artifacts;
        artifacts
            .and_then(|artifacts| artifacts.design_guide_changes)
            .unwrap_or_default()
    }

    /// Saves what `change` makes of the changes there are, and nothing when it says no.
    fn save<Refusal>(
        &self,
        change: impl FnOnce(Vec<DesignGuideChange>) -> Result<Vec<DesignGuideChange>, Refusal>,
    ) -> Result<bool, Refusal> {
        let persisted = {
            let _saving = lock(&self.saving);
            let changed = change(self.stored())?;
            self.settings.save_artifacts(ArtifactsConfig {
                design_guide_changes: Some(changed),
                ..ArtifactsConfig::default()
            })
        };
        self.announcements.broadcast(ipc::CONFIG_CHANGED);
        Ok(persisted)
    }

    /// `saveEditedDesignGuide(context, raw, now)`: saves an edit from Settings. Where the guide changed since
    /// it was opened there, both changes stay.
    ///
    /// # Errors
    ///
    /// Refuses what is no [`DesignGuideEdit`].
    pub fn save_edited(
        &self,
        raw: &Value,
        now: Timestamp,
    ) -> Result<ConfigSetResult, ArtifactError> {
        let DesignGuideEdit { opened, changes } = checked_edit(raw)?;
        let persisted = self.save::<ArtifactError>(|current| {
            if current == opened {
                return Ok(changes);
            }
            let rules = &DEFAULT_DESIGN_GUIDE_RULES;
            let text = |changes: &[DesignGuideChange]| apply_guide_changes(rules, changes);
            let merged = merge_guide_edit(&text(&current), &text(&opened), &text(&changes));
            let now = js::to_iso_string(now);
            Ok(guide_changes_from_text(
                rules,
                &merged,
                &current,
                Some(&now),
            ))
        })?;
        Ok(ConfigSetResult { persisted })
    }

    /// `saveAgentGuideChange(context, summary, change)`: an agent changed the guide, and the owner is told.
    /// Whether it reached the disk.
    ///
    /// # Errors
    ///
    /// What `change` says. Nothing was saved then, and nobody was told.
    pub fn save_agent_change<Refusal>(
        &self,
        summary: &str,
        change: impl FnOnce(Vec<DesignGuideChange>) -> Result<Vec<DesignGuideChange>, Refusal>,
    ) -> Result<bool, Refusal> {
        let persisted = self.save(change)?;
        self.announcements.send_to_renderer(
            ipc::ARTIFACTS_DESIGN_GUIDE_CHANGED,
            &[json!({ "summary": summary })],
        );
        Ok(persisted)
    }
}
