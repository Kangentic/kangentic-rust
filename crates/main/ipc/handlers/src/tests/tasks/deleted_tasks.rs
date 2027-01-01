//! What a task leaves behind that goes back to the backlog, over the app's own deletion.

use crate::backlog::outside::TaskEnds;
use crate::tests::cleanup_world::{Cleanup, run};

/// Whoever waits for the end hears of it only once the terminals are gone.
// runs-here: every terminal is made up.
#[test]
fn the_agents_of_a_task_that_leaves_the_board_end_and_its_shell_panes_stay() {
    run(async {
        let world = Cleanup::new();
        TaskEnds::end_sessions(&world.deletion(), "t-1").await;
        assert_eq!(
            world.take_asked(),
            [
                "remove by task t-1, shell panes kept: true",
                "the terminals of t-1 are gone",
            ]
        );
    });
}
