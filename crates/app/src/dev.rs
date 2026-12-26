//! `__KANGENTIC_DEV__`: whether this build has the tools for developers. The page and the window are built with the same
//! answer, and a package is always built without them.

pub const IS_DEV: bool = cfg!(feature = "devtools");
