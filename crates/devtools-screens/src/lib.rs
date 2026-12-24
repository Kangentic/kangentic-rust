//! The developer tools' own screens, what the inspection server reads in a page, and the tools an agent asks
//! that server with. Development builds only.

#[cfg(not(target_family = "wasm"))]
pub mod mcp;
