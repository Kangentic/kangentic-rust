//! The developer tools' own screens, what the inspection server reads in a page, and the tools an agent asks
//! that server with. Development builds only.

pub mod actions;
pub mod app;
mod icons;
#[cfg(not(target_family = "wasm"))]
pub mod install;
#[cfg(not(target_family = "wasm"))]
pub mod mcp;
pub mod messages;
mod page_globals;
pub mod preload;
pub mod renderer;
#[cfg(not(target_family = "wasm"))]
pub mod worker;
