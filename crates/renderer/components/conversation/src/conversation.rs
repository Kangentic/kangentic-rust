//! A task's conversation: `src/renderer/components/conversation/`.
//!
//! An entry is a [`Shared`](kangentic_ui_stores_board::Shared) one everywhere. The original tells an unchanged turn
//! by `===`, and so does this: a poll that brings the same turn again has to bring the same `Shared`.

pub mod conversation_body;
pub mod conversation_paging;
pub mod conversation_scrollbar;
pub mod conversation_search_bar;
pub mod conversation_skeleton;
pub mod conversation_view;
pub mod display_rows;
pub mod entry;
pub mod route_slice;
pub mod rows_while_scrolling;
pub mod scrollbar_math;
pub mod settle_scroll;
pub mod tui_anchor;
pub mod use_conversation_paging;
pub mod use_conversation_state;
pub mod virtual_list;
pub mod window;
