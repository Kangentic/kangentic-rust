//! Tauri with the runtime that opens the windows of this system. On Linux and in a package for macOS that is ours, whose
//! pages our own Chromium draws (`crates/main/browser/app-window`). Elsewhere it is Tauri's own.
//!
//! Tauri names its own runtime in its types only where that one is compiled in. So whatever holds a window, a page or the
//! app takes it from here, and has the right one on each system.

pub use tauri::*;

#[cfg(own_browser)]
pub use with_our_own::{App, AppHandle, Context, Webview, WebviewWindow, Window, Wry, ipc, menu};

#[cfg(own_browser)]
mod with_our_own {
    pub type Wry = kangentic_app_window::Windows<tauri::EventLoopMessage>;
    pub type App<R = Wry> = tauri::App<R>;
    pub type AppHandle<R = Wry> = tauri::AppHandle<R>;
    pub type Context<R = Wry> = tauri::Context<R>;
    pub type Webview<R = Wry> = tauri::Webview<R>;
    pub type WebviewWindow<R = Wry> = tauri::WebviewWindow<R>;
    pub type Window<R = Wry> = tauri::Window<R>;

    pub mod ipc {
        pub use tauri::ipc::*;

        pub type Invoke<R = super::Wry> = tauri::ipc::Invoke<R>;
    }

    pub mod menu {
        #[cfg(target_os = "macos")]
        pub use tauri::menu::{MenuBuilder, Submenu, SubmenuBuilder};

        pub type Menu<R = super::Wry> = tauri::menu::Menu<R>;
        pub type MenuItem<R = super::Wry> = tauri::menu::MenuItem<R>;
        pub type PredefinedMenuItem<R = super::Wry> = tauri::menu::PredefinedMenuItem<R>;
    }
}
