//! The state behind the board and the sessions, and what can be done with it:
//! `src/renderer/stores/board-store/` and `session-store/` in the original.
//!
//! - **[`Store`] holds a state.** [`Store::set`] says which fields changed, and [`Store::subscribe`] tells who
//!   listens. A screen draws again when a field it reads is among them.
//! - **Every list, map and row is a [`Shared`]**, equal only to itself. A row that did not change stays the
//!   same row when a fresh list arrives, so a card can compare its task without looking into it.
//! - **A change that touches nothing else** is a function of the state, such as
//!   [`board::BoardState::clear_lane_pins`]. The rest are functions of [`Sessions`] and [`Board`], and ask the
//!   window for what they need through a trait: [`sessions::SessionWindow`] and [`board::BoardWindow`].
//! - **An action that waits for the main process** gives back a [`Running`]. It has done everything up to its
//!   first wait when the call returns, and goes on when nobody awaits it.
//! - **The screens read [`screen::BOARD`] and [`screen::SESSIONS`]**, which show the two stores.
//!
//! No files, threads or clock are in here, and it builds for `wasm32-unknown-unknown`.

pub mod board;
mod flow;
pub mod open;
pub mod screen;
pub mod sessions;
mod shared;
mod store;
pub mod window;

pub use board::{Board, BoardField, BoardState, MoveTargets, OtherBoard, lanes_on_same_board};
pub use flow::{Running, start};
pub use sessions::{SessionField, SessionState, Sessions};
pub use shared::{ById, Ids, Rows, Shared, put, rows, take_out, toggle};
pub use store::{State, Store, Subscription};
