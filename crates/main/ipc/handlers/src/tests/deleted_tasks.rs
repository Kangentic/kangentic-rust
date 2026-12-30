//! What a task leaves behind that goes back to the backlog, over the app's own deletion.

use super::cleanup_world::{Cleanup, run};
use crate::backlog::outside::TaskEnds;

// runs-here: the only process is git, in a temp folder. The terminals are made up.
#[test]
fn the_agents_of_a_task_that_leaves_the_board_end_and_its_shell_panes_stay() {
    run(async {
        let world = Cleanup::new();
        TaskEnds::end_sessions(&world.deletion(), "t-1").await;
        assert_eq!(
            world.take_asked(),
            ["remove by task t-1, shell panes kept: true"]
        );
    });
}
