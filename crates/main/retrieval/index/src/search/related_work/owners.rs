//! The conversations and tasks a project has, which a search ranks. A database that does not answer gives none.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use jiff::tz::TimeZone;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_shared_types::Number;
use serde::{Deserialize, Serialize};

use super::{RelatedWorkNode, RelatedWorkRecordTask};
use crate::search::board_task_facts::BoardTaskFacts;
use crate::store::connection::{IndexDatabase, IndexError, ProjectDatabases, lock};
use crate::store::timed_slices::time_sync_work;
use crate::store::{ConversationOwner, RetrievalStore};

fn read<T: Default>(
    databases: &impl ProjectDatabases,
    project_id: &str,
    work: impl FnOnce(&RetrievalStore<'_>) -> Result<T, IndexError>,
) -> T {
    let Some(database) = databases.open(project_id) else {
        return T::default();
    };
    let answer = database.with(|connection| work(&RetrievalStore::new(connection)));
    answer.unwrap_or_default()
}

/// The tasks of the project's board.
#[must_use]
pub fn board_record_tasks(
    databases: &impl ProjectDatabases,
    project_id: &str,
) -> Vec<RelatedWorkRecordTask> {
    read(databases, project_id, |store| store.board_task_titles())
}

#[must_use]
pub fn read_board_task_facts(
    databases: &impl ProjectDatabases,
    project_id: &str,
    zone: &TimeZone,
) -> Vec<BoardTaskFacts> {
    read(databases, project_id, |store| store.board_task_facts(zone))
}

/// A recorded conversation, its task, and its latest session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedConversationNode {
    #[serde(flatten)]
    pub node: RelatedWorkNode,
    pub session_id: Option<String>,
}

/// Which conversations a project had at a fingerprint of its index.
struct Known {
    fingerprint: String,
    owners: Arc<Vec<ConversationOwner>>,
}

/// Whose each conversation is. It is read again only when the index changed, because that reads every piece.
#[derive(Default)]
pub struct ConversationOwners(Mutex<HashMap<String, Known>>);

impl ConversationOwners {
    pub fn forget(&self, project_id: &str) {
        lock(&self.0).remove(project_id);
    }

    /// The recorded conversations of a project (`indexedConversationNodes`).
    #[must_use]
    pub fn nodes(
        &self,
        databases: &impl ProjectDatabases,
        project_id: &str,
        timer: &SyncWorkTimer,
    ) -> Vec<IndexedConversationNode> {
        read(databases, project_id, |store| {
            let owners = self.owners(store, project_id, timer)?;
            let titles: HashMap<String, (Option<Number>, String)> = store
                .board_task_titles()?
                .into_iter()
                .map(|task| (task.task_id, (task.display_id, task.title)))
                .collect();
            let node = |owner: &ConversationOwner| {
                let task = owner.task_id.as_ref().and_then(|id| titles.get(id));
                IndexedConversationNode {
                    node: RelatedWorkNode {
                        doc_key: format!("conversation::{}", owner.doc_id),
                        task_id: owner.task_id.clone(),
                        display_id: task.and_then(|(display_id, _)| *display_id),
                        title: task.map(|(_, title)| title.clone()),
                    },
                    session_id: owner.session_id.clone(),
                }
            };
            Ok(owners.iter().map(node).collect())
        })
    }

    fn owners(
        &self,
        store: &RetrievalStore<'_>,
        project_id: &str,
        timer: &SyncWorkTimer,
    ) -> Result<Arc<Vec<ConversationOwner>>, IndexError> {
        let fingerprint = store.coverage_fingerprint()?;
        if let Some(known) = lock(&self.0).get(project_id)
            && known.fingerprint == fingerprint
        {
            return Ok(Arc::clone(&known.owners));
        }
        let owners = time_sync_work(timer, "related:conversation-owners", || {
            store.conversation_owners()
        })?;
        let owners = Arc::new(owners);
        let known = Known {
            fingerprint,
            owners: Arc::clone(&owners),
        };
        lock(&self.0).insert(project_id.to_owned(), known);
        Ok(owners)
    }
}
