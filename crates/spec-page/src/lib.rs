//! The page the original's screen tests run in: the app's real root, and its stores on `window.__zustandStores`
//! under the names of the original.
//!
//! `scripts/port-spec.mjs` builds and serves it. The core is a script of the rig, which answers from the
//! original's own mock (`tests/ui/mock-electron-api.js`). The app never depends on this crate, so no release has
//! any of it.
//!
//! What is here in a small way is on purpose: a field or an action has an entry only when a spec uses it. A name
//! without one throws an error that starts with `rig:`, and the case counts as one the rig cannot play.

#[cfg(target_family = "wasm")]
pub mod on_window;
pub mod page_stores;
pub mod store_view;
