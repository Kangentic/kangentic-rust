//! What a component needs of the page and React gives it in the original: its element, its timers, its listeners and
//! its effects.
//!
//! - **[`page`]** asks the page. In a native test there is none, and it does nothing.
//! - **[`page_timers`]** has the browser's timers with their whole numbers.
//! - **[`effects`]** is `useEffect` with a list of dependencies.
//! - **[`faults`]** is where a part of `crates/libraries` says that something in it went wrong.

pub mod effects;
pub mod faults;
pub mod page;
pub mod page_timers;
#[cfg(test)]
mod without_a_page;

pub use effects::Subscription;
