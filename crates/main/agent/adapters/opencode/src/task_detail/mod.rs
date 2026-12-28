//! `src/main/task-detail/`: which window shows a task's detail.

mod left_open;
mod owners;

pub use left_open::is_task_left_open_in_background;
pub use owners::{
    DetailOwnerRegistry, DisplacedDetail, OwnedDetail, OwnerSnapshot, OwnershipAction, OwnershipEvent,
    RegistrySnapshot, SyncOwnedResult,
};
