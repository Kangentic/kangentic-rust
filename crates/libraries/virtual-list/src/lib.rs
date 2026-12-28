//! Long lists that draw only the rows in view, as `@tanstack/virtual-core` 3.22 does it for the original.
//!
//! - **[`virtual_list`]** has rows with a key, history that comes in above the reader, a way to the end, and what WebKit
//!   needs. [`rows_while_scrolling`] says which of its rows stay in the page during a scroll.
//! - **[`measured_rows`]** has less: rows with a key or known by their place, whose heights are measured.
//!
//! Nothing in here touches the page. The caller tells the list about it, and does what the list asks for.

mod clamped;
mod layout;
pub mod measured_rows;
pub mod rows_while_scrolling;
pub mod virtual_list;
