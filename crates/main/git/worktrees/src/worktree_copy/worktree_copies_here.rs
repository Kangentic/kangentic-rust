//! The worker that copies files into a worktree without a process of its own, for the client in `worktree_copy_client.rs`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_agent_common::Platform;
use serde_json::json;
use tokio::sync::mpsc;

use super::worktree_copy_client::{
    StartedWorktreeCopyWorker, WorktreeCopyChild, WorktreeCopyEvent,
};
use super::worktree_copy_worker::{WorktreeCopyAnswer, WorktreeCopyMessage, answer_copy_message};
use crate::disk::WorktreeDisk;

/// The worker that copies files into a worktree, on a thread of this program that may block.
struct CopiesHere {
    disk: Arc<dyn WorktreeDisk>,
    platform: Platform,
    copies: Arc<Copies>,
}

/// Which copies run. An ended worker says so once none writes any more, as the end of a process does.
struct Copies {
    events: mpsc::UnboundedSender<WorktreeCopyEvent>,
    running: Mutex<usize>,
    /// Changes only while `running` is held.
    is_ended: AtomicBool,
}

impl Copies {
    fn running(&self) -> MutexGuard<'_, usize> {
        // A number cannot be left half written.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_ended(&self) -> bool {
        self.is_ended.load(Ordering::SeqCst)
    }

    fn copied(&self, answer: Option<WorktreeCopyAnswer>) {
        let mut running = self.running();
        *running -= 1;
        // Each fails when nobody waits for the copy any more.
        if !self.is_ended() {
            if let Some(answer) = answer {
                let _ = self.events.send(WorktreeCopyEvent::Message(answer));
            }
        } else if *running == 0 {
            let _ = self.events.send(WorktreeCopyEvent::Exit(Some(0)));
        }
    }

    fn end(&self) {
        let running = self.running();
        if !self.is_ended.swap(true, Ordering::SeqCst) && *running == 0 {
            let _ = self.events.send(WorktreeCopyEvent::Exit(Some(0)));
        }
    }
}

/// Starts it.
pub fn start_copies(disk: Arc<dyn WorktreeDisk>, platform: Platform) -> StartedWorktreeCopyWorker {
    let (events, receiver) = mpsc::unbounded_channel();
    StartedWorktreeCopyWorker {
        child: Arc::new(CopiesHere {
            disk,
            platform,
            copies: Arc::new(Copies {
                events,
                running: Mutex::default(),
                is_ended: AtomicBool::default(),
            }),
        }),
        events: receiver,
        stderr: None,
    }
}

impl WorktreeCopyChild for CopiesHere {
    fn post(&self, message: WorktreeCopyMessage) {
        let (disk, platform, copies) = (
            Arc::clone(&self.disk),
            self.platform,
            Arc::clone(&self.copies),
        );
        *copies.running() += 1;
        tokio::task::spawn_blocking(move || {
            let message = json!(message);
            copies.copied(answer_copy_message(&*disk, platform, &message, &|| {
                copies.is_ended()
            }));
        });
    }

    fn kill(&self) {
        self.copies.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, TempFolder};
    use crate::worktree_copy::copy_entries::CopyEntriesRequest;

    fn failed_copy() -> Option<WorktreeCopyAnswer> {
        let message = "the disk is full".to_owned();
        Some(WorktreeCopyAnswer::Failed {
            message,
            over_limit: false,
        })
    }

    /// The end of the original's worker is the end of a process, after which nothing is written.
    #[test]
    fn copies_have_ended_once_none_writes_any_more() {
        let (events, mut heard) = mpsc::unbounded_channel();
        let copies = Copies {
            events,
            running: Mutex::new(3),
            is_ended: AtomicBool::default(),
        };
        copies.copied(failed_copy());
        assert!(matches!(
            heard.try_recv(),
            Ok(WorktreeCopyEvent::Message(_))
        ));
        copies.end();
        copies.end();
        copies.copied(failed_copy());
        assert!(heard.try_recv().is_err(), "one still writes");
        copies.copied(failed_copy());
        assert!(matches!(
            heard.try_recv(),
            Ok(WorktreeCopyEvent::Exit(Some(0)))
        ));
        assert!(heard.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_copy_is_made_and_an_ended_worker_makes_no_other() {
        let folder = TempFolder::new();
        folder.write("project/a.txt", "a");
        folder.make_folder("worktree");
        let request: CopyEntriesRequest = serde_json::from_value(json!({
            "projectPath": folder.at("project"),
            "worktreePath": folder.at("worktree"),
            "entries": ["a.txt"],
            "linkedFolders": [],
        }))
        .unwrap();
        let mut started = start_copies(Arc::new(FaultyDisk::default()), Platform::current());
        started.child.post(WorktreeCopyMessage::Copy {
            request: request.clone(),
        });
        let made = started.events.recv().await;
        let Some(WorktreeCopyEvent::Message(WorktreeCopyAnswer::Result { result })) = made else {
            panic!("{made:?}");
        };
        assert_eq!(result.copied, 1);
        assert!(folder.exists("worktree/a.txt"));

        started.child.kill();
        let ended = started.events.recv().await;
        assert!(matches!(ended, Some(WorktreeCopyEvent::Exit(Some(0)))));
        std::fs::remove_file(folder.at("worktree/a.txt")).unwrap();
        started.child.post(WorktreeCopyMessage::Copy { request });
        // Its end is told once this copy has given up too.
        assert!(started.events.recv().await.is_some());
        assert!(!folder.exists("worktree/a.txt"));
    }
}
