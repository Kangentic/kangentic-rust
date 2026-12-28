//! What the Index card says of the source code (`code-status.ts`): how much there is before it is read, how far it
//! is, or that it is done.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::clock::Clock;
use kangentic_retrieval_index::branch_git::TreeEntry;
use kangentic_retrieval_index::retrieval_service::{
    BranchReading, BranchSize, CodeStatus, CodeStatusInput,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphCodeStatus, KnowledgeGraphCodeStatusState, Number};
use tokio::runtime::Handle;

use super::indexer::indexable_entries;
use crate::branch::DefaultBranch;
use crate::lock;

/// How many bytes of code there are for each passage, measured on one repository.
pub const CODE_BYTES_PER_PASSAGE: u32 = 1_292;
/// How long a size is good for.
pub const BRANCH_SIZE_TTL_MS: i64 = 60_000;

/// How many files of a commit the index would hold, and about how many passages.
#[must_use]
pub fn branch_size_of(branch: &str, entries: Vec<TreeEntry>) -> BranchSize {
    let kept = indexable_entries(entries);
    let bytes: u64 = kept.iter().map(|entry| entry.size).sum();
    let bytes = Number::from(bytes).get();
    BranchSize {
        branch: branch.to_owned(),
        files: Number::from(kept.len()),
        passages: Number::new(js::round(bytes / f64::from(CODE_BYTES_PER_PASSAGE))),
    }
}

#[derive(Default)]
struct Sizes {
    read: HashMap<(String, String), (i64, BranchReading)>,
    /// Those that are being read.
    reading: HashSet<(String, String)>,
}

/// The sizes of the branches. Nobody waits for git: the last size is the answer, and an old one is read again
/// behind it.
pub struct BranchCodeStatus<Git> {
    git: Arc<Git>,
    clock: Arc<dyn Clock>,
    runtime: Handle,
    sizes: Arc<Mutex<Sizes>>,
}

impl<Git: DefaultBranch + 'static> BranchCodeStatus<Git> {
    /// The branches are read on `runtime`.
    #[must_use]
    pub fn new(git: Arc<Git>, clock: Arc<dyn Clock>, runtime: Handle) -> Self {
        Self {
            git,
            clock,
            runtime,
            sizes: Arc::default(),
        }
    }
}

async fn read_size(
    git: &impl DefaultBranch,
    project_path: &str,
    base_branch: &str,
) -> BranchReading {
    // The original has no size either when git fails, and so says that nothing is committed.
    let Some(head) = git.read_head(project_path, base_branch).await else {
        return BranchReading::NoCommit;
    };
    match git.list_tree(project_path, &head.sha).await {
        Ok(entries) => BranchReading::Size(branch_size_of(&head.reference, entries)),
        Err(_) => BranchReading::NoCommit,
    }
}

impl<Git: DefaultBranch + 'static> CodeStatus for BranchCodeStatus<Git> {
    fn branch_size(
        &self,
        project_id: &str,
        project_path: &str,
        base_branch: &str,
    ) -> BranchReading {
        let key = (project_id.to_owned(), base_branch.to_owned());
        let mut sizes = lock(&self.sizes);
        let last = sizes.read.get(&key).cloned();
        let is_old = last
            .as_ref()
            .is_none_or(|(at, _)| self.clock.now_ms() - at >= BRANCH_SIZE_TTL_MS);
        if is_old && sizes.reading.insert(key.clone()) {
            let (git, clock, sizes) = (
                Arc::clone(&self.git),
                Arc::clone(&self.clock),
                Arc::clone(&self.sizes),
            );
            let project_path = project_path.to_owned();
            self.runtime.spawn(async move {
                let size = read_size(&*git, &project_path, &key.1).await;
                let mut sizes = lock(&sizes);
                sizes.reading.remove(&key);
                sizes.read.insert(key, (clock.now_ms(), size));
            });
        }
        last.map_or(BranchReading::Unread, |(_, size)| size)
    }

    fn status(&self, input: &CodeStatusInput) -> Option<KnowledgeGraphCodeStatus> {
        code_status(input)
    }
}

/// None while there is nothing to say.
#[must_use]
pub fn code_status(input: &CodeStatusInput) -> Option<KnowledgeGraphCodeStatus> {
    use KnowledgeGraphCodeStatusState as State;
    let minutes_for = |passages: Number| {
        let per_minute = input.chunks_per_minute.filter(|rate| *rate > 0.0)?;
        (passages > 0.0).then(|| Number::new(passages.get() / per_minute.get()))
    };
    let nothing = |state| KnowledgeGraphCodeStatus {
        state,
        files: Number::ZERO,
        passages: Number::ZERO,
        embedded: Number::ZERO,
        minutes_left: None,
    };
    if !input.on || input.documents == 0.0 {
        return match &input.branch_size {
            BranchReading::NoCommit => Some(nothing(State::NothingCommitted)),
            BranchReading::Unread => input.on.then(|| nothing(State::Reading)),
            BranchReading::Size(size) => Some(KnowledgeGraphCodeStatus {
                files: size.files,
                passages: size.passages,
                minutes_left: minutes_for(size.passages),
                ..nothing(if input.on {
                    State::Reading
                } else {
                    State::Estimate
                })
            }),
        };
    }
    let (chunks, embedded) = (input.chunks.get(), input.embedded.get());
    let waiting = Number::new((chunks - embedded).max(0.0));
    Some(KnowledgeGraphCodeStatus {
        state: if waiting > 0.0 {
            State::Indexing
        } else {
            State::Ready
        },
        files: input.documents,
        passages: input.chunks,
        embedded: Number::new(embedded.min(chunks)),
        minutes_left: minutes_for(waiting),
    })
}
