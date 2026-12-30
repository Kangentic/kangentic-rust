//! What a move to Done leaves to be tried again, over the app's own clean-up.

use std::time::Duration;

use super::cleanup_world::{Cleanup, run};
use crate::task_move::outside::TaskCleanups;

// runs-here: the only process is git, in a temp folder. The terminals are made up.
#[test]
fn a_worktree_that_stayed_after_done_is_given_another_try_later() {
    run(async {
        let world = Cleanup::new();
        let cleanup = &world.cleanup;

        // Without a project there is no folder to try in.
        TaskCleanups::retry_removal(cleanup, None, "t-1", false);
        assert_eq!(cleanup.timers.next_deadline(), None);

        TaskCleanups::retry_removal(cleanup, Some("a project"), "t-1", false);
        // The first try is 10 s on, and the next one of the schedule would be a minute on.
        let deadline = cleanup.timers.next_deadline().unwrap();
        assert!(
            (Duration::from_secs(9)..Duration::from_secs(60)).contains(&deadline),
            "{deadline:?}"
        );
    });
}
