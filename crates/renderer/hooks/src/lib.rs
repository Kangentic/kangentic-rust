//! The behavior screens share: files of `src/renderer/hooks/`, `lib/` and `audio/` in the original, one module
//! each under the same name.
//!
//! - **A component reads a store with [`reactive::use_store`]**, and is drawn again when the part it reads is
//!   another value. [`reactive::use_effect_with`] is `useEffect` with its list.
//! - **A hook is a plain type and a thin `use_...` around it.** The type has the behavior and is tested with no
//!   screen. What the original keeps once for a window is a struct the root makes and gives as a context, such as
//!   [`input::use_keybinding::Shortcuts`].
//! - **A time is shown through [`format::datetime::LocalTime`].** `LocalTime::now().format_time_ago(&task.updated_at)`.

pub mod agents;
pub mod dictation;
pub mod format;
pub mod git;
pub mod input;
pub mod ipc_error;
pub mod knowledge_graph_support;
pub mod leftover_processes;
pub mod projects;
pub mod reactive;
pub mod search_as_typed;
pub mod session_update_coalescer;
pub mod tasks;
pub mod terminal;
pub mod update_notices;
pub mod use_device_pixel_ratio;
pub mod use_leftover_recheck;
pub mod use_link_opener;
pub mod window;
