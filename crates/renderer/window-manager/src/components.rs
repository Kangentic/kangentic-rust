//! What a layer draws.

mod conversation_window;
mod footprint_resizer;
pub mod pane_focus;
mod snap_preview;
mod task_detail_window;
pub mod task_panels;
mod tile_splitter;
mod title_bar_press;
pub mod unsaved_edits;
mod window_content;
mod window_frame;
mod window_layer;
mod window_resize_handles;
mod window_title_bar;

pub use conversation_window::ConversationWindow;
pub use footprint_resizer::{FootprintDrag, FootprintEdge, FootprintPlace, FootprintResizer};
pub use snap_preview::SnapPreview;
pub use task_detail_window::{TaskDetailWindow, TaskDetailWindowProps};
pub use tile_splitter::{SeamDrag, SeamPlace, TileSplitter};
pub use window_content::{WindowContent, use_board_task_window};
pub use window_frame::WindowFrame;
pub use window_layer::{BoardBridges, WindowLayer, WindowManagerLayer, portal_host};
pub use window_resize_handles::WindowResizeHandles;
pub use window_title_bar::WindowTitleBar;
