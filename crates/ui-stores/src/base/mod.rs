//! What `ui-stores-board` brings, as its branch has it, until that crate is on `main`.

mod flow;
pub mod open;
mod shared;
mod store;
pub mod window;

pub use flow::{Running, start};
pub use shared::{ById, Ids, Rows, Shared, rows};
pub use store::{State, Store, Subscription};
