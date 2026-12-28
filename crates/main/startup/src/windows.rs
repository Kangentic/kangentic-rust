//! What the app's windows look like, where they open, what a page in one may do, and the menus of a right click.
//!
//! `devtools.ts` has nothing here: it loads the React DevTools into a build for developers, and the port has no React.

mod app_window;
mod guest;
mod menu;
mod message_box;
mod open_policy;
mod permissions;
mod popup;

pub use app_window::{
    DEV_PROCESS_APP_ID, DEV_WINDOW_APP_ID, computed_window_title, icon_path,
    needs_dev_taskbar_identity, pop_out_bounds_change, renderer_index_path, saved_pop_out_bounds,
    saved_window_bounds, window_background_color,
};
pub use guest::{
    GuestNews, GuestRules, PaneGuest, PaneHost, PanePopups, PointerInput, PopupApp, SideButton,
    agent_input_sender, guest_key, pane_start_address, viewport_override_sender,
};
pub use menu::{
    ApplicationSubmenu, ImageMenuAction, ImageMenuEntry, NativeMenus, OpenMenu, TextMenuAction,
    TextMenuEntry, TextMenuPage, application_menu, image_menu, text_menu,
};
pub use message_box::{MessageBox, MessageKind};
pub use open_policy::{
    MAX_LIVE_POPUPS_PER_PANE, PaneOpenPolicy, PopupBounds, PopupParent, PopupShortcut,
    PopupWebPreferences, PopupWindowOptions, WindowOpenAnswer, WindowOpenDetails,
    open_external_window, popup_bounds_from_features, popup_shortcut_for_input,
    popup_window_title_for_url,
};
pub use permissions::{is_embedded_browser_permission_allowed, is_first_party_permission_allowed};
pub use popup::{HardenedPopup, PopupKey, PopupPane, PopupWindow};
